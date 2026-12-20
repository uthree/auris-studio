//! The window's root layout, global pointer handling and action dispatch.

use auris_i18n::{Key, messages};
use auris_session::prelude::*;

use gpui::{
    AnyElement, Axis, Context, IntoElement, MouseMoveEvent, MouseUpEvent, Pixels, Render, Window,
    div, prelude::*, px, relative,
};

use crate::actions;
use crate::app::{AudioExportTarget, AurisApp, Drag, ExportDialog, ExportOutcome, Pane};
use crate::dock::{Dock, Panel, PanelLayout, TimelineLane};
use crate::gestures::past_drag_threshold;
use crate::menu::MenuRow;
use crate::theme::Theme;
use crate::ui::audio_export_ui;
use crate::ui::context_menu::MenuCommand;

use crate::ui::drop::{drop_action, lanes_offset};
use crate::ui::menu_bar;
use crate::ui::music_analysis::AnalysisCommand;
use crate::ui::widgets::{ButtonState, ButtonStyle, Latch, button_enabled, splitter};

/// One keyboard-selectable choice in the audio export dialog, in visual Tab order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ExportDialogControl {
    Format(AudioExportFormat),
    Depth(WavBitDepth),
    Rate(Option<u32>),
    Bitrate(Mp3Bitrate),
    VorbisQuality(VorbisQuality),
    Dither,
    IntroLoop,
    TrimSilence,
    Mono,
    Normalize(auris_session::ExportNormalize),
}

/// Whether the export dialog offers trimming, the mono fold and normalisation for `target`.
///
/// Every target but stems: a stem trimmed or normalised on its own no longer lines up with, or
/// balances against, the others, which is the whole of what stems are for.
fn export_dialog_shapes(target: AudioExportTarget) -> bool {
    !matches!(target, AudioExportTarget::Stems)
}

/// The MIDI keyboard's octave after moving it by `by`, kept within reach.
fn shifted_octave(octave: i8, by: i8) -> i8 {
    octave.saturating_add(by).clamp(
        -auris_session::MIDI_OCTAVE_LIMIT,
        auris_session::MIDI_OCTAVE_LIMIT,
    )
}

/// An octave shift as a person reads it: signed, and zero as zero.
pub(crate) fn octave_label(octave: i8) -> String {
    match octave {
        0 => "0".to_string(),
        octave => format!("{octave:+}"),
    }
}

#[cfg(test)]
mod octave_tests {
    use super::{octave_label, shifted_octave};

    #[test]
    fn the_octave_moves_one_at_a_time_and_stops_at_the_limit() {
        assert_eq!(shifted_octave(0, 1), 1);
        assert_eq!(shifted_octave(-1, 1), 0);
        let top = auris_session::MIDI_OCTAVE_LIMIT;
        assert_eq!(shifted_octave(top, 1), top);
        assert_eq!(shifted_octave(-top, -1), -top);
        assert_eq!(octave_label(0), "0");
        assert_eq!(octave_label(2), "+2");
        assert_eq!(octave_label(-1), "-1");
    }
}

/// Which track and clip step input writes into.
///
/// The clip in the editor when there is one, on its own track — that is what somebody looking at
/// a piano roll means to fill — and otherwise the track the keyboards play, with a clip made on
/// the first chord.
fn step_input_target(
    selected_clip: Option<(ClipId, TrackId)>,
    playing: Option<TrackId>,
) -> (Option<TrackId>, Option<ClipId>) {
    match selected_clip {
        Some((clip, owner)) => (Some(owner), Some(clip)),
        None => (playing, None),
    }
}

#[cfg(test)]
mod step_input_target_tests {
    use super::step_input_target;
    use auris_session::prelude::{ClipId, TrackId};

    #[test]
    fn the_clip_in_the_editor_wins_over_the_selected_track() {
        assert_eq!(
            step_input_target(Some((ClipId(7), TrackId(2))), Some(TrackId(1))),
            (Some(TrackId(2)), Some(ClipId(7)))
        );
        assert_eq!(
            step_input_target(None, Some(TrackId(1))),
            (Some(TrackId(1)), None)
        );
        assert_eq!(step_input_target(None, None), (None, None));
    }
}

fn export_dialog_controls(dialog: ExportDialog, project_rate: f64) -> Vec<ExportDialogControl> {
    let settings = dialog.settings;
    let mut controls = Vec::from(audio_export_ui::FORMATS.map(ExportDialogControl::Format));
    controls.extend(
        audio_export_ui::depths(settings.format)
            .iter()
            .copied()
            .map(ExportDialogControl::Depth),
    );
    controls.extend(
        audio_export_ui::rates(settings, project_rate)
            .into_iter()
            .map(ExportDialogControl::Rate),
    );
    match settings.format {
        AudioExportFormat::Mp3 => {
            controls.extend(audio_export_ui::MP3_BITRATES.map(ExportDialogControl::Bitrate));
        }
        AudioExportFormat::Ogg => {
            controls
                .extend(audio_export_ui::VORBIS_QUALITIES.map(ExportDialogControl::VorbisQuality));
        }
        _ if settings.dither_applies() => controls.push(ExportDialogControl::Dither),
        _ => {}
    }
    if export_dialog_shapes(dialog.target) {
        // Disabled buttons take no focus: the loop when the song does not loop, the trim when
        // the loop is on.
        if dialog.offers_intro_loop() && dialog.intro_loop.is_some() {
            controls.push(ExportDialogControl::IntroLoop);
        }
        if !dialog.writes_intro_loop() {
            controls.push(ExportDialogControl::TrimSilence);
        }
        controls.push(ExportDialogControl::Mono);
        controls.extend(
            auris_session::ExportNormalize::CHOICES
                .into_iter()
                .map(ExportDialogControl::Normalize),
        );
    }
    controls
}

/// The sizes the three docks are drawn at, once the window has had its say.
///
/// Not the sizes they are *set* to: those are the user's, kept in [`PanelLayout`] whatever the
/// window does, so that narrowing a window and widening it again gives back what it took.
struct DrawnDocks {
    /// Width of the left dock.
    left: Pixels,
    /// Width of the right dock.
    right: Pixels,
    /// Height of the bottom dock.
    bottom: Pixels,
}

impl Render for AurisApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Editors belong to the project window, which outlives them, rather than to the
        // optional parameter window from which they can also be opened.
        // GPUI's display-free test windows deliberately have no native handle.
        if !cfg!(test) {
            self.session.set_plugin_window_parent(
                auris_session::HasWindowHandle::window_handle(window)
                    .ok()
                    .map(|handle| handle.as_raw()),
            );
        }
        self.event_window
            .get_or_insert(window.window_handle().window_id());
        self.end_unseen_audition();
        self.singer_portraits.release_images(window);
        self.singer_icons.release_images(window);
        self.spectrograms.release_images(window);
        if crate::project_windows::installed(cx)
            && window.is_window_active()
            && !self.main_was_active
        {
            self.refresh_shared_settings();
        }
        if self.project_chooser.is_some() {
            self.main_was_active = window.is_window_active();
            let title = self.t(if self.song_workshop.is_some() {
                Key::WorkshopTitle
            } else {
                Key::ChooseProject
            });
            if self.titled != title {
                window.set_window_title(title);
                self.titled = title.to_string();
            }
            return self.render_project_chooser(window, cx);
        }
        if cfg!(target_os = "macos") && window.is_window_active() {
            let state = crate::menu::MenuState {
                can_undo: self.session.can_undo(),
                can_redo: self.session.can_redo(),
                looping: self.project().loop_enabled,
                punching: self.project().punch_enabled,
                recording: self.session.is_recording(),
                monitoring: self.session.monitoring(),
                metronome: self.session.metronome(),
                musical_typing: self.session.typing_keyboard().enabled(),
                step_input: self.session.step_input().is_some(),
            };
            let snapshot = (self.language(), self.panels.clone(), state);
            if !self.main_was_active || self.native_menu_snapshot.as_ref() != Some(&snapshot) {
                cx.set_menus(crate::menu::menus(snapshot.0, &snapshot.1, snapshot.2));
                self.native_menu_snapshot = Some(snapshot);
            }
        }
        // Pointer coordinates arrive in window space, and the resize handlers need to know how
        // tall the window is to bound the bottom panel; record it once per frame.
        self.viewport_height = window.viewport_size().height;
        self.transport_height = super::transport_bar::transport_height(
            window.viewport_size().width,
            self.appearance.top_bar_layout,
        );
        // Where the window is, kept for next time. Read rather than written: the file is put
        // out once, on the way out.
        self.remember_window(window);
        // Sourced from where the lanes were actually painted, so it stays right through a
        // panel resize instead of being re-derived from constants that no longer hold.
        self.arrangement_width = self
            .canvas
            .lanes
            .get()
            .map_or(window.viewport_size().width, |bounds| bounds.size.width);

        // Keep the playhead on screen while the transport rolls, until a hand scrolls it out
        // of view — see `TimelineView::follow` for when following comes back.
        let playing = self.is_playing();
        let playhead = self.playhead_ticks();
        let width = self.arrangement_width;
        self.timeline
            .follow(&mut self.playhead_follow, playhead, width, playing);
        if let Some(roll) = self.canvas.roll.get() {
            self.roll_timeline
                .follow(&mut self.roll_follow, playhead, roll.size.width, playing);
        }

        // The taskbar and the Alt-Tab list are where a user looks to tell one project's window
        // from another's, and they were both showing a constant. Only on a change: setting it is
        // a call into the platform, and this runs on every repaint.
        let title = self.window_title();
        if title != self.titled {
            window.set_window_title(&title);
            self.titled = title;
        }

        // Before anything is built: a sheet needs the keyboard for the platform to type into it,
        // and a panel needs it back once the sheet is gone.
        self.reconcile_focus(window, cx);

        // A window that has gone away takes the key releases with it, so a chord held while
        // somebody switched apps would sound until they came back and pressed those keys again.
        // Checked here rather than through an activation observer because gpui refreshes the
        // window as part of deactivating it, so this runs on the very next frame either way, and
        // a bool per frame is cheaper than a subscription to hold and unsubscribe.
        if self.main_was_active && !window.is_window_active() {
            self.session.release_typed_notes();
        }

        self.main_was_active = window.is_window_active();
        let theme = self.theme.clone();
        let title_bar = self.render_title_bar(window, cx);
        let project_tabs = self.render_project_tabs(window, cx);
        let menu_bar = self.render_menu_bar(window, cx);
        let transport = self.render_transport(window, cx);
        let arrangement = self.render_track_workspace(window, cx);
        self.sync_auxiliary_windows(cx);
        if Panel::ALL.into_iter().any(|panel| {
            self.panels.is_detached(panel) && self.pane_focused(panel.pane(), window, cx)
        }) {
            self.focus_pane(Pane::Arrangement, window);
        }

        // What the docks may actually have of this window. The stored widths are the ones their
        // splitters were dragged to and are kept whatever the window does; these are what is left
        // once the arrangement has had the minimum it is entitled to. See
        // [`PanelLayout::side_widths`] for why it is worked out here rather than by the flexbox:
        // the middle column shrinks first by design, and with no floor a narrow window took it to
        // nothing and left the whole arrangement unclickable.
        let drawn = self.drawn_dock_sizes(window.viewport_size());
        // Built before the layout so each one can borrow the window to ask whether it has the
        // keyboard, which the layout below is too deep inside a builder chain to do.
        let left = self.render_dock(Dock::Left, drawn.left, window, cx);
        let bottom = self.render_dock(Dock::Bottom, drawn.bottom, window, cx);
        let right = self.render_dock(Dock::Right, drawn.right, window, cx);
        let left_divider = left.is_some().then(|| self.dock_divider(Dock::Left, cx));
        let bottom_divider = bottom
            .is_some()
            .then(|| self.dock_divider(Dock::Bottom, cx));
        let right_divider = right.is_some().then(|| self.dock_divider(Dock::Right, cx));
        let arrangement_pane = self.pane(Pane::Arrangement, window, cx);
        let status = self.render_status_bar(window.viewport_size().width, cx);
        let overlays = self.render_document_overlays(window, cx);
        // Files dragged in from the desktop, taken by the whole window rather than by one panel:
        // what a file is, is its extension, and which rectangle it was let go over is not
        // something a person should have to get right for a drop to be understood.
        let drop_ring = self.render_drop_ring(cx);

        self.input_root(cx)
            .id("root")
            .key_context(self.window_context())
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            // Chrome supplies its own tint; an opaque root would hide the native backdrop.
            .bg(theme.atelier.window_fill())
            .text_color(theme.text)
            .font(theme.font.clone())
            .text_size(theme.atelier.typography.size_md)
            .child(title_bar)
            .children(project_tabs)
            .children(transport)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .bg(theme.background)
                    // The left dock leads, then the arrangement with the bottom dock under it,
                    // then the right dock — so the bottom one spans the middle column rather than
                    // the whole window, which is what leaves the side docks full height. Only the
                    // middle column carries `flex_1().min_w_0()`, so a narrowing window takes the
                    // timeline and never a panel: a panel that shrank would move every hit test in
                    // it out from under the pointer.
                    .children(left)
                    .children(left_divider)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            // No `min_h_0` here: the arrangement asserts its own minimum height,
                            // and a wrapper that allowed shrinking past it would let the bottom
                            // dock push the lanes out of existence.
                            .child(arrangement_pane.flex().flex_1().child(arrangement))
                            .children(bottom_divider)
                            .children(bottom),
                    )
                    .children(right_divider)
                    .children(right),
            )
            .child(status)
            .child(drop_ring)
            .children(overlays)
            .children(menu_bar)
            .children(crate::titlebar::resize_handles(window))
            .into_any_element()
    }
}

impl AurisApp {
    pub(super) fn export_voice_credits(
        &self,
        target: AudioExportTarget,
        format: Option<AudioExportFormat>,
    ) -> Option<gpui::Div> {
        audio_export_ui::voice_credits(
            &self.session,
            target,
            format,
            self.language(),
            |id, key, text| {
                atelier::CopyButton::new(id, text)
                    .tooltip(self.t(key))
                    .copied_label(self.t(Key::CopiedToClipboard))
            },
        )
    }

    pub(crate) fn modal_blocks_document_actions(&self) -> bool {
        self.reference_score_claims_keys()
            || self.export_dialog.is_some()
            || self.export.is_some()
            || self.prompt.is_some()
    }

    /// Transient editors stay in the window that opened them.
    pub(crate) fn render_document_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (mut overlays, inline) = self.render_document_overlays_split(window, cx);
        overlays.extend(inline);
        overlays
    }

    /// [`Self::render_document_overlays`], with a prompt drawn in place apart from the rest.
    ///
    /// Atelier's inline field floats itself over the window, which gpui allows only outside
    /// another floating layer, so a host that floats its overlays has to place this one beside
    /// them rather than among them.
    pub(crate) fn render_document_overlays_split(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Option<AnyElement>) {
        let here = window.window_handle().window_id();
        if self.event_window.is_some_and(|id| id != here) {
            // The window an export was started from keeps showing it, and keeps its Cancel,
            // while the pointer is busy elsewhere.
            let overlay = (self.export_window() == Some(here))
                .then(|| self.render_export_overlay(false, cx))
                .flatten()
                .map(IntoElement::into_any_element);
            return (overlay.into_iter().collect(), None);
        }
        // A menu owns Enter/Space while open; they must not activate its focused trigger.
        let menu_open = self.menu.is_some() || self.menu_bar.is_some();
        if menu_open && self.menu_focus_return.is_none() {
            self.menu_focus_return = Some(window.focused(cx).unwrap_or_else(|| self.focus.clone()));
            window.focus(&self.menu_focus);
        } else if !menu_open
            && let Some(trigger) = self.menu_focus_return.take()
            && self.menu_focus.contains_focused(window, cx)
        {
            window.focus(&trigger);
        }
        let export_overlay = self.render_export_overlay(true, cx);
        let export_dialog = self.render_export_dialog(window, cx);
        let inline = self.inline_prompt_open(window);
        let prompt = self.render_prompt(window, cx);
        let palette = self.render_palette(cx);
        let menu = self.render_context_menu(window, cx);
        let mut overlays = Vec::new();
        if self.menu_bar.is_some() {
            overlays.push(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(crate::titlebar::HEIGHT)
                    .occlude()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close_menu_bar();
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }
        if let Some(element) = export_overlay {
            overlays.push(element.into_any_element());
        }
        if let Some(element) = export_dialog {
            overlays.push(element);
        }
        if let Some(element) = self.render_clip_processor(cx) {
            overlays.push(element);
        }

        let mut inline_prompt = None;
        if let Some(element) = prompt {
            if inline {
                inline_prompt = Some(element.into_any_element());
            } else {
                overlays.push(element.into_any_element());
            }
        }
        if let Some(element) = palette {
            overlays.push(element.into_any_element());
        }
        if let Some(element) = menu {
            overlays.push(element.into_any_element());
        }

        (overlays, inline_prompt)
    }

    /// Note commands shared by docked and independent score editors.
    pub(crate) fn note_editor_actions(&self, root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(Self::window_listener(cx, Self::on_nudge_notes_left))
            .on_action(Self::window_listener(cx, Self::on_nudge_notes_right))
            .on_action(Self::window_listener(cx, Self::on_delete_selection))
            .on_action(Self::window_listener(cx, Self::on_select_all_notes))
            .on_action(Self::window_listener(cx, Self::on_duplicate_notes))
            .on_action(Self::window_listener(cx, Self::on_cut_notes))
            .on_action(Self::window_listener(cx, Self::on_copy_notes))
            .on_action(Self::window_listener(cx, Self::on_paste_notes))
            .on_action(Self::window_listener(cx, Self::on_transpose_up))
            .on_action(Self::window_listener(cx, Self::on_transpose_down))
            .on_action(Self::window_listener(cx, Self::on_octave_up))
            .on_action(Self::window_listener(cx, Self::on_octave_down))
            .on_action(Self::window_listener(cx, Self::on_quantize_starts))
            .on_action(Self::window_listener(cx, Self::on_note_snap))
            .on_action(Self::window_listener(cx, Self::on_quantize_lengths))
            .on_action(Self::window_listener(cx, Self::on_quantize_notes))
            .on_action(Self::window_listener(cx, Self::on_next_tool))
            .on_action(Self::window_listener(cx, Self::on_undo))
            .on_action(Self::window_listener(cx, Self::on_redo))
            .on_action(Self::window_listener(cx, Self::on_zoom_in))
            .on_action(Self::window_listener(cx, Self::on_reveal_playhead))
            .on_action(Self::window_listener(cx, Self::on_zoom_out))
            .on_action(Self::window_listener(cx, Self::on_panic_stop))
    }

    /// Gesture and keyboard routing for an independent reference score.
    pub(crate) fn reference_editor_input(&self, cx: &mut Context<Self>) -> gpui::Div {
        let root = div();
        let root = if self.keys_are_claimed() {
            root
        } else {
            self.note_editor_actions(root, cx)
        };
        root.on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_key_down(cx.listener(Self::on_key_down))
    }

    /// Shared action and gesture routing for every document window.
    pub(crate) fn input_root(&self, cx: &mut Context<Self>) -> gpui::Div {
        let modal_blocks_document_actions = self.modal_blocks_document_actions();
        div()
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                this.claim_event_window(window);
                atelier::set_focus_visible(false, cx);
            }))
            .on_action(Self::window_listener(
                cx,
                |this, action: &crate::auxiliary_window::TogglePanelWindow, _, cx| {
                    if !this.modal_blocks_document_actions() {
                        this.toggle_panel_window(action.panel);
                        cx.notify();
                    }
                },
            ))
            .on_action(Self::window_listener(
                cx,
                |this, _: &actions::NextProjectTab, _, cx| this.cycle_project_tab(true, cx),
            ))
            .on_action(Self::window_listener(
                cx,
                |this, _: &actions::PreviousProjectTab, _, cx| this.cycle_project_tab(false, cx),
            ))
            .on_action(Self::window_listener(
                cx,
                |this, _: &actions::CloseProjectTab, _, cx| this.close_project_tab(cx),
            ))
            .when(modal_blocks_document_actions, |this| {
                // Consume Quit here so it cannot fall through to the application fallback.
                this.on_action(|_: &actions::Quit, _, _| {})
            })
            // The native menu dispatches actions without consulting key contexts. Register no
            // document actions while a modal owns the window, including prompts and export
            // sheets whose keyboard context already shields them from ordinary shortcuts.
            .when(!modal_blocks_document_actions, |this| {
                self.note_editor_actions(this, cx)
                    .on_action(Self::window_listener(cx, Self::on_toggle_play))
                    .on_action(Self::window_listener(cx, Self::on_return_to_zero))
                    .on_action(Self::window_listener(cx, Self::on_toggle_loop))
                    .on_action(Self::window_listener(cx, Self::on_toggle_metronome))
                    .on_action(Self::window_listener(cx, Self::on_toggle_recording))
                    .on_action(Self::window_listener(cx, Self::on_toggle_monitoring))
                    .on_action(Self::window_listener(cx, Self::on_toggle_musical_typing))
                    .on_action(Self::window_listener(cx, Self::on_toggle_step_input))
                    .on_action(Self::window_listener(cx, Self::on_midi_octave_down))
                    .on_action(Self::window_listener(cx, Self::on_midi_octave_up))
                    .on_action(Self::window_listener(cx, Self::on_toggle_punch))
                    .on_action(Self::window_listener(cx, Self::on_new_project))
                    .on_action(Self::window_listener(cx, Self::on_open_project))
                    .on_action(Self::window_listener(cx, Self::on_quit))
                    .on_action(Self::window_listener(cx, Self::on_accompany_melody))
                    .on_action(Self::window_listener(cx, Self::on_balance_levels))
                    .on_action(Self::window_listener(cx, Self::on_save_project))
                    .on_action(Self::window_listener(cx, Self::on_save_project_as))
                    .on_action(Self::window_listener(cx, Self::on_name_version))
                    .on_action(Self::window_listener(cx, Self::on_import_audio))
                    .on_action(Self::window_listener(cx, Self::on_import_soundfont))
                    .on_action(Self::window_listener(cx, Self::on_import_midi))
                    .on_action(Self::window_listener(cx, Self::on_export_midi))
                    .on_action(Self::window_listener(cx, Self::on_export_singer_frames))
                    .on_action(Self::window_listener(cx, Self::on_export_video))
                    .on_action(Self::window_listener(cx, Self::on_choose_singer_voice))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::FindVoices, _, cx| {
                            this.open_voice_map(cx);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(cx, Self::on_next_singer_speaker))
                    .on_action(Self::window_listener(cx, Self::on_sing))
                    .on_action(Self::window_listener(cx, Self::on_collect_assets))
                    .on_action(Self::window_listener(cx, Self::on_export_audio))
                    .on_action(Self::window_listener(cx, Self::on_export_cycle))
                    .on_action(Self::window_listener(cx, Self::on_export_stems))
                    .on_action(Self::window_listener(cx, Self::on_export_sections))
                    .on_action(Self::window_listener(cx, Self::on_open_recent))
                    .on_action(Self::window_listener(cx, Self::on_show_about))
                    .on_action(Self::window_listener(cx, Self::on_check_for_updates))
                    .on_action(Self::window_listener(cx, Self::on_add_instrument_track))
                    .on_action(Self::window_listener(cx, Self::on_add_drum_track))
                    .on_action(Self::window_listener(cx, Self::on_add_singer_track))
                    .on_action(Self::window_listener(cx, Self::on_add_audio_track))
                    .on_action(Self::window_listener(cx, Self::on_add_bus_track))
                    .on_action(Self::window_listener(cx, Self::on_duplicate_track))
                    .on_action(Self::window_listener(cx, Self::on_toggle_track_mute))
                    .on_action(Self::window_listener(cx, Self::on_toggle_track_solo))
                    .on_action(Self::window_listener(cx, Self::on_select_previous_track))
                    .on_action(Self::window_listener(cx, Self::on_select_next_track))
                    .on_action(Self::window_listener(cx, Self::on_step_back))
                    .on_action(Self::window_listener(cx, Self::on_step_forward))
                    .on_action(Self::window_listener(cx, Self::on_nudge_clips_left))
                    .on_action(Self::window_listener(cx, Self::on_nudge_clips_right))
                    .on_action(Self::window_listener(cx, Self::on_delete_track))
                    .on_action(Self::window_listener(cx, Self::on_cut_clips))
                    .on_action(Self::window_listener(cx, Self::on_copy_clips))
                    .on_action(Self::window_listener(cx, Self::on_paste_clips))
                    .on_action(Self::window_listener(cx, Self::on_select_all_clips))
                    .on_action(Self::window_listener(cx, Self::on_duplicate_clip))
                    .on_action(Self::window_listener(cx, Self::on_split_clip))
                    .on_action(Self::window_listener(cx, Self::on_join_clips))
                    .on_action(Self::window_listener(cx, Self::on_toggle_clip_mute))
                    .on_action(Self::window_listener(cx, Self::on_toggle_clip_loop))
                    .on_action(Self::window_listener(cx, Self::on_set_tempo))
                    .on_action(Self::window_listener(cx, Self::on_set_time_signature))
                    .on_action(Self::window_listener(cx, Self::on_cycle_grid))
                    .on_action(Self::window_listener(cx, Self::on_go_to_position))
                    .on_action(Self::window_listener(cx, Self::on_increase_track_height))
                    .on_action(Self::window_listener(cx, Self::on_decrease_track_height))
                    .on_action(Self::window_listener(cx, Self::on_toggle_library))
                    .on_action(Self::window_listener(cx, Self::on_toggle_inspector))
                    .on_action(Self::window_listener(cx, Self::on_toggle_piano_roll))
                    .on_action(Self::window_listener(cx, Self::on_toggle_mixer))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::ToggleTrackGrid, window, cx| {
                            this.set_track_grid(!this.track_grid.open);
                            this.focus_pane(Pane::Arrangement, window);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(cx, Self::on_toggle_log))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::ReportProblem, _, cx| {
                            this.open_issue_report(None, cx);
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::OpenLogFolder, _, cx| this.open_log_folder(cx),
                    ))
                    .on_action(Self::window_listener(cx, Self::on_toggle_agent))
                    .on_action(Self::window_listener(cx, Self::on_open_in_codex_desktop))
                    .on_action(Self::window_listener(cx, Self::on_open_in_claude_desktop))
                    .on_action(Self::window_listener(
                        cx,
                        Self::on_open_in_antigravity_desktop,
                    ))
                    .on_action(Self::window_listener(cx, Self::on_open_in_opencode_desktop))
                    .on_action(Self::window_listener(cx, Self::on_open_in_t3_code))
                    .on_action(Self::window_listener(cx, Self::on_open_in_codex_cli))
                    .on_action(Self::window_listener(cx, Self::on_open_in_claude_code_cli))
                    .on_action(Self::window_listener(cx, Self::on_open_in_antigravity_cli))
                    .on_action(Self::window_listener(cx, Self::on_open_in_opencode_cli))
                    .on_action(Self::window_listener(cx, Self::on_toggle_history))
                    .on_action(Self::window_listener(cx, Self::on_toggle_structure_lane))
                    .on_action(Self::window_listener(cx, Self::on_toggle_key_lane))
                    .on_action(Self::window_listener(cx, Self::on_toggle_chord_lane))
                    .on_action(Self::window_listener(cx, Self::on_toggle_lyrics_lane))
                    .on_action(Self::window_listener(cx, Self::on_toggle_tempo_marks))
                    .on_action(Self::window_listener(cx, Self::on_toggle_bend_lane))
                    .on_action(Self::window_listener(cx, Self::on_toggle_event_list))
                    .on_action(Self::window_listener(cx, Self::on_toggle_modulation_lane))
                    .on_action(Self::window_listener(cx, Self::on_open_settings))
                    .on_action(Self::window_listener(cx, Self::on_open_command_palette))
                    .on_action(Self::window_listener(cx, Self::on_open_menu_bar))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::AnalyzeSelectedChords, _, cx| {
                            this.open_analysis_command(AnalysisCommand::SelectedChords, cx)
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::AnalyzeAllChords, _, cx| {
                            this.open_analysis_command(AnalysisCommand::AllChords, cx)
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::OpenDrumAnalysis, _, cx| {
                            this.open_analysis_command(AnalysisCommand::Drums, cx)
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::OpenAnalysisResults, _, cx| {
                            this.open_analysis_command(AnalysisCommand::Results, cx)
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::ToggleVisualizer, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Toggle);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerSource, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Source);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerFreeze, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Freeze);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerTap, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Tap);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerAverage, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Average);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerPeaks, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Peaks);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerSave, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Save);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerReset, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Reset);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerTimebase, _, cx| {
                            this.visualizer_command(super::visualizer::VisualizerCommand::Timebase);
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerLoudnessReset, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::LoudnessReset,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerSpectrumChannel, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::SpectrumChannel,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerCorrelationReset, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::CorrelationReset,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerOscilloscopeGain, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::OscilloscopeGain,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerStereoAutoGain, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::StereoAutoGain,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(
                        cx,
                        |this, _: &actions::VisualizerChromaOrder, _, cx| {
                            this.visualizer_command(
                                super::visualizer::VisualizerCommand::ChromaOrder,
                            );
                            cx.notify();
                        },
                    ))
                    .on_action(Self::window_listener(cx, Self::on_focus_next_pane))
                    .on_action(Self::window_listener(cx, Self::on_focus_previous_pane))
            })
            // Drags are tracked on the root so they keep working after the pointer leaves the
            // control that started them, which is what makes a fader usable.
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            // …and a release *outside* the window ends them too. Letting go over the desktop is
            // what a user does when they have dragged a fader to the end of its travel, and
            // without this the drag never finishes: the pointer comes back still holding the
            // clip, and the transaction it opened silently eats every edit made afterwards.
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_key_down(Self::window_listener(cx, Self::on_key_down))
            .capture_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, window, cx| {
                if this.menu_activation.as_ref().is_some_and(|(id, key)| {
                    *id == window.window_handle().window_id() && *key == event.keystroke.key
                }) {
                    this.menu_activation = None;
                    // Menu teardown can restore a button before this release arrives.
                    cx.stop_propagation();
                }
                if event.keystroke.key == "space"
                    && this.transport_space_window.take()
                        == Some(window.window_handle().window_id())
                {
                    // Capture before GPUI turns the transport gesture into another button click.
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(Self::on_key_up))
    }

    /// The wrapper that makes a panel a place the keyboard can be.
    ///
    /// Four things, and a panel missing any one of them is a panel whose bindings sometimes work:
    /// a focus handle to be focused, a key context so its own bindings are on the dispatch path
    /// while it is, a tab stop so the keyboard can get there without the mouse, and a ring so the
    /// user can see where it went.
    pub(crate) fn pane(&self, pane: Pane, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let focused = self.pane_focused(pane, window, cx);
        let ring = if focused {
            self.theme.accent_soft
        } else {
            // Painted either way rather than added on focus: a border that appeared would move
            // every hit test in the panel by a pixel at the moment the user clicked into it.
            gpui::transparent_black()
        };
        div()
            // The tab order is on the handle rather than here: `div().tab_index(n)` is copied
            // onto a handle gpui made itself and silently ignored for one the application owns.
            // See `PaneFocus::new`.
            .track_focus(self.panes.handle(pane))
            .when_some(self.pane_context(pane), |this, context| {
                this.key_context(context)
            })
            // Capture, so the panel takes the keyboard however deep in it the press lands and
            // whatever that press goes on to do. A click on a fader is still a click on the
            // mixer, and the handler that moves the fader stops the event before the bubble
            // phase would ever reach here.
            .capture_any_mouse_down(cx.listener(
                move |this, _: &gpui::MouseDownEvent, window, cx| {
                    this.focus_pane(pane, window);
                    cx.notify();
                },
            ))
            .border_1()
            .border_color(ring)
    }

    /// One dock, as the panel it is showing, or nothing when it is showing none.
    ///
    /// A dock is a size and a place; what fills it is whichever of its panels is up, so the
    /// wrapper is built here and the panel itself has no idea where it has been put.
    fn render_dock(
        &mut self,
        dock: Dock,
        size: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let panel = self.panels.showing(dock)?;
        let wrapper = self
            .pane(panel.pane(), window, cx)
            .flex_shrink_0()
            .flex()
            // Clipped, because a panel can now be given a dock it was never laid out for: the
            // roll's header strip is wider than a side column, and without this it would paint
            // its zoom slider across the arrangement next door.
            .overflow_hidden()
            // And *sized* by its dock rather than by what is in it, on the axis the dock does not
            // measure. Without this the bottom dock took the width of the widest thing in the
            // panel — the roll's header strip is over a thousand pixels of it — and grew straight
            // through the middle column and out past the window, taking the two controls at the
            // end of that strip somewhere no pointer could reach. `overflow_hidden` hid the
            // damage without preventing it.
            .min_w_0()
            .min_h_0();
        let content = self.render_panel(panel, window, cx);
        Some(
            match dock.is_side() {
                true => wrapper.w(size),
                false => wrapper.h(size).w_full(),
            }
            .child(content),
        )
    }

    /// The sizes the three docks are drawn at in a window this size.
    ///
    /// A shut dock asks for nothing, so the arrangement is only made to share with panels that
    /// are actually on screen.
    fn drawn_dock_sizes(&self, viewport: gpui::Size<Pixels>) -> DrawnDocks {
        let asked = |dock: Dock| match self.panels.showing(dock) {
            Some(_) => self.panels.size(dock),
            None => px(0.0),
        };
        // Atelier's density thresholds are the responsive contract for desktop panes. Below the
        // sidebar threshold, navigation folds away while the selected work surface stays reachable.
        let collapse_sidebar = viewport.width <= self.theme.atelier.density.sidebar_width;
        // Keep the selected trailing work surface reachable. `side_widths` clamps it against the
        // arrangement minimum after the leading navigation dock has folded away.
        // The headers sit in the same column as the lanes, so they are part of what has to be
        // kept — the minimum is a width for the *lanes*, which is what `resize_dock` compares a
        // dragged splitter against.
        // The header column is part of the arrangement's usable width even after the leading
        // navigation dock folds. Keeping it here prevents the timeline lanes from collapsing to
        // zero while a trailing work panel remains available on a narrow window.
        let keep = PanelLayout::MIN_ARRANGEMENT_WIDTH + self.panels.header_width;
        let (left, right) = PanelLayout::side_widths(
            (
                if collapse_sidebar {
                    px(0.0)
                } else {
                    asked(Dock::Left)
                },
                asked(Dock::Right),
            ),
            viewport.width,
            keep,
        );
        DrawnDocks {
            left,
            right,
            bottom: PanelLayout::bottom_height(
                asked(Dock::Bottom),
                viewport.height,
                // Keep the dock's drawn size and drag limit on the same responsive chrome.
                self.chrome_height() + self.project_tabs_height(),
            ),
        }
    }

    /// What one panel draws.
    pub(crate) fn render_panel(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match panel {
            Panel::Library => self.render_library(window, cx).into_any_element(),
            Panel::PianoRoll if self.editing_a_drum_clip() => self.render_drum_editor(window, cx),
            Panel::PianoRoll => self.render_piano_roll(window, cx),
            Panel::Mixer => self.render_mixer(window, cx).into_any_element(),
            Panel::Inspector => self.render_inspector(window, cx).into_any_element(),
            Panel::Log => self.render_log(window, cx).into_any_element(),
            Panel::Agent => self.render_agent_panel(window, cx),
            Panel::History => self.render_history(window, cx).into_any_element(),
        }
    }

    /// The strip between a dock and the arrangement, which drags to resize it.
    fn dock_divider(&self, dock: Dock, cx: &mut Context<Self>) -> AnyElement {
        let axis = match dock.is_side() {
            true => Axis::Vertical,
            false => Axis::Horizontal,
        };
        splitter(
            ("split-dock", dock as usize),
            axis,
            &self.theme,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, _| {
                let start_size = this.panels.size(dock);
                // The axis the dock is measured along, which is the one its divider slides on.
                let start = match dock.is_side() {
                    true => event.position.x,
                    false => event.position.y,
                };
                this.begin_drag(Drag::ResizeDock {
                    dock,
                    start,
                    start_size,
                });
            }),
        )
        .into_any_element()
    }

    /// Moves the keyboard to the next panel, or the previous one.
    ///
    /// gpui walks the tab stops that were actually painted, so a hidden library or a shut dock
    /// drops out of the cycle without anything here having to know which panels are up.
    fn on_focus_next_pane(
        &mut self,
        _: &actions::FocusNextPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus_next();
        cx.notify();
    }

    fn on_focus_previous_pane(
        &mut self,
        _: &actions::FocusPreviousPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus_prev();
        cx.notify();
    }

    /// The short form shown before the native destination picker.
    fn render_export_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = *self.export_dialog.as_ref()?;
        let theme = self.theme.clone();
        let title = match dialog.target {
            AudioExportTarget::Mix => self.t(Key::DialogExportWav),
            AudioExportTarget::Cycle => self.t(Key::CmdExportCycle),
            AudioExportTarget::Stems => self.t(Key::CmdExportStems),
            AudioExportTarget::Sections => self.t(Key::CmdExportSections),
        };
        let project_rate = self.project().sample_rate;
        let controls = export_dialog_controls(dialog, project_rate);
        debug_assert!(controls.len() <= crate::app::ModalFocus::EXPORT_OPTION_COUNT);
        let focus_for = |control| {
            let index = controls
                .iter()
                .position(|candidate| *candidate == control)
                .expect("every rendered export option participates in keyboard focus");
            self.modal_focus.export_option(index).clone()
        };
        let formats = audio_export_ui::FORMATS
            .into_iter()
            .map(|format| {
                let focus = focus_for(ExportDialogControl::Format(format));
                let id = match format {
                    AudioExportFormat::Wav => "export-format-wav",
                    AudioExportFormat::Flac => "export-format-flac",
                    AudioExportFormat::Mp3 => "export-format-mp3",
                    AudioExportFormat::Ogg => "export-format-ogg",
                };
                button_enabled(
                    id,
                    self.t(audio_export_ui::format_key(format)),
                    ButtonStyle::Normal,
                    ButtonState::Enabled(Latch::from(dialog.settings.format == format)),
                    theme.accent,
                    &theme,
                    cx.listener(move |this, _, _, cx| {
                        let project_rate = this.project().sample_rate;
                        if let Some(dialog) = this.export_dialog.as_mut() {
                            dialog.settings.format = format;
                            dialog.settings.normalize_for_project_rate(project_rate);
                        }
                        cx.notify();
                    }),
                )
                .track_focus(&focus)
                .into_any_element()
            })
            .collect::<Vec<_>>();

        let depths = audio_export_ui::depths(dialog.settings.format)
            .iter()
            .copied()
            .map(|depth| {
                let focus = focus_for(ExportDialogControl::Depth(depth));
                button_enabled(
                    ("export-depth", u64::from(depth.bits())),
                    self.t(audio_export_ui::depth_key(depth)),
                    ButtonStyle::Normal,
                    ButtonState::Enabled(Latch::from(dialog.settings.bit_depth == depth)),
                    theme.accent,
                    &theme,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = this.export_dialog.as_mut() {
                            dialog.settings.bit_depth = depth;
                        }
                        cx.notify();
                    }),
                )
                .track_focus(&focus)
                .into_any_element()
            })
            .collect::<Vec<_>>();

        let rates = audio_export_ui::rates(dialog.settings, project_rate);
        let rate_buttons = rates
            .into_iter()
            .map(|rate| {
                let focus = focus_for(ExportDialogControl::Rate(rate));
                let id = ("export-rate", u64::from(rate.unwrap_or(0)));
                let label = audio_export_ui::rate_label(self.language(), rate, project_rate);
                button_enabled(
                    id,
                    label,
                    ButtonStyle::Normal,
                    ButtonState::Enabled(Latch::from(dialog.settings.sample_rate == rate)),
                    theme.accent,
                    &theme,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = this.export_dialog.as_mut() {
                            dialog.settings.sample_rate = rate;
                        }
                        cx.notify();
                    }),
                )
                .track_focus(&focus)
                .into_any_element()
            })
            .collect::<Vec<_>>();

        let bitrates = if matches!(dialog.settings.format, AudioExportFormat::Mp3) {
            audio_export_ui::MP3_BITRATES
                .into_iter()
                .map(|bitrate| {
                    let focus = focus_for(ExportDialogControl::Bitrate(bitrate));
                    button_enabled(
                        ("export-bitrate", u64::from(bitrate.kbps())),
                        format!("{} kbps", bitrate.kbps()),
                        ButtonStyle::Normal,
                        ButtonState::Enabled(Latch::from(dialog.settings.mp3_bitrate == bitrate)),
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = this.export_dialog.as_mut() {
                                dialog.settings.mp3_bitrate = bitrate;
                            }
                            cx.notify();
                        }),
                    )
                    .track_focus(&focus)
                    .into_any_element()
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        let quality = (dialog.settings.format == AudioExportFormat::Ogg).then(|| {
            let choices = audio_export_ui::VORBIS_QUALITIES.map(|quality| {
                let focus = focus_for(ExportDialogControl::VorbisQuality(quality));
                button_enabled(
                    ("export-vorbis-quality", u64::from(quality.level())),
                    audio_export_ui::vorbis_quality_label(quality),
                    ButtonStyle::Normal,
                    ButtonState::Enabled(Latch::from(dialog.settings.vorbis_quality == quality)),
                    theme.accent,
                    &theme,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = this.export_dialog.as_mut() {
                            dialog.settings.vorbis_quality = quality;
                        }
                        cx.notify();
                    }),
                )
                .track_focus(&focus)
                .into_any_element()
            });
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(self.t(Key::ExportVorbisQuality)),
                )
                .child(div().flex().flex_wrap().gap_2().children(choices))
        });

        let dither = if dialog.settings.dither_applies() {
            let focus = focus_for(ExportDialogControl::Dither);
            button_enabled(
                "export-dialog-dither",
                self.t(if dialog.settings.dither {
                    Key::ValueOn
                } else {
                    Key::ValueOff
                }),
                ButtonStyle::Normal,
                ButtonState::Enabled(Latch::from(dialog.settings.dither)),
                theme.accent,
                &theme,
                cx.listener(|this, _, _, cx| {
                    if let Some(dialog) = this.export_dialog.as_mut() {
                        dialog.settings.dither = !dialog.settings.dither;
                    }
                    cx.notify();
                }),
            )
            .track_focus(&focus)
            .into_any_element()
        } else {
            button_enabled(
                "export-dialog-dither-disabled",
                self.t(Key::ValueOff),
                ButtonStyle::Normal,
                ButtonState::Disabled,
                theme.accent,
                &theme,
                |_, _, _| {},
            )
            .into_any_element()
        };

        let toggle = |id: &'static str,
                      control: ExportDialogControl,
                      label: Key,
                      on: bool,
                      cx: &mut Context<Self>| {
            button_enabled(
                id,
                self.t(label),
                ButtonStyle::Normal,
                ButtonState::Enabled(Latch::from(on)),
                theme.accent,
                &theme,
                cx.listener(move |this, _, _, cx| this.apply_export_dialog_control(control, cx)),
            )
            .track_focus(&focus_for(control))
            .into_any_element()
        };
        let disabled = |id: &'static str, label: Key| {
            button_enabled(
                id,
                self.t(label),
                ButtonStyle::Normal,
                ButtonState::Disabled,
                theme.accent,
                &theme,
                |_, _, _| {},
            )
            .into_any_element()
        };
        let shaping_toggles = if export_dialog_shapes(dialog.target) {
            let mut toggles = Vec::new();
            if dialog.offers_intro_loop() {
                toggles.push(match dialog.intro_loop {
                    Some(on) => toggle(
                        "export-intro-loop",
                        ExportDialogControl::IntroLoop,
                        Key::ExportIntroLoop,
                        on,
                        cx,
                    ),
                    None => disabled("export-intro-loop-disabled", Key::ExportIntroLoop),
                });
            }
            toggles.push(if dialog.writes_intro_loop() {
                disabled("export-trim-silence-disabled", Key::ExportTrimSilence)
            } else {
                toggle(
                    "export-trim-silence",
                    ExportDialogControl::TrimSilence,
                    Key::ExportTrimSilence,
                    dialog.settings.trim_silence,
                    cx,
                )
            });
            toggles.push(toggle(
                "export-mono",
                ExportDialogControl::Mono,
                Key::ExportMono,
                dialog.settings.mono,
                cx,
            ));
            toggles
        } else {
            Vec::new()
        };
        let intro_loop_note = dialog.offers_intro_loop().then(|| {
            div().text_xs().text_color(theme.text_faint).child(self.t(
                if dialog.intro_loop.is_some() {
                    Key::ExportIntroLoopNote
                } else {
                    Key::ExportIntroLoopUnavailable
                },
            ))
        });
        let normalize_choices = if export_dialog_shapes(dialog.target) {
            auris_session::ExportNormalize::CHOICES
                .into_iter()
                .enumerate()
                .map(|(index, normalize)| {
                    let control = ExportDialogControl::Normalize(normalize);
                    button_enabled(
                        ("export-normalize", index as u64),
                        self.t(audio_export_ui::normalize_key(normalize)),
                        ButtonStyle::Normal,
                        ButtonState::Enabled(Latch::from(dialog.settings.normalize == normalize)),
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            this.apply_export_dialog_control(control, cx)
                        }),
                    )
                    .track_focus(&focus_for(control))
                    .into_any_element()
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        let section = |label| {
            div().flex().flex_col().flex_shrink_0().gap_2().child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(self.t(label)),
            )
        };
        let choices = |buttons: Vec<AnyElement>| div().flex().flex_wrap().gap_2().children(buttons);
        let note = |key| {
            div()
                .text_xs()
                .text_color(theme.text_faint)
                .child(self.t(key))
        };
        let lossless = !dialog.settings.format.is_lossy();
        let settings = div()
            .id("export-settings")
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.export_scroll)
            .child(section(Key::ExportFormat).child(choices(formats)))
            .when(lossless, |body| {
                body.child(section(Key::ExportBitDepth).child(choices(depths)))
            })
            .child(section(Key::ExportRate).child(choices(rate_buttons)))
            .when(dialog.settings.format == AudioExportFormat::Mp3, |body| {
                body.child(section(Key::ExportBitrate).child(choices(bitrates)))
            })
            .children(quality.map(|quality| quality.flex_shrink_0()))
            .when(lossless, |body| {
                body.child(
                    section(Key::ExportDither)
                        .child(dither)
                        .child(note(Key::ExportDitherNote)),
                )
            })
            .when(export_dialog_shapes(dialog.target), |body| {
                body.child(
                    section(Key::ExportShaping)
                        .child(choices(shaping_toggles))
                        .children(intro_loop_note),
                )
                .child(
                    section(Key::ExportNormalize)
                        .child(choices(normalize_choices))
                        .child(
                            note(Key::ExportShapingNote)
                                .debug_selector(|| "export-shaping-note".into()),
                        ),
                )
            })
            .children(
                self.export_voice_credits(dialog.target, Some(dialog.settings.format))
                    .map(|credits| credits.flex_shrink_0()),
            );

        // Resolve the width before measuring wrapped notes. A flex item with a percentage
        // width and a separate cap can retain the height measured at a narrower width.
        let width = (window.viewport_size().width * 0.88).min(px(520.0));
        Some(
            div()
                .id("export-dialog-overlay")
                .debug_selector(|| "export-dialog-overlay".to_string())
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(Theme::translucent(theme.background, 0.72))
                .occlude()
                .child(
                    div()
                        .id("export-dialog")
                        .debug_selector(|| "export-dialog".to_string())
                        .flex()
                        .flex_col()
                        .gap_3()
                        .w(width)
                        .flex_shrink_0()
                        .max_h(relative(0.9))
                        .p_4()
                        .rounded(crate::theme::Metrics::RADIUS_LG)
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_sm()
                                .text_color(theme.text)
                                .child(title),
                        )
                        .child(settings)
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .pt_1()
                                .child(
                                    button_enabled(
                                        "export-dialog-cancel",
                                        self.t(Key::Cancel),
                                        ButtonStyle::Normal,
                                        ButtonState::Enabled(Latch::Off),
                                        theme.accent,
                                        &theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.export_dialog = None;
                                            cx.notify();
                                        }),
                                    )
                                    .track_focus(self.modal_focus.export_cancel()),
                                )
                                .child(
                                    button_enabled(
                                        "export-dialog-confirm",
                                        self.t(Key::Export),
                                        ButtonStyle::Primary,
                                        ButtonState::Enabled(Latch::Off),
                                        theme.accent,
                                        &theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.confirm_export_dialog(cx);
                                        }),
                                    )
                                    .track_focus(self.modal_focus.export_confirm()),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The utility window an export was started from, while it is still open.
    fn export_window(&self) -> Option<gpui::WindowId> {
        let id = self.export.as_ref()?.window?;
        self.auxiliary_windows
            .values()
            .any(|handle| handle.window_id() == id)
            .then_some(id)
    }

    /// A modal-ish overlay shown while an export runs.
    ///
    /// `focused` is false for the copy drawn in the window an export was started from while
    /// another window has the input: one focus handle cannot be tracked in two windows, and the
    /// keyboard is in the other one.
    fn render_export_overlay(
        &self,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let export = self.export.as_ref()?;
        let theme = self.theme.clone();
        let fraction = export.fraction();
        let outcome = export.outcome();
        let finished = outcome != ExportOutcome::Running;
        let failed = outcome == ExportOutcome::Failed;
        let message = match &export.result {
            Some(Ok(summary)) => summary.clone(),
            Some(Err(error)) => error.clone(),
            // The press is acknowledged before the render notices it: a block has to finish
            // first, and an overlay that looked untouched for that long reads as a dead button.
            None if export.cancelling() => self.t(Key::ExportCancelling).to_string(),
            None => messages::rendering(self.language(), export.path.display().to_string()),
        };

        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(Theme::translucent(theme.background, 0.72))
                // Export is the longest thing this application does, and the screen went dim
                // while every click still landed on the arrangement underneath it.
                .occlude()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .w(relative(0.88))
                        .max_w(px(420.0))
                        .p_4()
                        .rounded(crate::theme::Metrics::RADIUS_LG)
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.text)
                                .child(self.t(Key::Export)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .text_xs()
                                .text_color(if failed {
                                    theme.danger
                                } else {
                                    theme.text_muted
                                })
                                .when(!finished, |row| {
                                    row.child(crate::ui::widgets::activity_indicator(
                                        "export-activity",
                                        theme.accent_text,
                                    ))
                                })
                                .child(div().flex_1().min_w_0().truncate().child(message))
                                .child(
                                    div()
                                        .id("export-progress-percentage")
                                        .debug_selector(|| "export-progress-percentage".to_string())
                                        .child(format!("{:.0}%", fraction * 100.0)),
                                ),
                        )
                        .child(
                            div()
                                .id("export-progress-bar")
                                .debug_selector(|| "export-progress-bar".to_string())
                                .h(px(6.0))
                                .w_full()
                                .rounded(crate::theme::Metrics::RADIUS_SM)
                                .overflow_hidden()
                                .bg(theme.surface_sunken)
                                .child(
                                    // A render that failed used to fill this bar to the end in
                                    // the accent colour, which is exactly what a finished one
                                    // looks like — a completed export with no file at the end
                                    // of it. It stops where it got to, in the colour of a
                                    // failure.
                                    // Only a render that reached the end fills the bar. One
                                    // that was stopped part way stops there too, in the quiet
                                    // colour: full and grey would claim a file, full and red
                                    // would claim a fault.
                                    div()
                                        .id("export-progress-fill")
                                        .debug_selector(|| "export-progress-fill".to_string())
                                        .h_full()
                                        .w(relative(match outcome {
                                            ExportOutcome::Wrote => 1.0,
                                            _ => fraction,
                                        }))
                                        .bg(match outcome {
                                            ExportOutcome::Failed => theme.danger,
                                            ExportOutcome::Stopped => theme.text_faint,
                                            _ => theme.accent,
                                        }),
                                ),
                        )
                        .when(finished, |this| {
                            this.child(
                                crate::ui::widgets::button_enabled(
                                    "export-close",
                                    self.t(Key::Close),
                                    crate::ui::widgets::ButtonStyle::Primary,
                                    crate::ui::widgets::ButtonState::Enabled(
                                        crate::ui::widgets::Latch::Off,
                                    ),
                                    theme.accent,
                                    &theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.export = None;
                                        cx.notify();
                                    }),
                                )
                                .when(focused, |button| {
                                    button.track_focus(self.modal_focus.export_cancel())
                                }),
                            )
                        })
                        // Export is the longest thing this application does, and until now the
                        // only way out of a bounce started by mistake — the wrong region, the
                        // wrong rate, a track left muted — was to sit through it or kill the
                        // window. The render stops at the end of its current block and no file
                        // is written, because the file is written after the render, not during.
                        .when(!finished, |this| {
                            this.child(
                                crate::ui::widgets::button_enabled(
                                    "export-cancel",
                                    self.t(Key::Cancel),
                                    crate::ui::widgets::ButtonStyle::Normal,
                                    crate::ui::widgets::ButtonState::Enabled(
                                        crate::ui::widgets::Latch::Off,
                                    ),
                                    theme.accent,
                                    &theme,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(export) = this.export.as_ref() {
                                            export.cancel();
                                        }
                                        cx.notify();
                                    }),
                                )
                                .when(focused, |button| {
                                    button.track_focus(self.modal_focus.export_cancel())
                                }),
                            )
                        }),
                ),
        )
    }

    /// The window's drop target: it takes the file, and says so before the file is let go.
    ///
    /// Absolute and always present rather than added when a drag arrives: a border that appeared
    /// would inset the whole window by two pixels at the moment a file crossed into it, moving
    /// every lane out from under the pointer that is about to let go.
    ///
    /// The drop is taken *here* rather than on the root, and not only so that the rectangle which
    /// lights up is the rectangle that acts. A `drag_over` style is applied to a hitbox, and gpui
    /// gives an element a hitbox for a drop listener but not for a drag-over style alone — with
    /// the listener on the root this element had none, and the border never lit up at all.
    ///
    /// It stays dark for a drag holding nothing readable, so a folder or a PDF says beforehand
    /// that it is not going to be understood.
    fn render_drop_ring(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let accent = self.theme.accent;
        let agent_bounds = self.agent_chat.drop_bounds.clone();
        let agent_visible =
            self.panels.is_open(Panel::Agent) && !self.panels.is_detached(Panel::Agent);
        div()
            .id("drop-ring")
            .absolute()
            .inset_0()
            .border_2()
            .border_color(gpui::transparent_black())
            .on_drop(cx.listener(Self::on_files_dropped))
            .drag_over::<gpui::ExternalPaths>(move |style, paths, window, _| {
                if agent_visible
                    && agent_bounds
                        .get()
                        .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
                {
                    return style;
                }
                match drop_action(paths.paths()).takes_anything() {
                    true => style.border_color(accent),
                    false => style,
                }
            })
    }

    /// Files dragged onto the window from the desktop.
    ///
    /// Only *where* is decided here; what a drop means is [`crate::ui::drop::drop_action`]'s. Audio
    /// lands where it was let go when that was over the lanes, snapped to the grid the way a clip
    /// dragged there would be, and at the playhead otherwise — over a panel, the transport or the
    /// track headers there is no position under the pointer to read.
    fn on_files_dropped(
        &mut self,
        paths: &gpui::ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.route_files_dropped(paths.paths(), window, cx);
    }

    /// Route a platform file drop at the current pointer to attachments or document import.
    pub(crate) fn route_files_dropped(
        &mut self,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panels.is_open(Panel::Agent) && !self.panels.is_detached(Panel::Agent) {
            if self.agent_terminal.mode == crate::ui::agent_terminal::AgentPanelMode::Terminal
                && self
                    .agent_terminal
                    .drop_bounds
                    .get()
                    .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
                && self.agent_terminal_accept_drop(paths, window, cx)
            {
                cx.stop_propagation();
                return;
            }
            if self
                .agent_chat
                .drop_bounds
                .get()
                .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
            {
                self.agent_attach_files(paths, cx);
                cx.stop_propagation();
                return;
            }
        }
        let start = match lanes_offset(window.mouse_position(), self.canvas.lanes.get()) {
            Some(x) => self.snap(self.timeline.x_to_tick(x)).max_zero(),
            None => self.playhead_ticks(),
        };
        self.accept_drop(paths.to_vec(), start, cx);
    }

    /// Follows the gesture in progress, wherever the pointer has got to.
    ///
    /// Registered on the root so a drag survives the pointer leaving the control that began it,
    /// which is what makes a fader usable. **An overlay that occludes has to register it again**:
    /// the hit test stops at the first blocking hitbox, so everything painted before that one —
    /// the root among them — reads as un-hovered, and gpui runs a bubble-phase `on_mouse_move`
    /// only on a hitbox that is hovered. Without it a slider inside the overlay takes the press
    /// and then sits still however far the pointer travels.
    pub(crate) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A key of the drawn keyboard held by a pointer that is no longer pressing anything is a
        // key whose release never arrived: letting go over another application, or off the edge of
        // the screen, is a mouse-up the platform hands to somebody else. Checked before the drag,
        // because there is no drag in that gesture and the note has to stop either way.
        if event.pressed_button.is_none() {
            self.release_typed_key();
        }
        if let Some(Drag::NoteCopy {
            pressed_at: Some(from),
            ..
        }) = &self.drag
            && (event.pressed_button != Some(gpui::MouseButton::Left)
                || !past_drag_threshold(*from, event.position)
                || !self.start_note_copy())
        {
            return;
        }
        let Some(drag) = self.drag.clone() else {
            return;
        };
        match drag {
            Drag::Playhead => {
                let x = event.position.x - self.timeline_origin().x;
                let tick = self.snap_unless_held(self.timeline.x_to_tick(x), event.modifiers);
                self.seek(tick);
            }
            Drag::RollPlayhead => {
                let x = event.position.x - self.roll_origin().x;
                let tick = self.snap_unless_held(self.roll_timeline.x_to_tick(x), event.modifiers);
                self.seek(tick);
            }
            Drag::AuditionHarmony => {
                let x = event.position.x - self.timeline_origin().x;
                self.audition_chord(self.timeline.x_to_tick(x).max_zero());
            }
            // The point has moved, so the drag has to follow it: the next pointer move would
            // otherwise look for it where it no longer is and move nothing at all.
            Drag::CurvePoint { clip, which, at } => {
                if let Some(landed) = self.drag_curve_point(clip, which, at, event)
                    && let Some(Drag::CurvePoint { at, .. }) = &mut self.drag
                {
                    *at = landed;
                }
            }
            Drag::HarmonyChord { at, grab_offset } => {
                let x = event.position.x - self.timeline_origin().x;
                let landed = self
                    .session
                    .snap_harmony(self.timeline.x_to_tick(x) - grab_offset);
                // The chord has moved, so the drag has to follow it: the next pointer move will
                // otherwise look for it where it no longer is and move nothing at all.
                if self.session.move_chord(at, landed)
                    && let Some(Drag::HarmonyChord { at, .. }) = &mut self.drag
                {
                    *at = landed;
                }
            }
            Drag::SectionLabel { at, grab_offset } => {
                let x = event.position.x - self.timeline_origin().x;
                let wanted = (self.timeline.x_to_tick(x) - grab_offset).max_zero();
                // `move_section` snaps to the bar itself; the drag has to follow the boundary
                // for the same reason the chord drag does.
                if self.session.move_section(at, wanted) {
                    let landed = self
                        .session
                        .project()
                        .sections
                        .change_at(wanted)
                        .unwrap_or(wanted);
                    if let Some(Drag::SectionLabel { at, .. }) = &mut self.drag {
                        *at = landed;
                    }
                }
            }
            Drag::LyricLine { at, grab_offset } => {
                let x = event.position.x - self.timeline_origin().x;
                let wanted = crate::ui::caption_ui::destination(
                    self.timeline.x_to_tick(x),
                    grab_offset,
                    |t| self.snap_unless_held(t, event.modifiers),
                );
                if wanted != at
                    && self.session.move_lyric_line(at, wanted)
                    && let Some(Drag::LyricLine { at, .. }) = &mut self.drag
                {
                    *at = wanted;
                }
            }
            Drag::Comment {
                host,
                id,
                grab_offset,
            } => self.drag_comment(host, id, grab_offset, event),
            Drag::PanelScroll {
                panel,
                start,
                start_offset,
            } => self.drag_scrollbar(panel, event.position, start, start_offset),
            Drag::LoopRegion { anchor } => {
                let x = event.position.x - self.timeline_origin().x;
                let tick = self
                    .snap_unless_held(self.timeline.x_to_tick(x), event.modifiers)
                    .max_zero();
                let (start, end) = if tick < anchor {
                    (tick, anchor)
                } else {
                    (anchor, tick)
                };
                self.session.set_loop_region(start, end);
            }
            Drag::ClipMove {
                clip,
                grab_offset,
                ref origins,
                ref origin_lanes,
                grab_track,
                pressed_at,
            } => {
                // A press that has not travelled is a selection, not a move. Without this a
                // one-pixel wobble snapped an off-grid clip onto the grid — undoable, but it
                // reads as the arrangement rearranging itself under the pointer.
                if let Some(from) = pressed_at {
                    if !past_drag_threshold(from, event.position) {
                        return;
                    }
                    if let Some(Drag::ClipMove { pressed_at, .. }) = &mut self.drag {
                        *pressed_at = None;
                    }
                }
                let origin = self.lanes_origin();
                let tick = self.timeline.x_to_tick(event.position.x - origin.x);
                let start = self
                    .snap_unless_held(tick - grab_offset, event.modifiers)
                    .max_zero();
                // The delta comes from the clip under the pointer, so that one lands exactly on
                // the grid and the rest keep their spacing relative to it.
                let anchor = origins
                    .iter()
                    .find(|(id, _)| *id == clip)
                    .map(|(_, from)| *from)
                    .unwrap_or(start);
                let _ = self.session.move_clips(origins, start - anchor);

                // The same idea vertically: the lane under the pointer decides how far the whole
                // selection shifts, so a pair of clips on adjacent tracks stays a pair.
                let lanes = origin_lanes.clone();
                if let Some((under, _)) = self.track_at_y(self.lane_y(event.position.y)) {
                    self.move_clips_by_lane(&lanes, grab_track, under);
                }
            }
            Drag::ClipResize { clip, edge } => {
                let x = event.position.x - self.lanes_origin().x;
                let tick = self.snap_unless_held(self.timeline.x_to_tick(x), event.modifiers);
                // Either edge rewrites the notes of a clip that has a recipe, and trimming the
                // front rebases the notes of one that has not — so the selected indices no longer
                // name the notes the user chose. Asked before the drag rather than after, since a
                // clip dragged down to nothing has nothing left to ask.
                let rewritten = self.project().midi_clip(clip).is_some_and(|(_, midi)| {
                    midi.is_generated() || edge == crate::app::ClipEdge::Start
                });
                let done = match edge {
                    crate::app::ClipEdge::End => self.session.resize_clip(clip, tick),
                    crate::app::ClipEdge::Start => self.session.trim_clip_start(clip, tick),
                };
                if done.is_ok() && rewritten {
                    self.forget_rewritten_notes(clip);
                }
            }
            Drag::ClipLoop { clip } => {
                let x = event.position.x - self.lanes_origin().x;
                let tick = self.snap_unless_held(self.timeline.x_to_tick(x), event.modifiers);
                // Measured from the clip's own start, which is what the field means. Nothing is
                // clamped here: dragged back inside the clip the session reads it as "no
                // repeats", which is how the gesture turns the loop off again.
                if let Some(start) = self.session.clip_start(clip) {
                    let _ = self.session.set_clip_loop(clip, tick - start);
                }
            }
            Drag::AutomationPoint { target, at } => {
                // The point has to be followed rather than remembered: it lands where the lane
                // put it, which is not always where it was asked to go — dropped onto another
                // point it absorbs that one, and the next move must look for it there.
                if let Some(landed) = self.drag_automation_point(target, at, event)
                    && let Some(Drag::AutomationPoint { at, .. }) = &mut self.drag
                {
                    *at = landed;
                }
            }
            // Nothing to do here: the reorder is driven by the row the pointer has entered,
            // which knows which slot it is without any of this file's arithmetic. The gesture
            // still needs the drag state, for the transaction around it and for the lifted look.
            Drag::EffectReorder { .. } => {}
            Drag::TrackReorder { track, pressed_at } => {
                // The same wobble guard the clips and the notes have: a click on a header to
                // select a track must not reorder the list because the hand moved a pixel.
                if let Some(from) = pressed_at {
                    if !past_drag_threshold(from, event.position) {
                        return;
                    }
                    if let Some(Drag::TrackReorder { pressed_at, .. }) = &mut self.drag {
                        *pressed_at = None;
                    }
                }
                let y = self.lane_y(event.position.y);
                if let Some(to) = crate::ui::automation::reorder_target(&self.lane_rows(), track, y)
                {
                    let _ = self.session.move_track(track, to);
                }
            }
            Drag::ClipFade {
                clip,
                edge,
                pressed_at,
            } => {
                if let Some(from) = pressed_at {
                    if !past_drag_threshold(from, event.position) {
                        return;
                    }
                    if let Some(Drag::ClipFade { pressed_at, .. }) = &mut self.drag {
                        *pressed_at = None;
                    }
                }
                // Unsnapped on purpose: a fade is shaped by ear against the waveform, and no
                // grid position has anything to do with where a breath ends.
                let x = event.position.x - self.lanes_origin().x;
                let tick = self.timeline.x_to_tick(x);
                self.drag_clip_fade(clip, edge, tick);
            }
            Drag::DrumPaint { .. } => {
                self.paint_drum_hits(event.position, event.modifiers);
            }
            Drag::DrumLaneReorder { track, lane } => {
                self.reorder_drum_lane_at(track, lane, event.position.y - self.roll_origin().y);
            }
            Drag::NoteMove {
                clip,
                grabbed,
                origin_tick,
                origin_pitch,
                ref origins,
                pressed_at,
                ..
            }
            | Drag::NoteCopy {
                clip,
                grabbed,
                origin_tick,
                origin_pitch,
                ref origins,
                pressed_at,
                ..
            } => {
                // The same wobble guard the clips have. Rows are floor-binned, so a click
                // drifting one pixel across a row boundary transposed the whole selection —
                // and auditioned the wrong pitch — before the hand had decided anything.
                if let Some(from) = pressed_at {
                    if !past_drag_threshold(from, event.position) {
                        return;
                    }
                    if let Some(Drag::NoteMove { pressed_at, .. }) = &mut self.drag {
                        *pressed_at = None;
                    }
                }
                let origin = self.roll_origin();
                let tick = self.roll_timeline.x_to_tick(event.position.x - origin.x);
                let pitch = self.pitch.y_to_pitch(event.position.y - origin.y);
                let Some(clip_start) = self.session.midi_clip(clip).map(|c| c.start) else {
                    return;
                };
                let travel = tick - clip_start - origin_tick;
                let Some((_, start, _)) = origins.iter().find(|(index, _, _)| *index == grabbed)
                else {
                    return;
                };
                // A vertical drag must not quantize an off-grid phrase because the pointer wobbled.
                let travel = if f32::from(self.roll_timeline.duration_to_width(travel)).abs()
                    < f32::from(crate::gestures::DRAG_THRESHOLD)
                {
                    Ticks::ZERO
                } else {
                    travel
                };
                let song_start = clip_start + *start;
                let delta_ticks = self
                    .note_snap(song_start + travel, event.modifiers, false)
                    .delta(song_start, travel);
                // The kit moves through the same snap as the piano roll; only the vertical axis
                // differs, counting the kit's rows rather than semitones.
                if self.editing_a_drum_clip() {
                    self.drag_drum_notes(
                        clip,
                        origin_pitch,
                        origins,
                        delta_ticks,
                        event.position.y - origin.y,
                    );
                    cx.notify();
                    return;
                }
                let delta_pitch = pitch as i32 - origin_pitch as i32;
                let _ = self
                    .session
                    .move_notes(clip, origins, delta_ticks, delta_pitch);
                self.audition_moved_notes(clip, origins);
            }
            Drag::PhonemeDuration {
                clip,
                index,
                phoneme,
                from_seconds,
                end_seconds,
            } => {
                // Unsnapped, like a fade: a syllable's cut is placed by ear, and the grid
                // knows nothing about consonants. The pointer names where the boundary
                // should fall; the pin is that minus where the phoneme begins.
                let x = event.position.x - self.roll_origin().x;
                let at = self
                    .project()
                    .tempo_map
                    .ticks_to_seconds(self.roll_timeline.x_to_tick(x))
                    .0;
                let widest =
                    auris_session::Session::phoneme_duration_limit(end_seconds - from_seconds);
                let seconds = (at - from_seconds).clamp(auris_session::MIN_PHONEME_SECONDS, widest);
                let _ = self
                    .session
                    .set_phoneme_duration(clip, index, phoneme, Some(seconds));
            }
            Drag::GlissandoPoint { clip, id, index } => {
                self.drag_glissando_point(clip, id, index, event);
            }
            Drag::Ornament {
                clip,
                index,
                handle,
            } => {
                // Unsnapped like the phoneme cut, and unclamped on purpose: the pointer names
                // a span and a depth, and the session's own clamps are the range. Horizontal
                // is seconds along the timeline; vertical is semitones off the note's centre
                // row, measured downward because two of the three gestures dip.
                let origin = self.roll_origin();
                let Some(clip_start) = self.session.midi_clip(clip).map(|c| c.start) else {
                    return;
                };
                let Some(note) = self
                    .project()
                    .midi_clip(clip)
                    .and_then(|(_, target)| target.notes.get(index).cloned())
                else {
                    return;
                };
                let tick = self.roll_timeline.x_to_tick(event.position.x - origin.x);
                let pitch = self.pitch.top_pitch as f32 + 0.5
                    - f32::from(event.position.y - origin.y) / self.pitch.row_height;
                let _ = super::roll_singing::shape_ornament(
                    &mut self.session,
                    clip,
                    index,
                    &note,
                    clip_start,
                    handle,
                    tick,
                    pitch,
                );
            }
            Drag::NoteVelocity {
                clip,
                start_y,
                ref origins,
                grabbed,
            } => {
                // No origin to measure against and no snapping to do, so the roll's own y is not
                // wanted here: the drag is a distance from where the button went down.
                self.drag_velocity(
                    clip,
                    start_y,
                    origins,
                    grabbed,
                    event.position.y,
                    event.modifiers,
                );
            }
            Drag::NoteResize {
                clip,
                index,
                ref origins,
                origin_tick,
                drawing,
                pressed_at,
            } => {
                // A click wobble must preserve both existing ends and inherited durations.
                if let Some(from) = pressed_at {
                    if !past_drag_threshold(from, event.position) {
                        return;
                    }
                    if let Some(Drag::NoteResize { pressed_at, .. }) = &mut self.drag {
                        *pressed_at = None;
                    }
                }
                let origin = self.roll_origin();
                let tick = self.roll_timeline.x_to_tick(event.position.x - origin.x);
                let Some(clip_start) = self.session.midi_clip(clip).map(|clip| clip.start) else {
                    return;
                };
                let Some((_, note_start, original_length)) =
                    origins.iter().find(|(i, _, _)| *i == index)
                else {
                    return;
                };
                let original_end = *note_start + *original_length;
                let travel = tick - clip_start - origin_tick;
                let target = if drawing {
                    tick
                } else {
                    clip_start + original_end + travel
                };
                let mut snap = self.note_snap(target, event.modifiers, drawing);
                if !self.settings.snap_note_lengths {
                    snap.grid = Ticks(1);
                }
                let end = if drawing {
                    snap.position(target) - clip_start
                } else {
                    original_end + snap.delta(clip_start + original_end, travel)
                }
                .max(*note_start + Ticks(1));
                let length = end - *note_start;
                let delta = length - *original_length;
                let ends: Vec<_> = origins
                    .iter()
                    .map(|(index, start, original)| {
                        let align = event.modifiers.shift && !event.modifiers.control;
                        let end = if align && event.modifiers.alt {
                            *start + length
                        } else if align {
                            end
                        } else {
                            *start + (*original + delta).max(Ticks(1))
                        };
                        (*index, end)
                    })
                    .collect();
                let _ = self.session.resize_notes(clip, &ends);
            }
            // The knob follows the pointer itself and reports through `turn_knob`.
            Drag::Knob { .. } => {}
            Drag::Param {
                target,
                start_value,
                start_x,
                fine,
            } => {
                // Pressing or releasing Shift moves the anchor to where the pointer is now,
                // rather than rescaling the travel so far. Rescaling would snap the value back
                // to a fifth of where the hand had already taken it, which is a jump in the one
                // gesture whose whole purpose is not to jump.
                if event.modifiers.shift != fine {
                    self.reanchor_param_drag(target, event.position.x, event.modifiers.shift);
                    return;
                }
                let delta = crate::ui::widgets::fine_scaled(
                    f32::from(event.position.x - start_x),
                    event.modifiers,
                );
                self.drag_param(target, start_value, delta);
            }
            Drag::EnvelopeHandle {
                subject, handle, ..
            } => self.drag_envelope_handle(subject, handle, event.position),
            Drag::EqNode { subject, band, .. } => self.drag_eq_node(subject, band, event.position),
            // Atelier's plot follows its own drag and reports it to `synth_edit`.
            Drag::SynthPlot { .. } => {}
            Drag::PartDial {
                clip,
                dial,
                start_fraction,
                start_x,
            } => {
                let delta = f32::from(event.position.x - start_x);
                self.drag_dial(clip, dial, start_fraction, delta);
            }
            Drag::PartPad { clip, bounds } => {
                self.drag_part_pad(clip, bounds, event.position);
            }
            Drag::DrumVoiceDial {
                clip,
                voice,
                dial,
                start_fraction,
                start_x,
            } => {
                self.drag_drum_voice_dial(
                    clip,
                    &voice,
                    dial,
                    start_fraction,
                    f32::from(event.position.x - start_x),
                );
            }
            Drag::PerformDial {
                clip,
                dial,
                start_fraction,
                start_x,
            } => {
                let delta = f32::from(event.position.x - start_x);
                self.drag_perform_dial(clip, dial, start_fraction, delta);
            }
            Drag::PerformanceReorder { .. } => {}
            Drag::PerformanceParam {
                clip,
                slot,
                param,
                start_value,
                start_x,
                fine,
            } => {
                if event.modifiers.shift != fine {
                    self.reanchor_performance_param_drag(
                        clip,
                        slot,
                        param,
                        event.position.x,
                        event.modifiers.shift,
                    );
                    return;
                }
                let delta = crate::ui::widgets::fine_scaled(
                    f32::from(event.position.x - start_x),
                    event.modifiers,
                );
                self.drag_performance_param(clip, slot, param, start_value, delta);
            }
            Drag::LayerDial {
                track,
                dial,
                start_fraction,
                start_x,
            } => {
                let delta = f32::from(event.position.x - start_x);
                self.drag_layer_dial(track, dial, start_fraction, delta);
            }
            Drag::TimeZoom {
                surface,
                start_fraction,
                start_x,
            } => {
                // A full sweep of the slider is a full sweep of the range, so the drag is
                // measured against the width the widget was drawn at.
                let travel = f32::from(crate::ui::widgets::ZOOM_SLIDER_WIDTH).max(1.0);
                let delta = f32::from(event.position.x - start_x) / travel;
                self.time_view_mut(surface)
                    .set_zoom_fraction(start_fraction + delta);
            }
            Drag::TrackGridZoom {
                start_fraction,
                start_x,
            } => {
                let travel = f32::from(crate::ui::widgets::ZOOM_SLIDER_WIDTH).max(1.0);
                let delta = f32::from(event.position.x - start_x) / travel;
                self.track_grid.set_zoom_fraction(start_fraction + delta);
            }
            Drag::Tempo {
                at,
                start_bpm,
                start_x,
            } => {
                // Half a beat per pixel would be unusable; 0.25 BPM/px lets a short drag cover
                // the musically interesting range while still landing on exact values.
                let delta = f64::from(f32::from(event.position.x - start_x)) * 0.25;
                self.session.set_tempo_at(at, start_bpm + delta);
            }
            Drag::ResizeDock {
                dock,
                start,
                start_size,
            } => {
                let now = match dock.is_side() {
                    true => event.position.x,
                    false => event.position.y,
                };
                self.resize_dock(dock, start_size, now - start);
            }
            Drag::ResizeHeaders {
                start_x,
                start_width,
            } => self.resize_headers(start_width, event.position.x - start_x),
            Drag::ResizeTrack {
                track,
                start_y,
                start_height,
            } => self.resize_track(track, start_height, event.position.y - start_y),
            Drag::RubberBand { .. } => {
                // The band's far corner follows the pointer, and the selection is recomputed
                // from scratch each move — sweeping back over something has to unselect it.
                if let Some(Drag::RubberBand { current, .. }) = &mut self.drag {
                    *current = event.position;
                }
                self.apply_rubber_band();
            }
        }
        cx.notify();
    }

    /// Ends the gesture in progress. Re-registered by an occluding overlay for the reason
    /// [`Self::on_mouse_move`] is, so that a drag begun in one finishes where it was let go
    /// rather than through the root's out-of-bounds path.
    pub(crate) fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reordered = match &self.drag {
            Some(Drag::DrumLaneReorder { track, .. }) => Some(*track),
            _ => None,
        };
        self.stop_audition();
        // A key of the drawn keyboard pressed with the pointer is let go of here rather than on
        // the key itself, because the pointer may well have left it — or the panel — by now.
        self.release_typed_key();
        self.end_drag(window, cx);
        if let Some(track) = reordered {
            self.remember_drum_map(track);
        }
        cx.notify();
    }

    /// Routes keys through the controls in front-to-back order.
    ///
    /// Only the ones the platform does not deliver as text: characters reach the field through
    /// the input handler instead, which is what lets an IME compose into it.
    ///
    /// The typing keyboard is asked first, and answers for nothing at all unless it is switched
    /// on and nothing is claiming the keyboard above it. Menus then take every key while open;
    /// fields underneath resume editing only after the menu closes.
    fn on_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Choose one owner before handling the key. An editor must leave character keys to
        // platform text input, without offering those unhandled keys to a covered control.
        let handled = if self.export_dialog.is_some() {
            self.export_dialog_key(event, window, cx)
        } else if self.export.is_some() {
            match event.keystroke.key.as_str() {
                "escape"
                    if self
                        .export
                        .as_ref()
                        .is_some_and(|export| export.result.is_some()) =>
                {
                    self.export = None;
                }
                "tab" => window.focus(self.modal_focus.export_cancel()),
                "enter" | "space" | " " => {
                    if self
                        .export
                        .as_ref()
                        .is_some_and(|export| export.result.is_some())
                    {
                        self.export = None;
                    } else if let Some(export) = self.export.as_ref() {
                        export.cancel();
                    }
                }
                _ => {}
            }
            true
        } else if self.typing_key(event, cx) {
            true
        } else if self.menu.is_some() {
            self.menu_key(event, window, cx)
        } else if self.menu_bar.is_some() {
            self.menu_bar_key(event, window, cx)
        } else if self.palette.is_some() {
            self.palette_key(event, window, cx)
        } else if self.prompt.is_some() {
            self.prompt_key(event, window, cx)
        } else if self.timbre_map.open && self.timbre_map.search_focused {
            self.timbre_search_key(event, cx)
        } else if self.library_search_focused || self.agent_terminal.focused {
            // Atelier's search input and the embedded CLI terminal handle their own keys/IME.
            false
        } else {
            self.agent_key(event, window, cx)
        };
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Owns the keyboard while the audio-export form is open.
    fn export_dialog_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.export_dialog else {
            return false;
        };
        let controls = export_dialog_controls(dialog, self.project().sample_rate);
        match event.keystroke.key.as_str() {
            "escape" => self.export_dialog = None,
            "tab" => {
                let mut handles = controls
                    .iter()
                    .enumerate()
                    .map(|(index, _)| self.modal_focus.export_option(index))
                    .collect::<Vec<_>>();
                handles.push(self.modal_focus.export_cancel());
                handles.push(self.modal_focus.export_confirm());
                let current = handles
                    .iter()
                    .position(|focus| focus.is_focused(window))
                    .unwrap_or(handles.len() - 1);
                let next = if event.keystroke.modifiers.shift {
                    (current + handles.len() - 1) % handles.len()
                } else {
                    (current + 1) % handles.len()
                };
                window.focus(handles[next]);
                if let Some(control) = controls.get(next) {
                    // Each scroll child is a labelled group, including the disabled dither
                    // group for floating-point WAV. Lossy formats omit depth and dither.
                    let format = dialog.settings.format;
                    let rate = 1 + usize::from(!format.is_lossy());
                    let shaping = rate + 2;
                    let group = match control {
                        ExportDialogControl::Format(_) => 0,
                        ExportDialogControl::Depth(_) => 1,
                        ExportDialogControl::Rate(_) => rate,
                        ExportDialogControl::Bitrate(_)
                        | ExportDialogControl::VorbisQuality(_)
                        | ExportDialogControl::Dither => rate + 1,
                        ExportDialogControl::IntroLoop
                        | ExportDialogControl::TrimSilence
                        | ExportDialogControl::Mono => shaping,
                        ExportDialogControl::Normalize(_) => shaping + 1,
                    };
                    self.export_scroll.scroll_to_item(group);
                }
            }
            "enter" | "space" | " " => self.activate_focused_export_dialog_control(window, cx),
            _ => {}
        }
        true
    }

    fn activate_focused_export_dialog_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.export_dialog else {
            return;
        };
        let controls = export_dialog_controls(dialog, self.project().sample_rate);
        let selected = controls.iter().enumerate().find_map(|(index, control)| {
            self.modal_focus
                .export_option(index)
                .is_focused(window)
                .then_some(*control)
        });
        if let Some(control) = selected {
            self.apply_export_dialog_control(control, cx);
        } else if self.modal_focus.export_cancel().is_focused(window) {
            self.export_dialog = None;
        } else {
            self.confirm_export_dialog(cx);
        }
    }

    fn apply_export_dialog_control(
        &mut self,
        control: ExportDialogControl,
        cx: &mut Context<Self>,
    ) {
        let project_rate = self.project().sample_rate;
        let Some(dialog) = self.export_dialog.as_mut() else {
            return;
        };
        match control {
            ExportDialogControl::Format(format) => {
                dialog.settings.format = format;
                dialog.settings.normalize_for_project_rate(project_rate);
            }
            ExportDialogControl::Depth(depth) => dialog.settings.bit_depth = depth,
            ExportDialogControl::Rate(rate) => dialog.settings.sample_rate = rate,
            ExportDialogControl::Bitrate(bitrate) => dialog.settings.mp3_bitrate = bitrate,
            ExportDialogControl::VorbisQuality(quality) => dialog.settings.vorbis_quality = quality,
            ExportDialogControl::Dither if dialog.settings.dither_applies() => {
                dialog.settings.dither = !dialog.settings.dither;
            }
            ExportDialogControl::Dither => {}
            ExportDialogControl::IntroLoop => {
                if let Some(on) = dialog.intro_loop.as_mut() {
                    *on = !*on;
                }
            }
            ExportDialogControl::TrimSilence => {
                dialog.settings.trim_silence = !dialog.settings.trim_silence;
            }
            ExportDialogControl::Mono => dialog.settings.mono = !dialog.settings.mono,
            ExportDialogControl::Normalize(normalize) => dialog.settings.normalize = normalize,
        }
        cx.notify();
    }

    /// Plays `event` on the typing keyboard, and says whether it was one of its keys.
    ///
    /// This runs at all only because the bindings on these letters were put out of reach while
    /// the mode is on — see [`crate::actions::reachable_from`]. A bound key never reaches a key
    /// listener in gpui, so there is nothing here that could have taken `k` back off the
    /// metronome by itself.
    fn typing_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if event.keystroke.key == "escape" && self.cancel_drum_learn() {
            return true;
        }
        // The same question the window's key context asked, so the letters are claimed here
        // exactly when their bindings were put out of reach — a keyboard that answered for a key
        // its context had left bound, or left one dead that nothing else would answer for, would
        // be wrong in one of the two ways there are to be wrong about this.
        if !self.playing_the_keyboard() || self.keys_are_claimed() {
            return false;
        }
        // A modified keystroke is not somebody playing. It also never gets here — ⌘S still
        // matches its binding, because only bare keys were taken away — but a chord that somehow
        // arrived should be let past rather than swallowed as a note.
        if event.keystroke.modifiers.modified() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        // Auto-repeat: one finger, reported over and over. The keyboard would ignore the repeats
        // anyway; not offering them saves a redraw per repeat while a note is held.
        if event.is_held {
            return MusicalTyping::role(key).is_some();
        }
        let Some(track) = self.session.audition_track(self.selected_track) else {
            return false;
        };
        let before: std::collections::BTreeSet<_> =
            self.session.typing_keyboard().sounding().collect();
        if MusicalTyping::role(key).is_some() && !self.acquire_audio(cx) {
            return true;
        }
        let claimed = self.session.typing_press(track, key);
        let learned = claimed.then(|| {
            self.session
                .typing_keyboard()
                .sounding()
                .find(|pitch| !before.contains(pitch))
        });
        if let Some(Some(pitch)) = learned {
            self.accept_drum_learn(pitch);
        }
        claimed
    }

    /// Lets go of a key the typing keyboard was holding.
    ///
    /// Offered whatever the mode is doing, because the mode can be switched off — or a sheet
    /// opened over it — with a finger still down, and this release is the last chance the note
    /// it is holding has to stop.
    fn on_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let claimed = self.session.typing_release(key);
        if MusicalTyping::role(key).is_some() {
            cx.notify();
        }
        if claimed {
            cx.stop_propagation();
        }
    }

    /// Arrow keys, Return and Escape, aimed at the menu bar this window draws for itself.
    ///
    /// The bar could be opened with a key and then only answered with the pointer, which is the
    /// half of a keyboard path that is worse than none: the hand leaves the keyboard anyway, and
    /// it has to find a menu that has already dropped open under the cursor.
    ///
    /// Left and right walk the titles, which is what a menu bar does that a lone menu does not —
    /// the bar is one row of menus, and stepping off the end of File onto Edit is how anyone who
    /// has used one expects to get there.
    fn menu_bar_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.menu_bar else {
            return false;
        };
        let sections = self.menu_model();
        let Some(section) = sections.get(open.index) else {
            // The menus are rebuilt from the language on every frame; an index left over from a
            // shorter set is not a state to try to recover, only one to stop being in.
            self.close_menu_bar();
            return true;
        };

        match event.keystroke.key.as_str() {
            "escape" => {
                self.close_menu_bar();
            }
            "left" | "right" => {
                let delta = if event.keystroke.key == "left" { -1 } else { 1 };
                let pinned = self.titlebar_menu_layout(window);
                let index = if open.from_titlebar && !pinned.is_empty() {
                    let position = pinned
                        .iter()
                        .position(|(index, _, _)| *index == open.index)
                        .unwrap_or(0);
                    pinned[menu_bar::stepped_section(pinned.len(), position, delta)].0
                } else {
                    menu_bar::stepped_section(sections.len(), open.index, delta)
                };
                self.set_menu_bar(Some(menu_bar::OpenMenu {
                    from_titlebar: open.from_titlebar,
                    ..menu_bar::OpenMenu::at(index)
                }));
            }
            "down" | "up" | "home" | "end" => {
                let key = event.keystroke.key.as_str();
                let delta = if matches!(key, "down" | "home") {
                    1
                } else {
                    -1
                };
                // Home and End are the same step taken from nothing, which is where a step lands
                // on whichever end the direction implies.
                let from = matches!(key, "down" | "up")
                    .then_some(open.highlighted)
                    .flatten();
                let highlighted = menu_bar::stepped(&section.rows, from, delta);
                if let Some(index) = highlighted {
                    self.menu_bar_scroll.scroll_to_item(index);
                }
                self.menu_bar = Some(menu_bar::OpenMenu {
                    highlighted,
                    ..open
                });
            }
            "enter" => {
                let action = open
                    .highlighted
                    .and_then(|index| section.rows.get(index))
                    .and_then(|row| match row {
                        // Checked here as well as in `stepped`, which never lands on a disabled
                        // row: the highlight is carried across frames and a row can go dead
                        // under it — undo runs out while the menu is open, say, because the
                        // keystroke ran the last step.
                        MenuRow::Command {
                            action,
                            enabled: true,
                            ..
                        } => Some(action.boxed_clone()),
                        MenuRow::Command { .. } | MenuRow::Separator | MenuRow::System { .. } => {
                            None
                        }
                    });
                // Closed either way. Return on a menu nobody has walked through means "I am done
                // here", not "wait for an answer nobody is going to give".
                self.close_menu_bar();
                if let Some(action) = action {
                    // Dispatched rather than called, the same as a click on the row: the root
                    // view already handles every one of these for the keymap and the system menu
                    // bar, and routing through it keeps the three in step.
                    window.dispatch_action(action, cx);
                }
            }
            // A menu owns the keyboard even for keys it does not use. Editing keys must not
            // reach a field underneath it.
            _ => {}
        }
        true
    }

    fn on_open_menu_bar(
        &mut self,
        _: &actions::OpenMenuBar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Nothing to open where the system owns the bar; macOS has its own way in to that.
        if !Self::wants_menu_bar() {
            return;
        }
        self.menu = None;
        let next = match self.menu_bar {
            Some(open) if open.from_titlebar => Some(menu_bar::OpenMenu::at(open.index)),
            Some(_) => None,
            None => Some(menu_bar::OpenMenu::at(0)),
        };
        self.set_menu_bar(next);
        cx.notify();
    }

    /// Arrow keys and Return, aimed at the open context menu.
    ///
    /// The menus had no keyboard path at all: a right-click opened one and only the pointer
    /// could answer it. Escape already closes it, through the same handler that means "never
    /// mind" everywhere else.
    pub(crate) fn menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.menu.as_mut() else {
            return false;
        };
        if !event.keystroke.modifiers.modified()
            && matches!(event.keystroke.key.as_str(), "enter" | "space")
        {
            self.menu_activation = Some((
                window.window_handle().window_id(),
                event.keystroke.key.clone(),
            ));
        }
        match event.keystroke.key.as_str() {
            // Handled here rather than left to the Escape *binding*, which no longer fires: an
            // open menu takes every binding out of reach so that walking it with the arrow keys
            // cannot also have a letter run a command underneath it.
            "escape" => {
                self.close_menu();
                return true;
            }
            "down" => menu.step(1),
            "up" => menu.step(-1),
            "home" => {
                menu.highlighted = None;
                menu.step(1);
            }
            "end" => {
                menu.highlighted = None;
                menu.step(-1);
            }
            "enter" => {
                let Some(command) = menu.highlighted_command() else {
                    // Return on a menu nobody has moved through closes it, rather than being
                    // swallowed by an overlay that looks like it is waiting for an answer.
                    self.close_menu();
                    return true;
                };
                self.close_menu();
                self.run_menu_command(command, cx);
            }
            // Unknown keys still belong to the menu, never to a covered editor.
            _ => {}
        }
        true
    }

    fn on_toggle_play(
        &mut self,
        _: &actions::TogglePlay,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_play(cx);
        cx.notify();
    }

    fn on_return_to_zero(
        &mut self,
        _: &actions::ReturnToZero,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.seek(Ticks::ZERO);
        cx.notify();
    }

    fn on_toggle_loop(
        &mut self,
        _: &actions::ToggleLoop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_loop();
        cx.notify();
    }

    /// Writes a band behind the selected clip's melody.
    ///
    /// The selected clip, because that is the one the editors are pointed at — this is aimed at
    /// something a person is looking at rather than at the song as a whole, which is the whole
    /// difference between it and the two commands above it in the menu.
    fn on_accompany_melody(
        &mut self,
        _: &actions::AccompanyMelody,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.selected_clip {
            Some(clip) => self.run_menu_command(MenuCommand::AccompanyClip(clip), cx),
            None => self.set_status(self.t(Key::NoClipToAccompany)),
        }
        cx.notify();
    }

    /// Sets every fader from a measurement of what the piece actually sounds like.
    fn on_balance_levels(
        &mut self,
        _: &actions::BalanceLevels,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.balance_levels(cx);
        cx.notify();
    }

    fn on_toggle_metronome(
        &mut self,
        _: &actions::ToggleMetronome,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_metronome();
        cx.notify();
    }

    fn on_toggle_recording(
        &mut self,
        _: &actions::ToggleRecording,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_recording(window, cx);
        cx.notify();
    }

    fn on_toggle_monitoring(
        &mut self,
        _: &actions::ToggleMonitoring,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Onto whatever a take would land on, which is where somebody wants to hear themselves.
        // The per-track button is for monitoring one track while looking at another.
        match self
            .session
            .monitored_tracks()
            .first()
            .copied()
            .or_else(|| self.record_target())
        {
            Some(track) => self.toggle_monitoring(track, cx),
            None => {
                let line =
                    self.failure(Key::CmdToggleMonitoring, &SessionError::NothingToRecordOnto);
                self.set_failed_status(line);
            }
        }
        cx.notify();
    }

    fn on_midi_octave_down(
        &mut self,
        _: &actions::MidiOctaveDown,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shift_midi_octave(-1);
        cx.notify();
    }

    fn on_midi_octave_up(
        &mut self,
        _: &actions::MidiOctaveUp,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shift_midi_octave(1);
        cx.notify();
    }

    /// Moves the MIDI keyboard by `by` octaves, remembers it, and says where it now is.
    fn shift_midi_octave(&mut self, by: i8) {
        let mut midi = self.settings.midi.clone();
        midi.octave = shifted_octave(midi.octave, by);
        let octave = midi.octave;
        self.apply_midi_preferences(midi);
        self.set_status(
            self.t(Key::MidiOctaveNow)
                .replace("{octave}", &octave_label(octave)),
        );
    }

    fn on_toggle_step_input(
        &mut self,
        _: &actions::ToggleStepInput,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.step_input().is_some() {
            self.session.stop_step_input();
            self.set_status(self.t(Key::StepInputOff));
            cx.notify();
            return;
        }
        let (track, clip) = step_input_target(
            self.selected_clip.and_then(|clip| {
                self.session
                    .project()
                    .midi_clip(clip)
                    .map(|(owner, _)| (clip, owner))
            }),
            self.session.audition_track(self.selected_track),
        );
        let Some(track) = track else {
            let line = self.t(Key::MusicalTypingNeedsInstrument).to_string();
            self.set_failed_status(line);
            cx.notify();
            return;
        };
        match self.session.start_step_input(track, clip) {
            Ok(()) => self.set_status(self.t(Key::StepInputOn)),
            Err(error) => self.report_session_error(&error),
        }
        cx.notify();
    }

    fn on_toggle_musical_typing(
        &mut self,
        _: &actions::ToggleMusicalTyping,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = !self.session.musical_typing();
        // Refused rather than switched on into silence: every key would answer with nothing, and
        // a mode that has quietly taken the alphabet away while doing so is worse than no mode.
        if on && self.session.audition_track(self.selected_track).is_none() {
            let line = self.t(Key::MusicalTypingNeedsInstrument).to_string();
            self.set_failed_status(line);
            cx.notify();
            return;
        }
        // The drawn keyboard follows the mode without being asked to: it is rendered for as long
        // as the mode is on, so there is no second thing here that could get out of step with it.
        match on {
            true => {
                self.session.set_musical_typing(true);
                self.set_status(self.t(Key::MusicalTypingOn));
            }
            false => self.stop_musical_typing(),
        }
        cx.notify();
    }

    fn on_toggle_punch(
        &mut self,
        _: &actions::TogglePunch,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_punch();
        cx.notify();
    }

    fn on_new_project(
        &mut self,
        _: &actions::NewProject,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::project_windows::installed(cx) {
            crate::project_windows::open_in(None, self.project_window, cx);
        } else {
            self.new_project_asking();
        }
        cx.notify();
    }

    fn on_quit(&mut self, _: &actions::Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.quit_asking(window, cx);
    }

    /// Apply the same save guard to keyboard, menu and native macOS termination requests.
    pub(crate) fn quit_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::project_windows::installed(cx) {
            crate::project_windows::request_quit(cx);
            return;
        }
        crate::termination::activate(window, cx);

        // Handled here rather than on the application, because `App::quit` does not run the
        // window's close guard and a document with unsaved changes has to get its say.
        if self.confirm_discard(crate::ui::prompt::PendingAction::Quit) {
            self.save_window_placement();
            crate::termination::quit(cx);
        }
        cx.notify();
    }

    fn on_open_project(
        &mut self,
        _: &actions::OpenProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project(window, cx);
    }

    fn on_save_project(
        &mut self,
        _: &actions::SaveProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save(window, cx);
        cx.notify();
    }

    fn on_save_project_as(
        &mut self,
        _: &actions::SaveProjectAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_as(window, cx);
    }

    fn on_name_version(
        &mut self,
        _: &actions::NameVersion,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_to_name_version();
        cx.notify();
    }

    fn on_import_audio(
        &mut self,
        _: &actions::ImportAudio,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.import_audio(window, cx);
    }

    fn on_import_soundfont(
        &mut self,
        _: &actions::ImportSoundFont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.import_soundfont(window, cx);
    }

    fn on_import_midi(
        &mut self,
        _: &actions::ImportMidi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.import_midi(window, cx);
    }

    fn on_export_midi(
        &mut self,
        _: &actions::ExportMidi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_midi(window, cx);
    }

    fn on_export_singer_frames(
        &mut self,
        _: &actions::ExportSingerFrames,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_singer_frames(window, cx);
    }

    fn on_export_video(
        &mut self,
        _: &actions::ExportVideo,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_video_export(cx);
    }

    fn on_choose_singer_voice(
        &mut self,
        _: &actions::ChooseSingerVoice,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_singer_voice(cx);
    }

    fn on_next_singer_speaker(
        &mut self,
        _: &actions::NextSingerSpeaker,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.next_singer_speaker();
        cx.notify();
    }

    fn on_sing(&mut self, _: &actions::Sing, _window: &mut Window, cx: &mut Context<Self>) {
        self.sing_track(cx);
    }

    fn on_collect_assets(
        &mut self,
        _: &actions::CollectAssets,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collect_assets(cx);
        cx.notify();
    }

    fn on_export_audio(
        &mut self,
        _: &actions::ExportAudio,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_export(window, cx);
    }

    fn on_export_cycle(
        &mut self,
        _: &actions::ExportCycle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_export_cycle(window, cx);
    }

    fn on_export_stems(
        &mut self,
        _: &actions::ExportStems,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_export_stems(window, cx);
    }

    fn on_export_sections(
        &mut self,
        _: &actions::ExportSections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_export_sections(window, cx);
    }

    fn on_open_recent(
        &mut self,
        _: &actions::OpenRecent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Under the File menu, which is where the row that opened it is. A command run from the
        // palette or a keystroke has no pointer to anchor to, and a list that appeared under the
        // hand would appear somewhere different every time.
        self.open_menu(self.recent_menu(gpui::point(px(8.0), px(30.0))));
        cx.notify();
    }

    fn on_show_about(
        &mut self,
        _: &actions::ShowAbout,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_about();
        cx.notify();
    }

    fn on_check_for_updates(
        &mut self,
        _: &actions::CheckForUpdates,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_for_updates(cx);
    }

    fn on_add_instrument_track(
        &mut self,
        _: &actions::AddInstrumentTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_instrument_track();
        cx.notify();
    }

    fn on_add_drum_track(
        &mut self,
        _: &actions::AddDrumTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_drum_track();
        cx.notify();
    }

    fn on_add_singer_track(
        &mut self,
        _: &actions::AddSingerTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_singer_track();
        cx.notify();
    }

    fn on_add_audio_track(
        &mut self,
        _: &actions::AddAudioTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_audio_track();
        cx.notify();
    }

    fn on_delete_track(
        &mut self,
        _: &actions::DeleteTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_selected_track();
        cx.notify();
    }

    fn on_delete_selection(
        &mut self,
        _: &actions::DeleteSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.delete_focused_mixer_connections(window, cx) {
            self.delete_selection();
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- from the context menus
    //
    // Each of these ran the same [`MenuCommand`] a right-click already ran, and did so by calling
    // `run_menu_command` rather than by reimplementing it: a keystroke and a menu row that mean
    // the same thing must *be* the same thing, or the pair drift and one of them starts leaving
    // the selection somewhere the other does not.
    //
    // What they act on is the selection, because a keystroke has no pointer to be under. The
    // clip commands take `selected_clip`, which is what the arrangement's own menu passes when it
    // is opened over a clip that is already selected.

    fn on_add_bus_track(
        &mut self,
        _: &actions::AddBusTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_bus_track();
        cx.notify();
    }

    fn on_duplicate_track(
        &mut self,
        _: &actions::DuplicateTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.selected_track {
            self.run_menu_command(MenuCommand::DuplicateTrack(track), cx);
        }
        cx.notify();
    }

    fn on_toggle_track_mute(
        &mut self,
        _: &actions::ToggleTrackMute,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.selected_track {
            self.toggle_mute(track);
        }
        cx.notify();
    }

    fn on_toggle_track_solo(
        &mut self,
        _: &actions::ToggleTrackSolo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(track) = self.selected_track {
            self.toggle_solo(track);
        }
        cx.notify();
    }

    fn on_select_all_notes(
        &mut self,
        _: &actions::SelectAllNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::SelectAllNotes, cx);
        cx.notify();
    }

    fn on_duplicate_notes(
        &mut self,
        _: &actions::DuplicateNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::DuplicateNotes, cx);
        cx.notify();
    }

    fn on_cut_notes(
        &mut self,
        _: &actions::CutNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::CutNotes, cx);
        cx.notify();
    }

    fn on_copy_notes(
        &mut self,
        _: &actions::CopyNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::CopyNotes, cx);
        cx.notify();
    }

    fn on_paste_notes(
        &mut self,
        _: &actions::PasteNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::PasteNotes, cx);
        cx.notify();
    }

    fn on_cut_clips(
        &mut self,
        _: &actions::CutClips,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::CutClips(clip), cx);
        }
        cx.notify();
    }

    fn on_copy_clips(
        &mut self,
        _: &actions::CopyClips,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::CopyClips(clip), cx);
        }
        cx.notify();
    }

    /// Lays the clipboard's clips onto the selected track, at the playhead.
    ///
    /// The playhead rather than where the clips came from, which is the one position a paste with
    /// no pointer behind it can mean — and the selected track rather than the one the material was
    /// copied off, so a block can be moved to another part of the arrangement in two keystrokes.
    fn on_paste_clips(
        &mut self,
        _: &actions::PasteClips,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self.paste_target_track() else {
            self.set_status(self.t(Key::NoTrackToPasteOnto));
            cx.notify();
            return;
        };
        let at = self.playhead_ticks();
        self.run_menu_command(MenuCommand::PasteClips { track, at }, cx);
        cx.notify();
    }

    /// Which track a keyboard paste lands on: the selected one, or the first that could hold it.
    ///
    /// The fallback is what makes ⌘V work on a project nobody has clicked in yet. It is the first
    /// track rather than none at all because a paste that silently does nothing looks like a
    /// broken keystroke, and the status line cannot say "nowhere" any more usefully than the
    /// arrangement can show the material landing on row one.
    fn paste_target_track(&self) -> Option<TrackId> {
        self.selected_track
            .filter(|id| self.project().track(*id).is_some())
            .or_else(|| self.project().tracks.first().map(|track| track.id))
    }

    fn on_transpose_up(
        &mut self,
        _: &actions::TransposeUp,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::TransposeNotes(1), cx);
        cx.notify();
    }

    fn on_transpose_down(
        &mut self,
        _: &actions::TransposeDown,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::TransposeNotes(-1), cx);
        cx.notify();
    }

    fn on_octave_up(
        &mut self,
        _: &actions::OctaveUp,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::TransposeNotes(12), cx);
        cx.notify();
    }

    fn on_octave_down(
        &mut self,
        _: &actions::OctaveDown,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::TransposeNotes(-12), cx);
        cx.notify();
    }

    fn on_step_back(
        &mut self,
        _: &actions::StepBack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Under step input the arrows walk the step cursor, which is the playhead too: back
        // takes the last step away so it can be played again, forward leaves a rest.
        if self.session.step_input().is_some() {
            self.session.step_back();
            cx.notify();
            return;
        }
        self.step_playhead(-1);
        cx.notify();
    }

    fn on_step_forward(
        &mut self,
        _: &actions::StepForward,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.step_input().is_some() {
            self.session.step_rest();
            cx.notify();
            return;
        }
        self.step_playhead(1);
        cx.notify();
    }

    fn on_select_previous_track(
        &mut self,
        _: &actions::SelectPreviousTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_adjacent_track(-1);
        cx.notify();
    }

    fn on_select_next_track(
        &mut self,
        _: &actions::SelectNextTrack,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_adjacent_track(1);
        cx.notify();
    }

    fn on_nudge_notes_left(
        &mut self,
        _: &actions::NudgeNotesLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge_notes(-1);
        cx.notify();
    }

    fn on_nudge_notes_right(
        &mut self,
        _: &actions::NudgeNotesRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge_notes(1);
        cx.notify();
    }

    fn on_nudge_clips_left(
        &mut self,
        _: &actions::NudgeClipsLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge_clips(-1);
        cx.notify();
    }

    fn on_nudge_clips_right(
        &mut self,
        _: &actions::NudgeClipsRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge_clips(1);
        cx.notify();
    }

    /// Selects every clip in the song, on every track.
    ///
    /// Not only the clips of the selected track: ⌘A means everything in the thing you are looking
    /// at, and what the arrangement shows is the whole song.
    fn on_select_all_clips(
        &mut self,
        _: &actions::SelectAllClips,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clips: std::collections::BTreeSet<ClipId> = self.session.all_clip_ids().collect();
        // The editors keep pointing at the clip they were on, so selecting everything does not
        // swap the piano roll out from under the user.
        let primary = self.selected_clip.filter(|id| clips.contains(id));
        self.select_clips(clips, primary);
        cx.notify();
    }

    fn on_duplicate_clip(
        &mut self,
        _: &actions::DuplicateClip,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::DuplicateClip(clip), cx);
        }
        cx.notify();
    }

    fn on_split_clip(
        &mut self,
        _: &actions::SplitClip,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::SplitClipAtPlayhead(clip), cx);
        }
        cx.notify();
    }

    fn on_join_clips(
        &mut self,
        _: &actions::JoinClips,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::JoinClips(clip), cx);
        }
        cx.notify();
    }

    fn on_toggle_clip_mute(
        &mut self,
        _: &actions::ToggleClipMute,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::ToggleClipMute(clip), cx);
        }
        cx.notify();
    }

    fn on_toggle_clip_loop(
        &mut self,
        _: &actions::ToggleClipLoop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(clip) = self.selected_clip {
            self.run_menu_command(MenuCommand::ToggleClipLoop(clip), cx);
        }
        cx.notify();
    }

    fn on_quantize_starts(
        &mut self,
        _: &actions::QuantizeNoteStarts,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::QuantizeNotes(Quantize::Starts), cx);
        cx.notify();
    }

    fn on_quantize_lengths(
        &mut self,
        _: &actions::QuantizeNoteLengths,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::QuantizeNotes(Quantize::Lengths), cx);
        cx.notify();
    }

    fn on_quantize_notes(
        &mut self,
        _: &actions::QuantizeNotes,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu_command(MenuCommand::QuantizeNotes(Quantize::Both), cx);
        cx.notify();
    }

    fn on_undo(&mut self, _: &actions::Undo, _window: &mut Window, cx: &mut Context<Self>) {
        self.undo();
        cx.notify();
    }

    fn on_redo(&mut self, _: &actions::Redo, _window: &mut Window, cx: &mut Context<Self>) {
        self.redo();
        cx.notify();
    }

    fn on_panic_stop(
        &mut self,
        _: &actions::PanicStop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Escape takes back the nearest thing first. Panicking the engine while a menu is up
        // would be a surprising answer to "never mind", and so would silencing a drag that the
        // user only wanted to abandon — so each of these returns rather than falling through.
        //
        // The menus close themselves on Escape now, in their own key handlers, because a menu
        // takes every binding out of reach while it is open and this one is a binding. Kept
        // because the action is dispatchable from the palette as well as from the keyboard, and
        // "silence everything" arriving from there should still put a menu away rather than
        // leave it hanging over a stopped engine.
        if self.close_menu() || self.close_menu_bar() {
            cx.notify();
            return;
        }
        if self.dismiss_mixer_wire_tooltip(cx) {
            return;
        }
        if self.export_dialog.take().is_some() {
            cx.notify();
            return;
        }
        if self.clip_processor.take().is_some() {
            cx.notify();
            return;
        }
        // A gesture in progress goes back where it started. Clearing the field alone would
        // leave the session's transaction open, and every edit after that inaudible.
        if self.abort_drag() {
            self.stop_audition();
            cx.notify();
            return;
        }
        if self.close_current_utility(window) {
            cx.notify();
            return;
        }
        // A finished export is a sheet with one button on it, and Escape is how a sheet closes.
        // A running one has no cancel, so Escape leaves it alone rather than pretending.
        if self
            .export
            .as_ref()
            .is_some_and(|export| export.result.is_some())
        {
            self.export = None;
            cx.notify();
            return;
        }
        // A selection is the last thing to give back before the engine. Escape is what every
        // editor deselects with, and a hand that pressed it to let go of some notes got a panic
        // and a status line instead. The clip the roll is showing stays: dropping it would empty
        // the editor rather than the selection inside it.
        if !self.selected_notes.is_empty() {
            self.selected_notes.clear();
            cx.notify();
            return;
        }
        if self.selected_clips.len() > 1 {
            self.selected_clips = self.selected_clip.into_iter().collect();
            cx.notify();
            return;
        }
        // Before the panic rather than after: the engine silences its voices, and a keyboard that
        // still believed it was holding three of them would send their releases into the quiet
        // and then refuse to strike those notes again.
        self.session.release_typed_notes();
        self.session.panic();
        self.set_status(self.t(Key::PanicStopped));
        cx.notify();
    }

    fn on_zoom_in(&mut self, _: &actions::ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        if self.track_grid_under(window.mouse_position()) {
            self.track_grid
                .zoom_by(crate::ui::track_grid::TILE_ZOOM_STEP);
            cx.notify();
            return;
        }
        let surface = self.time_surface_at(window.mouse_position());
        self.time_view_mut(surface).zoom_step(true);
        cx.notify();
    }

    fn on_reveal_playhead(
        &mut self,
        _: &actions::RevealPlayhead,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_playhead();
        cx.notify();
    }

    fn on_zoom_out(&mut self, _: &actions::ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.track_grid_under(window.mouse_position()) {
            self.track_grid
                .zoom_by(1.0 / crate::ui::track_grid::TILE_ZOOM_STEP);
            cx.notify();
            return;
        }
        let surface = self.time_surface_at(window.mouse_position());
        self.time_view_mut(surface).zoom_step(false);
        cx.notify();
    }

    fn on_increase_track_height(
        &mut self,
        _: &actions::IncreaseTrackHeight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_track_height_fraction(
            self.current_track_height_fraction() + crate::ui::commands::TRACK_HEIGHT_STEP,
        );
        cx.notify();
    }

    fn on_decrease_track_height(
        &mut self,
        _: &actions::DecreaseTrackHeight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_track_height_fraction(
            self.current_track_height_fraction() - crate::ui::commands::TRACK_HEIGHT_STEP,
        );
        cx.notify();
    }

    /// Puts the next of the roll's tools in hand, and says which one that is.
    ///
    /// The status line rather than the tool strip alone, because the strip is only on screen when
    /// the piano roll is: the editor panel can be hidden or showing the mixer, and a mode changed
    /// where nothing says so is the whole hazard of having tools at all. A gesture in progress
    /// keeps the tool it started with — swapping tools out from under a drag would leave it half
    /// one thing and half another.
    fn on_next_tool(
        &mut self,
        _: &actions::NextTool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some() {
            return;
        }
        self.tool = self.tool.next();
        self.set_status(messages::tool_in_hand(
            self.language(),
            self.t(self.tool.label()),
        ));
        cx.notify();
    }

    /// Opens the tempo sheet, aimed where the readout is.
    ///
    /// These four reach the readouts in the middle of the transport bar, which until now answered
    /// to the mouse and to nothing else — which meant they were absent from the command palette,
    /// from the settings window's list of keys, and from the reach of anybody who works from the
    /// keyboard.
    fn on_set_tempo(
        &mut self,
        _: &actions::SetTempo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_for_tempo();
        cx.notify();
    }

    fn on_set_time_signature(
        &mut self,
        _: &actions::SetTimeSignature,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_for_signature();
        cx.notify();
    }

    fn on_cycle_grid(
        &mut self,
        _: &actions::CycleGrid,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cycle_grid();
        // The grid button is in the corner of the transport bar and a keystroke does not point at
        // it, so the status line is what says the division changed.
        self.set_status(messages::grid_set(self.language(), self.grid_label()));
        cx.notify();
    }

    fn on_go_to_position(
        &mut self,
        _: &actions::GoToPosition,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_for_position();
        cx.notify();
    }

    fn on_toggle_library(
        &mut self,
        _: &actions::ToggleLibrary,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Library);
        cx.notify();
    }

    fn on_toggle_inspector(
        &mut self,
        _: &actions::ToggleInspector,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Inspector);
        cx.notify();
    }

    fn on_toggle_piano_roll(
        &mut self,
        _: &actions::TogglePianoRoll,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::PianoRoll);
        cx.notify();
    }

    fn on_toggle_mixer(
        &mut self,
        _: &actions::ToggleMixer,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Mixer);
        cx.notify();
    }

    fn on_toggle_log(
        &mut self,
        _: &actions::ToggleLog,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Log);
        cx.notify();
    }

    fn on_toggle_agent(
        &mut self,
        _: &actions::ToggleAgent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Agent);
        cx.notify();
    }

    fn on_open_in_codex_desktop(
        &mut self,
        _: &actions::OpenInCodexDesktop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::CodexDesktop, cx);
    }

    fn on_open_in_claude_desktop(
        &mut self,
        _: &actions::OpenInClaudeDesktop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::ClaudeDesktop, cx);
    }

    fn on_open_in_antigravity_desktop(
        &mut self,
        _: &actions::OpenInAntigravityDesktop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::AntigravityDesktop, cx);
    }

    fn on_open_in_opencode_desktop(
        &mut self,
        _: &actions::OpenInOpenCodeDesktop,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::OpenCodeDesktop, cx);
    }

    fn on_open_in_t3_code(
        &mut self,
        _: &actions::OpenInT3Code,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::T3Code, cx);
    }

    fn on_open_in_codex_cli(
        &mut self,
        _: &actions::OpenInCodexCli,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::CodexCli, cx);
    }

    fn on_open_in_claude_code_cli(
        &mut self,
        _: &actions::OpenInClaudeCodeCli,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::ClaudeCodeCli, cx);
    }

    fn on_open_in_antigravity_cli(
        &mut self,
        _: &actions::OpenInAntigravityCli,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::AntigravityCli, cx);
    }

    fn on_open_in_opencode_cli(
        &mut self,
        _: &actions::OpenInOpenCodeCli,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_in_external_agent(auris_session::ExternalAgentApp::OpenCodeCli, cx);
    }

    fn on_toggle_history(
        &mut self,
        _: &actions::ToggleHistory,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::History);
        cx.notify();
    }

    /// Shows or hides one of the annotation strips over the arrangement, and keeps the choice.
    ///
    /// The one place they are switched, so the View menu, the shortcuts and the strips' own
    /// right-click menus cannot disagree about what turning one off means.
    pub(crate) fn toggle_timeline_lane(&mut self, lane: TimelineLane, cx: &mut Context<Self>) {
        self.panels.lanes.toggle(lane);
        self.remember_layout();
        cx.notify();
    }

    fn on_toggle_structure_lane(
        &mut self,
        _: &actions::ToggleStructureLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_timeline_lane(TimelineLane::Structure, cx);
    }

    fn on_toggle_key_lane(
        &mut self,
        _: &actions::ToggleKeyLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_timeline_lane(TimelineLane::Keys, cx);
    }

    fn on_toggle_chord_lane(
        &mut self,
        _: &actions::ToggleChordLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_timeline_lane(TimelineLane::Chords, cx);
    }

    fn on_toggle_lyrics_lane(
        &mut self,
        _: &actions::ToggleLyricsLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_timeline_lane(TimelineLane::Lyrics, cx);
    }

    fn on_toggle_tempo_marks(
        &mut self,
        _: &actions::ToggleTempoMarks,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panels.lanes.tempo = !self.panels.lanes.tempo;
        self.remember_layout();
        cx.notify();
    }

    fn on_toggle_bend_lane(
        &mut self,
        _: &actions::ToggleBendLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_curve_lane(ClipCurve::Bend);
        cx.notify();
    }

    fn on_toggle_event_list(
        &mut self,
        _: &actions::ToggleEventList,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_event_list();
        cx.notify();
    }

    fn on_toggle_modulation_lane(
        &mut self,
        _: &actions::ToggleModulationLane,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_curve_lane(ClipCurve::MODULATION);
        cx.notify();
    }

    /// Shows or hides one of the roll's curve strips, and remembers it.
    fn toggle_curve_lane(&mut self, which: ClipCurve) {
        let shown = self.panels.curve_lane(which);
        self.panels.set_curve_lane(which, !shown);
        self.remember_layout();
    }

    fn on_open_settings(
        &mut self,
        _: &actions::OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(cx);
        cx.notify();
    }

    fn on_open_command_palette(
        &mut self,
        _: &actions::OpenCommandPalette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_palette();
        cx.notify();
    }
}

/// What the window as a whole does, driven through gpui's test platform.
///
/// The layout is the one thing here that has no pure function to test: it is the arrangement of
/// real elements at a real size, and until now the only way to find out that a panel had fallen
/// off the bottom edge was to drag the window smaller and look.
#[cfg(test)]
mod window_tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32};

    use auris_session::prelude::{
        AudioExportFormat, Mp3Bitrate, Ticks, VorbisQuality, WavBitDepth,
    };
    use gpui::{TestAppContext, px, size};

    use crate::actions;
    use crate::app::{AudioExportTarget, ExportState};
    use crate::dock::Panel;
    use crate::harness::{WINDOW, click, open, paint, resize, with_a_clip};

    #[gpui::test]
    fn rename_accepts_the_native_line_start_shortcut(cx: &mut TestAppContext) {
        let (app, cx, track, _) = with_a_clip(cx);
        app.update(cx, |this, _| this.prompt_to_rename_track(track));
        paint(&app, cx);
        cx.simulate_input("alpha beta");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "secondary-left"
        } else {
            "home"
        });
        cx.simulate_input("X");
        cx.simulate_keystrokes("enter");
        app.read_with(cx, |this, _| {
            assert_eq!(this.project().track(track).unwrap().name, "Xalpha beta");
        });
    }

    #[gpui::test]
    fn horizontal_and_ended_trackpad_events_do_not_change_timeline_zoom(cx: &mut TestAppContext) {
        let (app, cx, _, _) = with_a_clip(cx);
        let (position, zoom) = app.read_with(cx, |this, _| {
            (
                this.canvas.lanes.get().unwrap().center(),
                this.timeline.zoom_fraction(),
            )
        });
        for horizontal in [0.0, 24.0] {
            cx.simulate_event(gpui::ScrollWheelEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(horizontal), px(0.0))),
                touch_phase: gpui::TouchPhase::Ended,
                modifiers: gpui::Modifiers::alt(),
            });
            paint(&app, cx);
            app.read_with(cx, |this, _| {
                assert_eq!(this.timeline.zoom_fraction(), zoom)
            });
        }
    }

    #[gpui::test]
    fn native_quit_requests_keep_dirty_work_when_the_question_is_cancelled(
        cx: &mut TestAppContext,
    ) {
        let (app, cx, track, _) = with_a_clip(cx);
        for _ in 0..2 {
            cx.update(|window, cx| app.update(cx, |this, cx| this.quit_asking(window, cx)));
            paint(&app, cx);
            app.read_with(cx, |this, _| {
                assert!(matches!(
                    this.prompt.as_ref().map(|prompt| &prompt.body),
                    Some(crate::ui::prompt::PromptBody::Ask(
                        crate::ui::prompt::Question::Unsaved(
                            crate::ui::prompt::PendingAction::Quit
                        )
                    ))
                ));
            });
            cx.simulate_keystrokes("escape");
            app.read_with(cx, |this, _| {
                assert!(this.prompt.is_none());
                assert!(this.session.is_dirty());
                assert!(this.project().track(track).is_some());
            });
        }
    }

    #[gpui::test]
    fn focused_loop_owns_space_and_enter_before_transport(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let transport_commands = std::rc::Rc::new(std::cell::Cell::new(0));
        let observed = transport_commands.clone();
        cx.update(|_, cx| {
            cx.observe_keystrokes(move |event, _, _| {
                if event.action.as_ref().is_some_and(|action| {
                    action.as_any().is::<actions::TogglePlay>()
                        || action.as_any().is::<actions::ReturnToZero>()
                }) {
                    observed.set(observed.get() + 1);
                }
            })
            .detach();
        });
        click("loop", cx);
        paint(&app, cx);
        assert!(app.read_with(cx, |this, _| this.project().loop_enabled));
        // A focused native control owns activation. The transport action observer must not also
        // receive the same gesture, even though the default transport bindings use these keys.
        for (key, enabled) in [("space", false), ("enter", true)] {
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
            });
            paint(&app, cx);
            assert_eq!(
                app.read_with(cx, |this, _| this.project().loop_enabled),
                enabled
            );
        }
        assert_eq!(transport_commands.get(), 0);

        // Returning focus to the application canvas restores the transport shortcut path.
        cx.update(|window, cx| {
            app.read_with(cx, |this, _| this.focus.focus(window));
        });
        cx.simulate_keystrokes("space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
        });
        assert_eq!(transport_commands.get(), 1);
    }

    #[gpui::test]
    fn focused_loop_keeps_space_and_enter_when_transport_bindings_are_removed(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = open(cx);
        cx.update(|_, cx| {
            let mut keymap = crate::keymap::Keymap::default();
            keymap.unbind(actions::bindable("transport.play").unwrap());
            keymap.unbind(actions::bindable("transport.return").unwrap());
            keymap.apply(cx);
        });
        click("loop", cx);
        paint(&app, cx);
        for (key, enabled) in [("space", false), ("enter", true)] {
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
            });
            paint(&app, cx);
            assert_eq!(
                app.read_with(cx, |this, _| this.project().loop_enabled),
                enabled
            );
        }
    }

    #[gpui::test]
    fn focused_loop_precedes_remapped_transport_space(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        cx.update(|_, cx| {
            let mut keymap = crate::keymap::Keymap::default();
            assert!(keymap.set_at(actions::bindable("transport.play").unwrap(), 0, "enter"));
            assert!(keymap.set_at(actions::bindable("transport.return").unwrap(), 0, "space"));
            keymap.apply(cx);
        });
        click("loop", cx);
        paint(&app, cx);
        cx.simulate_keystrokes("space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
        });
        paint(&app, cx);
        assert!(!app.read_with(cx, |this, _| this.project().loop_enabled));
    }

    #[gpui::test]
    fn export_dialog_fits_its_choices_and_keeps_the_actions_in_view(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| this.language = auris_i18n::Language::Japanese);
        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        click("export-format-wav", cx);
        // At this width the Japanese notes used to leave nearly half the dialog empty.
        for viewport in [size(px(1538.), px(1028.)), WINDOW] {
            resize(&app, cx, viewport);
            let dialog = cx.debug_bounds("export-dialog").unwrap();
            let confirm = cx.debug_bounds("export-dialog-confirm").unwrap();
            let note = cx.debug_bounds("export-shaping-note").unwrap();
            assert!(
                dialog.top() > px(0.) && dialog.bottom() < viewport.height,
                "{dialog:?}"
            );
            assert!(confirm.bottom() < dialog.bottom());
            assert!(dialog.bottom() - confirm.bottom() < confirm.size.height);
            assert!(note.bottom() <= confirm.top());
            assert!(confirm.top() - note.bottom() < confirm.size.height);
        }
        let wav = cx.debug_bounds("export-dialog").unwrap();
        click("export-format-ogg", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("export-dialog").unwrap().size.height < wav.size.height);
    }

    #[gpui::test]
    fn export_dialog_scrolls_to_the_focused_choices_in_a_short_window(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let viewport = size(px(640.), px(480.));
        resize(&app, cx, viewport);
        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        let dialog = cx.debug_bounds("export-dialog").unwrap();
        assert!(dialog.top() > px(0.) && dialog.bottom() < viewport.height);
        let confirm = cx.debug_bounds("export-dialog-confirm").unwrap();
        assert!(confirm.bottom() < dialog.bottom());

        // From the default action, move back past Cancel and then wrap to the first format.
        cx.simulate_keystrokes("shift-tab shift-tab");
        paint(&app, cx);
        let last = cx.debug_bounds("export-normalize-4").unwrap();
        let body = app.read_with(cx, |this, _| this.export_scroll.bounds());
        assert!(last.bottom() <= body.bottom());
        assert_eq!(cx.debug_bounds("export-dialog-confirm").unwrap(), confirm);
        cx.simulate_keystrokes("tab tab tab");
        paint(&app, cx);
        let first = cx.debug_bounds("export-format-wav").unwrap();
        assert!(first.top() >= body.top());
        click("export-dialog-cancel", cx);
        app.read_with(cx, |this, _| assert!(this.export_dialog.is_none()));
    }

    #[gpui::test]
    fn audio_export_choices_are_tentative_until_the_dialog_is_confirmed(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let saved = app.read_with(cx, |this, _| this.settings.export);

        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let dialog = this.export_dialog.expect("the export choices are open");
            assert_eq!(dialog.target, AudioExportTarget::Mix);
            assert_eq!(dialog.settings, saved);
        });
        assert!(cx.debug_bounds("export-dialog").is_some());
        assert!(cx.debug_bounds("export-dialog-confirm").is_some());
        let looping = app.read_with(cx, |this, _| this.session.project().loop_enabled);
        cx.simulate_keystrokes("secondary-l");
        cx.dispatch_action(actions::ToggleLoop);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.session.project().loop_enabled,
                looping,
                "neither a shortcut nor a native-menu action reached the document behind the dialog"
            );
        });

        click("export-format-mp3", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("export-bitrate-256").is_some());
        click("export-bitrate-320", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let tentative = this.export_dialog.expect("the choices stay open").settings;
            assert_eq!(tentative.format, AudioExportFormat::Mp3);
            assert_eq!(tentative.mp3_bitrate, Mp3Bitrate::Kbps320);
            assert_eq!(this.settings.export, saved, "nothing was committed yet");
        });

        click("export-format-ogg", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let controls = super::export_dialog_controls(
                this.export_dialog.unwrap(),
                this.project().sample_rate,
            );
            assert!(!controls.iter().any(|choice| {
                matches!(
                    choice,
                    super::ExportDialogControl::Depth(_) | super::ExportDialogControl::Dither
                )
            }));
        });
        click("export-vorbis-quality-8", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let tentative = this.export_dialog.expect("the choices stay open").settings;
            assert_eq!(tentative.format, AudioExportFormat::Ogg);
            assert_eq!(tentative.vorbis_quality, VorbisQuality::Q8);
            assert_eq!(this.settings.export, saved, "nothing was committed yet");
        });

        click("export-format-wav", cx);
        paint(&app, cx);

        click("export-depth-16", cx);
        paint(&app, cx);
        click("export-rate-44100", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let tentative = this.export_dialog.expect("the choices stay open").settings;
            assert_eq!(tentative.bit_depth, WavBitDepth::Int16);
            assert_eq!(tentative.sample_rate, Some(44_100));
            assert_eq!(this.settings.export, saved, "nothing was committed yet");
        });

        click("export-dialog-cancel", cx);
        cx.run_until_parked();
        app.read_with(cx, |this, _| {
            assert!(this.export_dialog.is_none());
            assert_eq!(this.settings.export, saved);
        });

        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        cx.simulate_keystrokes("escape");
        app.read_with(cx, |this, _| {
            assert!(this.export_dialog.is_none());
        });
    }

    #[gpui::test]
    fn export_dialog_traps_focus_activates_choices_and_restores_the_pane(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let saved = app.read_with(cx, |this, _| this.settings.export);
        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        cx.update(|window, cx| {
            app.read_with(cx, |this, _| {
                assert!(this.modal_focus.export_confirm().is_focused(window));
            });
        });

        cx.simulate_keystrokes("tab tab enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.export_dialog.unwrap().settings.format,
                AudioExportFormat::Flac,
                "Enter activates the focused choice instead of the default action"
            );
            assert_eq!(this.settings.export, saved);
        });

        cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
        cx.update(|window, cx| {
            app.read_with(cx, |this, _| {
                assert!(this.modal_focus.export_cancel().is_focused(window));
            });
        });
        cx.simulate_keystrokes("space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
        });
        paint(&app, cx);
        cx.update(|window, cx| {
            app.read_with(cx, |this, cx| {
                assert!(this.export_dialog.is_none());
                assert_eq!(this.settings.export, saved);
                assert!(this.pane_focused(crate::app::Pane::Arrangement, window, cx));
            });
        });
    }

    #[gpui::test]
    fn every_audio_export_command_opens_the_same_choice_flow(cx: &mut TestAppContext) {
        let (app, cx, _, _) = with_a_clip(cx);

        app.update(cx, |this, _| {
            this.session.set_loop_region(Ticks::ZERO, Ticks::QUARTER);
        });
        cx.dispatch_action(actions::ExportCycle);
        cx.run_until_parked();
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.export_dialog.map(|dialog| dialog.target),
                Some(AudioExportTarget::Cycle)
            );
        });
        // Close the first modal as a user would and repaint its action listener tree. Mutating
        // only the model would leave the old modal root mounted and correctly consuming the next
        // native-menu command.
        cx.simulate_keystrokes("escape");
        paint(&app, cx);

        cx.dispatch_action(actions::ExportStems);
        cx.run_until_parked();
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.export_dialog.map(|dialog| dialog.target),
                Some(AudioExportTarget::Stems)
            );
        });
    }

    #[test]
    fn shaping_is_offered_for_everything_but_stems_and_fits_the_focus_ring() {
        use super::{ExportDialogControl, export_dialog_controls};
        use crate::app::{ExportDialog, ModalFocus};
        let settings = auris_session::ExportPreferences {
            // A custom rate is the one choice that adds a button of its own.
            sample_rate: Some(22_050),
            ..Default::default()
        };
        for target in [
            AudioExportTarget::Mix,
            AudioExportTarget::Cycle,
            AudioExportTarget::Stems,
            AudioExportTarget::Sections,
        ] {
            let dialog = ExportDialog {
                target,
                settings,
                intro_loop: Some(false),
            };
            let controls = export_dialog_controls(dialog, 48_000.0);
            assert!(
                controls.len() <= ModalFocus::EXPORT_OPTION_COUNT,
                "{target:?}"
            );
            assert_eq!(
                controls.contains(&ExportDialogControl::IntroLoop),
                target == AudioExportTarget::Mix,
                "{target:?}"
            );
            assert_eq!(
                controls.contains(&ExportDialogControl::TrimSilence),
                target != AudioExportTarget::Stems,
                "{target:?}"
            );
        }
    }

    #[test]
    fn intro_loop_is_offered_on_a_looping_mix_and_takes_the_trim_away() {
        use super::{ExportDialogControl, export_dialog_controls};
        use crate::app::ExportDialog;
        let dialog = |format, intro_loop| ExportDialog {
            target: AudioExportTarget::Mix,
            settings: auris_session::ExportPreferences {
                format,
                ..Default::default()
            },
            intro_loop,
        };
        let controls = |dialog| export_dialog_controls(dialog, 48_000.0);
        let ogg = AudioExportFormat::Ogg;
        // A song that does not loop shows the choice disabled, out of the focus ring.
        assert!(!controls(dialog(ogg, None)).contains(&ExportDialogControl::IntroLoop));
        assert!(!dialog(ogg, None).writes_intro_loop());
        let off = controls(dialog(ogg, Some(false)));
        assert!(off.contains(&ExportDialogControl::IntroLoop));
        assert!(off.contains(&ExportDialogControl::TrimSilence));
        let on = controls(dialog(ogg, Some(true)));
        assert!(on.contains(&ExportDialogControl::IntroLoop));
        assert!(
            !on.contains(&ExportDialogControl::TrimSilence),
            "a looping file is never trimmed"
        );
        // FLAC and MP3 have nowhere to keep the loop points.
        for format in [AudioExportFormat::Flac, AudioExportFormat::Mp3] {
            assert!(!dialog(format, Some(true)).writes_intro_loop());
            assert!(
                !controls(dialog(format, Some(true))).contains(&ExportDialogControl::IntroLoop)
            );
        }
        assert!(dialog(AudioExportFormat::Wav, Some(true)).writes_intro_loop());
    }

    #[gpui::test]
    fn a_looping_song_exports_its_intro_and_one_cycle_with_loop_points(cx: &mut TestAppContext) {
        let (app, cx) = with_two_sections(cx);
        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let dialog = this.export_dialog.expect("the dialog is open");
            assert_eq!(dialog.intro_loop, None, "looping is off");
        });
        cx.simulate_keystrokes("escape");
        paint(&app, cx);
        // Looping on, over everything after the first bar.
        app.update(cx, |this, _| {
            this.session
                .set_loop_region(Ticks::QUARTER * 4, Ticks::QUARTER * 16);
            this.session.set_loop_enabled(true);
        });
        cx.dispatch_action(actions::ExportAudio);
        paint(&app, cx);
        click("export-format-ogg", cx);
        paint(&app, cx);
        click("export-intro-loop", cx);
        paint(&app, cx);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("theme.ogg");
        let scripted = path.clone();
        app.update(cx, |this, _| {
            assert!(this.export_dialog.unwrap().writes_intro_loop());
            this.scripted_export_destination = Some(scripted);
        });
        click("export-dialog-confirm", cx);
        paint(&app, cx);
        cx.run_until_parked();
        let rate = app.read_with(cx, |this, _| {
            let export = this.export.as_ref().expect("the export ran");
            assert!(matches!(export.result, Some(Ok(_))), "{:?}", export.result);
            this.project().sample_rate
        });
        let bytes = std::fs::read(&path).unwrap();
        // One bar of lead-in at 120 BPM.
        let tag = format!("LOOPSTART={}", (2.0 * rate).round() as u64);
        assert!(
            bytes
                .windows(tag.len())
                .any(|window| window == tag.as_bytes()),
            "{tag} is written"
        );
        let decoded = auris_session::decode_audio(&path, rate).unwrap();
        let seconds = decoded.frame_count() as f64 / decoded.sample_rate();
        assert!(
            (seconds - 8.0).abs() < 0.01,
            "lead-in and one cycle, no tail: {seconds} s"
        );
    }

    /// A window with one lead part and two sections, a struck note in each.
    fn with_two_sections(
        cx: &mut TestAppContext,
    ) -> (
        gpui::Entity<crate::app::AurisApp>,
        &mut gpui::VisualTestContext,
    ) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            let track = this
                .session
                .add_instrument_track("Lead", "auris.synth.lead")
                .unwrap();
            let clip = this
                .session
                .add_midi_clip(track, "Cues", Ticks::ZERO, Ticks::QUARTER * 16)
                .unwrap();
            for at in [Ticks::ZERO, Ticks::QUARTER * 8] {
                this.session
                    .add_note(
                        clip,
                        auris_session::prelude::Note::new(72, at, Ticks::QUARTER),
                    )
                    .unwrap();
            }
            this.session.set_section(Ticks::ZERO, Some("Coin".into()));
            this.session
                .set_section(Ticks::QUARTER * 8, Some("Jump".into()));
        });
        paint(&app, cx);
        (app, cx)
    }

    #[gpui::test]
    fn sections_are_exported_as_trimmed_normalised_files(cx: &mut TestAppContext) {
        let (app, cx) = with_two_sections(cx);
        let folder = tempfile::tempdir().unwrap();
        cx.dispatch_action(actions::ExportSections);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.export_dialog.map(|dialog| dialog.target),
                Some(AudioExportTarget::Sections)
            );
        });
        click("export-format-ogg", cx);
        paint(&app, cx);
        click("export-trim-silence", cx);
        paint(&app, cx);
        click("export-mono", cx);
        paint(&app, cx);
        click("export-normalize-1", cx);
        paint(&app, cx);
        let folder_path = folder.path().to_path_buf();
        app.update(cx, |this, _| {
            this.scripted_export_destination = Some(folder_path);
        });
        click("export-dialog-confirm", cx);
        paint(&app, cx);
        cx.run_until_parked();
        app.read_with(cx, |this, _| {
            let export = this.export.as_ref().expect("the export ran");
            assert!(matches!(export.result, Some(Ok(_))), "{:?}", export.result);
            let saved = this.settings.export;
            assert!(saved.trim_silence && saved.mono, "the choices are kept");
            assert_eq!(saved.normalize, auris_session::ExportNormalize::PeakMinus1);
        });
        for name in ["Coin.ogg", "Jump.ogg"] {
            let path = folder.path().join(name);
            let decoded = auris_session::decode_audio(&path, 48_000.0).unwrap();
            assert_eq!(decoded.channel_count(), 1, "{name}");
            let seconds = decoded.frame_count() as f64 / decoded.sample_rate();
            assert!(
                seconds < 3.0,
                "{name} was trimmed to its sound: {seconds} s"
            );
            let peak = auris_core_peak_db(&decoded);
            assert!((-2.5..=0.0).contains(&peak), "{name} peaks at {peak} dBFS");
        }
    }

    fn auris_core_peak_db(buffer: &auris_session::prelude::AudioBuffer) -> f32 {
        20.0 * buffer.peak().log10()
    }

    #[gpui::test]
    fn a_song_without_sections_is_refused_before_the_dialog(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        cx.dispatch_action(actions::ExportSections);
        paint(&app, cx);
        app.read_with(cx, |this, _| assert!(this.export_dialog.is_none()));
    }

    #[gpui::test]
    fn a_focused_slider_claims_right_before_the_window_playhead_binding(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        paint(&app, cx);
        let (zoom, playhead) = app.read_with(cx, |this, _| {
            (this.timeline.zoom_fraction(), this.session.playhead())
        });

        crate::harness::click("timeline-zoom", cx);
        cx.simulate_keystrokes("right");

        app.read_with(cx, |this, _| {
            assert!((this.timeline.zoom_fraction() - (zoom + 0.01)).abs() < 1e-6);
            assert_eq!(this.session.playhead(), playhead);
        });
    }

    #[gpui::test]
    fn a_running_export_draws_a_bar_and_numeric_progress(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            this.export = Some(ExportState {
                path: PathBuf::from("Song.wav"),
                progress: Arc::new(AtomicU32::new(0.42f32.to_bits())),
                result: None,
                cancel: Arc::new(AtomicBool::new(false)),
                window: None,
            });
        });
        paint(&app, cx);

        assert!(cx.debug_bounds("export-progress-bar").is_some());
        assert!(cx.debug_bounds("export-progress-fill").is_some());
        assert!(cx.debug_bounds("export-progress-percentage").is_some());
        cx.update(|window, cx| {
            app.read_with(cx, |this, _| {
                assert!(this.modal_focus.export_cancel().is_focused(window));
            });
        });

        let looping = app.read_with(cx, |this, _| this.project().loop_enabled);
        cx.dispatch_action(actions::ToggleLoop);
        cx.simulate_keystrokes("escape");
        app.read_with(cx, |this, _| {
            assert_eq!(this.project().loop_enabled, looping);
            assert!(
                this.export.is_some(),
                "Escape does not pretend that an in-flight export was cancelled"
            );
            assert!(!this.export.as_ref().unwrap().cancelling());
        });
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        app.read_with(cx, |this, _| {
            assert!(
                this.export.as_ref().unwrap().cancelling(),
                "the focused Cancel button is operable without a pointer"
            );
        });

        app.update(cx, |this, _| {
            this.export.as_mut().unwrap().result = Some(Ok("Done".into()));
        });
        paint(&app, cx);
        cx.simulate_keystrokes("shift-tab space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
        });
        app.read_with(cx, |this, _| {
            assert!(
                this.export.is_none(),
                "Tab stays on the sole Close button and Space activates it"
            );
        });
    }

    /// Every surface the pointer works in, and where it was drawn.
    fn surfaces(
        app: &gpui::Entity<crate::app::AurisApp>,
        cx: &gpui::TestAppContext,
    ) -> Vec<(&'static str, gpui::Bounds<gpui::Pixels>)> {
        app.read_with(cx, |this, _| {
            [
                ("the clip lanes", this.canvas.lanes.get()),
                ("the bar ruler", this.canvas.ruler.get()),
                ("the piano roll", this.canvas.roll.get()),
            ]
            .into_iter()
            .map(|(name, bounds)| {
                (
                    name,
                    bounds.unwrap_or_else(|| panic!("{name} was not drawn")),
                )
            })
            .collect()
        })
    }

    /// The controls at the end of a panel's header strip stay reachable in a narrow window.
    ///
    /// A dock is clipped, so anything pushed past its edge cannot be clicked at all — and what
    /// sits at the end of a strip is the part that goes first, because a flex item's `min-width`
    /// is `auto` and a panel that will not shrink below its own content takes the width it wants
    /// whatever the dock says. The words in front of the controls are what should give way.
    ///
    /// Both panels that share the bottom dock and had this shape. The mixer, which had it first,
    /// already carries the fix and the note explaining it.
    #[gpui::test]
    fn a_panels_header_controls_stay_on_screen_in_a_narrow_window(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| this.open_clip_in_editor(clip));

        // 640×480 is the smallest window `main` will open — see `fitted_size`.
        for viewport in [WINDOW, size(px(900.), px(600.)), size(px(640.), px(480.))] {
            for (panel, controls) in [
                (
                    Panel::PianoRoll,
                    ["roll-snap", "roll-lanes", "roll-zoom"].as_slice(),
                ),
                (Panel::Log, ["log-clear"].as_slice()),
                (Panel::History, ["history-name-version"].as_slice()),
            ] {
                app.update(cx, |this, _| this.show_panel(panel));
                resize(&app, cx, viewport);
                for control in controls {
                    let bounds = cx
                        .debug_bounds(control)
                        .unwrap_or_else(|| panic!("`{control}` was not drawn at all"));
                    assert!(
                        bounds.right() <= viewport.width,
                        "`{control}` reaches {:?}, past the right of a {viewport:?} window",
                        bounds.right()
                    );
                    assert!(
                        bounds.size.width > px(0.0),
                        "`{control}` was squeezed to nothing in a {viewport:?} window"
                    );
                }
            }
        }
    }

    /// Every surface the pointer works in is still reachable when the window is small.
    ///
    /// Reachable, not *wholly on screen*: a dock is clipped on purpose, because a panel can be
    /// given a dock it was never laid out for and the roll's header strip is wider than a side
    /// column. What must not happen is a surface whose own corner is off the window or which has
    /// been squeezed to nothing — either way the panel simply stops answering the pointer, which
    /// reads as the panel being broken rather than as the window being too small for it.
    #[gpui::test]
    fn the_editing_surfaces_stay_reachable_in_a_small_window(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| this.open_clip_in_editor(clip));

        // The second is below the smallest window `main` will open — see `fitted_size` — so
        // anything that survives it survives every window a user can be given.
        for viewport in [WINDOW, size(px(600.), px(460.))] {
            resize(&app, cx, viewport);
            for (name, bounds) in surfaces(&app, cx) {
                assert!(
                    bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
                    "{name} was squeezed to nothing in a {viewport:?} window"
                );
                assert!(
                    bounds.origin.x >= px(0.0)
                        && bounds.origin.x < viewport.width
                        && bounds.origin.y >= px(0.0)
                        && bounds.origin.y < viewport.height,
                    "{name} starts at {:?}, off a {viewport:?} window",
                    bounds.origin
                );
                assert!(
                    bounds.origin.y + bounds.size.height.min(viewport.height) > px(0.0),
                    "{name} has no height left on screen in a {viewport:?} window"
                );
            }
        }
    }
}
