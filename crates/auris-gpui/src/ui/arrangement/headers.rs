//! The left column: one header per track, and the buttons that add another.
//!
//! Its own file because it is the one surface of the arrangement that is not painted. It is
//! ordinary gpui elements — the same faders, meters and buttons the mixer is built from — and so
//! it shares nothing with the canvases opposite except the row list, which it walks rather than
//! the track list so that the two columns cannot disagree about where a track is.

use auris_i18n::Key;
use auris_session::prelude::*;

#[path = "header_state.rs"]
mod header_state;

use gpui::{
    self, Axis, IntoElement, MouseButton, MouseDownEvent, Pixels, SharedString, div, prelude::*,
    px, relative,
};

use crate::app::{AurisApp, Drag};
use crate::theme::Metrics;
use crate::ui::automation;
use crate::ui::widgets::{ButtonStyle, Latch, button, channel_meter};

/// How tall the strip along the bottom of a header that resizes its lane is.
///
/// Narrower than [`Metrics::SPLITTER`], which the dividers between panels use, because a splitter
/// is a gap *between* two panels and this is a strip taken out of one. It is the header's bottom
/// padding — `track_header` sets it from here — so nothing else is ever underneath it, and every
/// pixel spent here is a pixel the pan fader does not get.
const RESIZE_BAND: Pixels = px(4.0);

/// Below the ordinary saved height there is not room for the header's three content rows.
const COMPACT_TRACK_HEADER_BELOW: f32 = 72.0;

/// From this height the pan fader has a row of its own under the volume; below it the two share
/// one. The ordinary saved height is one row short of three: stacked there, the pan row ran out
/// of the bottom of the header and its label and fader were cut off.
const STACKED_TRACK_HEADER_FROM: f32 = 96.0;

/// How a track's arm button is latched.
///
use atelier::timeline::arm_latch;

impl AurisApp {
    /// The left column: one header per track, plus the spacer opposite the ruler.
    pub(super) fn render_track_headers(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = self.selected_track;
        let has_solo = self.project().has_solo();
        let dragging = match self.drag {
            Some(Drag::TrackReorder { track, .. }) => Some(track),
            _ => None,
        };

        // Built from the lane rows rather than from the track list, so the two columns cannot
        // disagree about where a track is. They did: an open automation lane added a row on the
        // canvas side and nothing on this one, and every header below it sat a row too high.
        let rows = self.lane_rows();
        let mut index = 0usize;
        let headers: Vec<gpui::AnyElement> = rows
            .iter()
            .map(|row| match row.kind {
                automation::RowKind::Automation(target) => {
                    self.automation_gutter(row.height, target)
                }
                automation::RowKind::Clips => {
                    let header =
                        self.track_header(index, row.track, dragging, has_solo, selected, cx);
                    index += 1;
                    header
                }
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .w(self.panels.header_width)
            .flex_shrink_0()
            .child(self.track_header_toolbar(cx))
            .when(self.spectrograms.project_enabled, |this| {
                this.child(
                    div()
                        .h(crate::ui::spectrogram::PROJECT_SPECTROGRAM_HEIGHT)
                        .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .id("track-headers")
                    .relative()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    // Ctrl-wheel changes the whole list's density while an ordinary wheel keeps
                    // moving the same column it moves over the clips.
                    .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                        let delta = event.delta.pixel_delta(px(24.0));
                        if event.modifiers.control {
                            let step = if delta.y > px(0.0) {
                                crate::ui::commands::TRACK_HEIGHT_STEP
                            } else if delta.y < px(0.0) {
                                -crate::ui::commands::TRACK_HEIGHT_STEP
                            } else {
                                0.0
                            };
                            if step != 0.0 {
                                this.set_track_height_fraction(
                                    this.current_track_height_fraction() + step,
                                );
                            }
                            cx.stop_propagation();
                        } else {
                            this.scroll_lanes_by(-delta.y);
                        }
                        cx.notify();
                    }))
                    // The list itself remains useful before it has a first row and below its
                    // last one. A right-press there opens the same creation menu as empty space
                    // in the arrangement, so making the first track does not require aiming at
                    // the timeline and making the next one does not require finding a row first.
                    .on_mouse_down(
                        MouseButton::Right,
                        AurisApp::opens_menu(cx, |this, at| this.arrangement_menu(at)),
                    )
                    .child(
                        // Pushed up by the shared offset rather than given its own scrollbar, so
                        // a header can never drift out of line with the lane it belongs to.
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(-self.lane_scroll)
                            .flex()
                            .flex_col()
                            .children(headers),
                    ),
            )
    }

    /// The band under a track's header that lines up with its open automation lane.
    ///
    /// It exists to keep the two columns in step, and it carries the parameter's name because an
    /// empty band the height of a lane reads as something that failed to draw.
    fn automation_gutter(&mut self, height: Pixels, target: ParamTarget) -> gpui::AnyElement {
        let theme = self.theme.clone();
        let name = self
            .session
            .descriptor_for(target)
            .map(|descriptor| self.param_label(&descriptor.name))
            .unwrap_or_default();
        div()
            .flex()
            .items_start()
            .h(height)
            .px(px(10.0))
            .pt(px(3.0))
            .border_b_1()
            .border_color(theme.border_subtle)
            .bg(theme.surface_sunken)
            .text_xs()
            .text_color(theme.text_muted)
            .child(name)
            .into_any_element()
    }

    /// One track's header.
    fn track_header(
        &mut self,
        index: usize,
        track_id: TrackId,
        dragging: Option<TrackId>,
        has_solo: bool,
        selected: Option<TrackId>,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme.clone();
        // Asked before the track is borrowed: the answer is cached on `self` against the
        // document revision, and reading the cache needs the borrow the track would hold.
        let take_state = self.singer_take_badge(track_id);
        let singer_label = self.singer_voice_label(track_id);
        let sound = self.track_sound_label(track_id);
        let untuned = self.track_plays_untuned(track_id);
        let Some(track) = self.project().track(track_id) else {
            return div().into_any_element();
        };
        {
            {
                let id = track.id;
                let color = theme.track_color(track.color.0);
                let height = track.height;
                let dimmed = header_state::dimmed(has_solo, track.mixer.solo);
                let gain_db = track.mixer.gain_db;
                let pan = track.mixer.pan;
                let muted = track.mixer.mute;
                let soloed = track.mixer.solo;
                let name = track.name.clone();
                // What plays the track, by name, where the kind used to be: every melodic track
                // is an "Instrument", and that word never told anybody which piano it was. The
                // kind is not lost — it opens the tooltip — and a long name gives way to the
                // track's own name rather than pushing it out of the header.
                let sound_text = sound.text(self.language);
                let sound_tip = sound.tooltip(self.language);
                let sound_unset = sound.is_unset();
                let sound_label = |selector: String| {
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .min_w_0()
                        .max_w(relative(0.5))
                        .text_xs()
                        .text_color(if sound_unset {
                            theme.text_faint
                        } else {
                            theme.text_muted
                        })
                        .when(sound_unset, |label| label.italic())
                        .truncate()
                        .child(sound_text.clone())
                        .tooltip(crate::ui::tooltip::text_tip(sound_tip.clone()))
                };
                // The voice that sings this track, where one has been chosen — beside the kind
                // label, with the one fact about the take worth a glance: whether it is still
                // what the notes say. Behind is a badge and never a fallback; the take keeps
                // playing, and this is what says to sing it again.
                let voice = singer_label;
                let behind = take_state == auris_session::SingerTakeState::Behind;
                // The voice at work in the background. It outranks `behind` on the badge —
                // a take being re-sung is behind by definition, and "working on it" is the
                // truer word — and it is the on-screen sign the CPU is being spent, which
                // every costly thing switched on without a click owes the screen.
                let singing = self
                    .auto_sing
                    .as_ref()
                    .is_some_and(|auto| auto.track == track_id);
                let voice_status = crate::ui::singer_labels::header_key(singing, take_state)
                    .map(|key| self.t(key));
                let meter = self.track_meter(index);
                // Latched by the engine and only put out by asking, so a transient that went
                // over is still saying so long after the meter beside it has fallen back.
                let clipped = self.session.meters().track_clipped(index);
                // Only an audio track gets an arm button, because only an audio track has
                // anywhere for a take to land. An instrument track showing a disabled one would
                // be an invitation to a thing that cannot happen.
                let records = track.kind.as_audio().is_some();
                let armed = arm_latch(
                    self.session.track_arm(id).is_some(),
                    self.session.is_record_target(id, selected),
                );
                // No `Ready` state to match the arm's: monitoring is never inferred from a
                // selection, because it is a thing that costs and those are switched on by hand.
                let monitored = self.session.is_monitored(id);
                // What is arriving on the channels this track is armed to, and only while it is
                // armed and something is listening. The transport bar's meter is the *device* —
                // one number for the whole interface — which cannot tell a room where one
                // microphone is loud and another is silent from one where both are.
                let input = self.input_level_for(id);

                let is_selected = selected == Some(id);
                let is_dragging = dragging == Some(id);
                let stacked = height >= STACKED_TRACK_HEADER_FROM;

                if height < COMPACT_TRACK_HEADER_BELOW {
                    let status = header_state::Switches {
                        muted,
                        soloed,
                        armed: armed == Latch::On,
                        monitored,
                    }
                    .strip(|key| self.t(key));

                    return div()
                        .id(("track-header", index))
                        .debug_selector(move || format!("track-header-compact-{index}"))
                        .flex()
                        .relative()
                        .h(px(height))
                        .pl(px(6.0))
                        .pt(px(3.0))
                        .pb(RESIZE_BAND)
                        .pr(px(4.0))
                        .gap(px(6.0))
                        .overflow_hidden()
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .bg(if is_selected {
                            theme.accent_soft
                        } else {
                            theme.surface
                        })
                        .when(dimmed, |this| this.opacity(header_state::SOLO_DIM))
                        .when(is_dragging, |this| {
                            this.bg(theme.surface_raised).opacity(0.8)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.select_track(id);
                                if this.drag.is_none() {
                                    this.begin_drag(Drag::TrackReorder {
                                        track: id,
                                        pressed_at: Some(event.position),
                                    });
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            AurisApp::opens_menu(cx, move |this, at| {
                                this.select_track(id);
                                this.track_menu(at, id)
                            }),
                        )
                        .child(
                            div()
                                .w(px(4.0))
                                .h_full()
                                .rounded(Metrics::RADIUS_XS)
                                .bg(color),
                        )
                        .child(
                            div()
                                .id(("track-header-compact", index))
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(16.0))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(theme.text_faint)
                                        .child(format!("{}", index + 1)),
                                )
                                .child(
                                    div()
                                        .id(("track-name", index))
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(theme.text)
                                        .truncate()
                                        .child(name)
                                        .child(
                                            self.canvas
                                                .spots
                                                .spot(crate::ui::inline_edit::header_name_spot(id)),
                                        )
                                        .tooltip(self.tip(Key::MenuRename, ""))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, event: &MouseDownEvent, _, cx| {
                                                    if event.click_count < 2 {
                                                        return;
                                                    }
                                                    this.prompt_to_rename_track(id);
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                },
                                            ),
                                        ),
                                )
                                .child(sound_label(format!("track-sound-compact-{index}")))
                                .children(status.map(|strip| strip.text_color(theme.text))),
                        )
                        .children(input.map(|(level, input_clipped)| {
                            let db = gain_to_db(level);
                            div().w(px(4.0)).mr(px(2.0)).h_full().py(px(1.0)).child(
                                atelier::LevelMeter::db(db)
                                    .clipped(input_clipped)
                                    .thickness(px(4.0)),
                            )
                        }))
                        .child(div().w(px(7.0)).h_full().py(px(1.0)).child(channel_meter(
                            meter,
                            clipped,
                            Axis::Vertical,
                            px(7.0),
                        )))
                        .child(self.lane_resize_band(index, id, height, cx))
                        .into_any_element();
                }

                div()
                    .id(("track-header", index))
                    .flex()
                    // For the resize band at the bottom, which is laid over the header rather
                    // than in it: the row list and the canvas opposite agree on every height to
                    // the pixel, and a strip taking part in the layout would push them apart.
                    .relative()
                    .h(px(height))
                    .pl(px(6.0))
                    .pt(px(3.0))
                    // The resize band's own strip, kept clear of the controls rather than laid
                    // over them. The pan fader runs to the bottom of the header, and a band
                    // merely drawn on top of it is a band fighting a fader for the same four
                    // pixels — which the fader wins, because a press lands on both and its
                    // handler is the one that runs last.
                    .pb(RESIZE_BAND)
                    .pr(px(4.0))
                    .gap(px(6.0))
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .bg(if is_selected {
                        theme.accent_soft
                    } else {
                        theme.surface
                    })
                    .when(dimmed, |this| this.opacity(header_state::SOLO_DIM))
                    // A header in hand is lifted off the list, so the row that follows the pointer
                    // is the row the drop will land on rather than a guess about it.
                    .when(is_dragging, |this| {
                        this.bg(theme.surface_raised).opacity(0.8)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.select_track(id);
                            // The header is the *fallback* grab: a press that landed on a fader or
                            // a button inside it has already claimed the gesture, and this runs
                            // afterwards because a parent's handler bubbles last.
                            if this.drag.is_none() {
                                this.begin_drag(Drag::TrackReorder {
                                    track: id,
                                    pressed_at: Some(event.position),
                                });
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        AurisApp::opens_menu(cx, move |this, at| {
                            // Selecting first means the menu and the panels agree about what is
                            // being acted on, the way a right-click does everywhere else.
                            this.select_track(id);
                            this.track_menu(at, id)
                        }),
                    )
                    // A colour stripe is the fastest way to match a header to its clips.
                    .child(
                        div()
                            .w(px(4.0))
                            .h_full()
                            .rounded(Metrics::RADIUS_XS)
                            .bg(color),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    // A track number, as every DAW shows — it is what people
                                    // actually say out loud when pointing at a track.
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(16.0))
                                            .text_xs()
                                            .text_color(theme.text_faint)
                                            .child(format!("{}", index + 1)),
                                    )
                                    // Double-click to rename, which is what every list of named
                                    // things does. A name is the one thing about a track that is
                                    // written rather than chosen, and reaching a menu for it is a
                                    // step nobody takes twice — which is how a project ends up
                                    // with eight tracks called Audio 1.
                                    //
                                    // Propagation is only stopped on the second click. The first
                                    // still selects the track and arms the reorder drag through
                                    // the header behind this, because that is what one click on
                                    // a name has always meant.
                                    .child(
                                        div()
                                            .id(("track-name", index))
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(theme.text)
                                            .truncate()
                                            .child(name)
                                            .child(
                                                self.canvas.spots.spot(
                                                    crate::ui::inline_edit::header_name_spot(id),
                                                ),
                                            )
                                            .tooltip(self.tip(Key::MenuRename, ""))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this, event: &MouseDownEvent, _, cx| {
                                                        if event.click_count < 2 {
                                                            return;
                                                        }
                                                        this.prompt_to_rename_track(id);
                                                        cx.stop_propagation();
                                                        cx.notify();
                                                    },
                                                ),
                                            ),
                                    )
                                    // A singer with a voice names it on the badge below, which
                                    // also carries the take's state; one name is enough.
                                    .when(voice.is_none(), |this| {
                                        this.child(sound_label(format!("track-sound-{index}")))
                                    })
                                    // A plugin that cannot follow the tuning says so for as long
                                    // as it cannot: the notes play, a little out of tune, and
                                    // nothing else on screen would show why.
                                    .when(untuned, |this| {
                                        this.child(
                                            div()
                                                .id(("untuned-badge", index))
                                                .debug_selector(move || {
                                                    format!("untuned-badge-{index}")
                                                })
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(theme.record)
                                                .child(self.t(Key::TrackUntunedBadge))
                                                .tooltip(crate::ui::tooltip::text_tip(
                                                    self.t(Key::TrackUntunedTip).to_string(),
                                                )),
                                        )
                                    })
                                    .when_some(voice, |this, voice| {
                                        let label_tip =
                                            crate::ui::tooltip::text_tip(match voice_status {
                                                Some(status) => format!("{voice} · {status}"),
                                                None => voice.clone(),
                                            });
                                        this.child(
                                            div()
                                                .id(("voice-badge", index))
                                                .debug_selector(move || {
                                                    format!("voice-badge-{index}")
                                                })
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .max_w(px(120.0))
                                                .truncate()
                                                .tooltip(label_tip)
                                                .text_color(if singing {
                                                    theme.accent_text
                                                } else if behind {
                                                    theme.record
                                                } else {
                                                    theme.text_faint
                                                })
                                                // The mark goes *before* the name: the label
                                                // truncates from the right, and a warning that
                                                // only long names hide is no warning at all.
                                                .when(singing, |badge| {
                                                    badge.child(
                                                        crate::ui::widgets::activity_indicator(
                                                            "track-synthesis-activity",
                                                            theme.accent_text,
                                                        ),
                                                    )
                                                })
                                                .child(div().min_w_0().truncate().child(
                                                    match (singing, behind) {
                                                        (true, _) => format!("♪ {voice}"),
                                                        (false, true) => format!("! ♪ {voice}"),
                                                        (false, false) => format!("♪ {voice}"),
                                                    },
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    // Each of these says what it is in one letter, which is what
                                    // every console does and is fine for the two everybody knows.
                                    // The other two are not: an unlabelled square that arms a
                                    // microphone and one that opens a monitor are worth naming
                                    // out loud, and once two of the four carry a card all four
                                    // should.
                                    .child(
                                        div().w(px(24.0)).child(
                                            button(
                                                ("mute", index),
                                                self.t(Key::MuteInitial),
                                                ButtonStyle::Normal,
                                                muted,
                                                theme.mute,
                                                &theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_mute(id);
                                                    cx.notify();
                                                }),
                                            )
                                            .tooltip(
                                                self.tip(Key::CmdToggleTrackMute, "track.mute"),
                                            ),
                                        ),
                                    )
                                    .child(
                                        div().w(px(24.0)).child(
                                            button(
                                                ("solo", index),
                                                self.t(Key::SoloInitial),
                                                ButtonStyle::Normal,
                                                soloed,
                                                theme.solo,
                                                &theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_solo(id);
                                                    cx.notify();
                                                }),
                                            )
                                            .tooltip(
                                                self.tip(Key::CmdToggleTrackSolo, "track.solo"),
                                            ),
                                        ),
                                    )
                                    .when(records, |this| {
                                        this.child(
                                            div().w(px(24.0)).child(
                                                button(
                                                    ("arm", index),
                                                    self.t(Key::RecordInitial),
                                                    ButtonStyle::Normal,
                                                    armed,
                                                    theme.record,
                                                    &theme,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.toggle_arm(id);
                                                        cx.notify();
                                                    }),
                                                )
                                                .tooltip(self.tip(Key::ArmTrack, "")),
                                            ),
                                        )
                                        // Beside the arm because they are the two halves of the
                                        // same device: one keeps what comes in, the other only
                                        // lets it be heard. In the accent rather than in red,
                                        // because listening is not recording and a row of two
                                        // red buttons would say it was.
                                        .child(
                                            div().w(px(24.0)).child(
                                                button(
                                                    ("monitor", index),
                                                    self.t(Key::MonitorInitial),
                                                    ButtonStyle::Normal,
                                                    monitored,
                                                    theme.accent,
                                                    &theme,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.toggle_monitoring(id, cx);
                                                        cx.notify();
                                                    }),
                                                )
                                                .tooltip(self.tip(
                                                    Key::CmdToggleMonitoring,
                                                    "transport.monitor",
                                                )),
                                            ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.gain_control(id, gain_db, stacked, cx)),
                                    )
                                    // Sharing the row, the two drop their captions — the value
                                    // says which is which, and the tooltip names it — so that
                                    // neither reading is cut down to its unit.
                                    .when(!stacked, |row| {
                                        row.child(
                                            div()
                                                .w(px(44.0))
                                                .flex_shrink_0()
                                                .child(self.pan_control(id, pan, false, cx)),
                                        )
                                    }),
                            )
                            .when(stacked, |column| {
                                column.child(self.pan_control(id, pan, true, cx))
                            }),
                    )
                    // The input, left of what the track puts out, which is the order the signal
                    // travels in — narrower, and set a little apart, so it reads as a different
                    // thing at a glance rather than as one side of the stereo pair beside it.
                    .children(input.map(|(level, input_clipped)| {
                        let db = gain_to_db(level);
                        div().w(px(4.0)).mr(px(2.0)).h_full().py(px(1.0)).child(
                            atelier::LevelMeter::db(db)
                                .clipped(input_clipped)
                                .thickness(px(4.0)),
                        )
                    }))
                    .child(div().w(px(7.0)).h_full().py(px(1.0)).child(channel_meter(
                        meter,
                        clipped,
                        Axis::Vertical,
                        px(7.0),
                    )))
                    // Last, so it paints over the fader it overlaps and so a press on it is the
                    // press that lands. The header's own handler runs afterwards — a parent's
                    // bubbles last — and finds the drag already claimed.
                    .child(self.lane_resize_band(index, id, height, cx))
                    .into_any_element()
            }
        }
    }

    /// The strip along the bottom of a header that drags its lane taller or shorter.
    ///
    /// Invisible until the pointer is on it, which is the same bargain the panel dividers strike:
    /// a line drawn under every header would be a second border under the one already there, and
    /// the cursor changing is what says the edge can be taken hold of.
    ///
    /// `block_mouse_except_scroll` is what makes it *the* thing a press in that strip lands on.
    /// The strip is the header's own padding, so the header's hitbox covers it too, and without
    /// this a press reached both: the band would begin a resize and the header would begin a
    /// reorder over the top of it. Scroll is deliberately allowed through so Ctrl-wheel works
    /// anywhere in the track list, including on this narrow edge.
    ///
    /// Nothing selects the track on the way past, and that is deliberate: taking hold of an edge
    /// to resize it is not a request to change what the inspector is showing.
    fn lane_resize_band(
        &self,
        index: usize,
        track: TrackId,
        height: f32,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement + use<> {
        let accent = self.theme.accent;
        div()
            .id(("track-height", index))
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(RESIZE_BAND)
            .block_mouse_except_scroll()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .hover(|this| this.bg(crate::theme::Theme::translucent(accent, 0.35)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.begin_drag(Drag::ResizeTrack {
                        track,
                        start_y: event.position.y,
                        start_height: height,
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// The blank strip above the track headers.
    ///
    /// Tracks are added from the arrangement's context menu. Keeping the strip itself preserves
    /// alignment with the ruler and any open automation strips opposite it.
    fn track_header_toolbar(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement + use<> {
        let theme = self.theme.clone();
        div()
            // Matches the ruler and whichever strips are showing opposite. See the method.
            .h(self.panels.lanes.header_height())
            .flex_shrink_0()
            .rounded_tl(atelier::Theme::concentric(
                theme.atelier.shape.radius_md,
                px(1.0),
            ))
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.atelier.colors.separator)
            .on_mouse_down(
                MouseButton::Right,
                AurisApp::opens_menu(cx, |this, at| this.arrangement_menu(at)),
            )
    }

    fn gain_control(
        &self,
        track: TrackId,
        gain_db: f32,
        labelled: bool,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement + use<> {
        self.fader(
            ("gain", track.0 as usize),
            if labelled { self.t(Key::Volume) } else { "" },
            ParamTarget::TrackGain(track),
            gain_db,
            cx,
        )
    }

    fn pan_control(
        &self,
        track: TrackId,
        pan: f32,
        labelled: bool,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement + use<> {
        self.fader(
            ("pan", track.0 as usize),
            if labelled { self.t(Key::Pan) } else { "" },
            ParamTarget::TrackPan(track),
            pan,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions;
    use crate::harness::{choose, open, paint, right_press, with_a_clip};
    use crate::ui::context_menu::MenuCommand;
    use auris_session::session::MIN_TRACK_HEIGHT;

    #[gpui::test]
    fn a_singer_badge_can_render_with_current_behind_and_running_feedback(
        cx: &mut gpui::TestAppContext,
    ) {
        let path = crate::ui::singer::voicevox_test_file();
        let (app, cx, track, _) = crate::harness::with_a_singer_clip(cx);
        let badge_selector = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session.set_singer_voice(track, Some(&path)).unwrap();
            this.select_track(track);
            let index = this
                .project()
                .tracks
                .iter()
                .position(|candidate| candidate.id == track)
                .unwrap();
            format!("voice-badge-{index}")
        });
        // gpui's selector API retains a static string; one short name lives for this test run.
        let badge_selector: &'static str = badge_selector.leak();
        for (state, running) in [
            (auris_session::SingerTakeState::Current, false),
            (auris_session::SingerTakeState::Behind, false),
            (auris_session::SingerTakeState::Behind, true),
        ] {
            app.update(cx, |this, _| {
                // The header consumes this revision-keyed result; no inference is needed to
                // exercise the three presentations of an otherwise identical singer.
                let revision = this.session.revision();
                this.sung_badges_revision = revision;
                this.sung_badges.insert(track, state);
                this.auto_sing = running.then(|| crate::app::AutoSing {
                    track,
                    fingerprint: 0,
                    cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    checked: revision,
                });
            });
            crate::harness::paint(&app, cx);
            assert!(
                cx.debug_bounds(badge_selector).is_some(),
                "the voice and state are drawn together"
            );
            assert_eq!(
                cx.debug_bounds("track-synthesis-activity").is_some(),
                running
            );
        }
        app.update(cx, |this, _| this.auto_sing = None);
        std::fs::remove_file(path).unwrap();
    }

    #[gpui::test]
    fn header_switches_follow_track_selection_without_resetting_the_current_clip(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx, first, first_clip) = with_a_clip(cx);
        let (other, second) = app.update(cx, |this, _| {
            let other = this.session.add_default_instrument_track("Other").unwrap();
            let second = this
                .session
                .add_midi_clip(other, "Other clip", Ticks::ZERO, Ticks::QUARTER)
                .unwrap();
            this.select_track(first);
            (other, second)
        });
        paint(&app, cx);
        let press = |name: &'static str, track, cx: &mut gpui::VisualTestContext| {
            let index = app.read_with(cx, |this, _| {
                this.project()
                    .tracks
                    .iter()
                    .position(|row| row.id == track)
                    .unwrap()
            });
            let selector = gpui::ElementId::from((name, index)).to_string();
            crate::harness::click(Box::leak(selector.into_boxed_str()), cx);
        };
        press("mute", other, cx);
        app.read_with(cx, |this, _| {
            assert!(this.project().track(other).unwrap().mixer.mute);
            assert_eq!(this.selected_track, Some(other));
            assert_eq!(this.selected_clip, Some(second));
        });
        app.update(cx, |this, _| {
            this.select_track(first);
            this.select_clips([first_clip, second].into_iter().collect(), Some(first_clip));
        });
        paint(&app, cx);
        press("solo", first, cx);
        app.read_with(cx, |this, _| {
            assert!(this.project().track(first).unwrap().mixer.solo);
            assert_eq!(this.selected_clip, Some(first_clip));
            assert!(this.selected_clips.contains(&second));
        });
    }

    #[gpui::test]
    fn a_track_header_names_what_plays_it_rather_than_its_kind(cx: &mut gpui::TestAppContext) {
        let (app, cx, track, _clip) = with_a_clip(cx);
        let (empty_sampler, singer, bus) = app.update(cx, |this, _| {
            this.language = auris_i18n::Language::Japanese;
            let sampler = this
                .session
                .add_instrument_track("Piano", SAMPLER_ID)
                .unwrap();
            let singer = this.session.add_singer_track("Vocal");
            let bus = this.session.add_bus_track("Bus");
            (sampler, singer, bus)
        });
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let instrument = this
                .project()
                .track(track)
                .and_then(|track| track.kind.as_instrument())
                .unwrap()
                .instrument_id
                .clone();
            let label = this.track_sound_label(track);
            assert_eq!(
                label.text(this.language),
                this.instrument_label(track, &instrument),
                "a built-in instrument is named, not called an instrument"
            );
            assert_ne!(label.text(this.language), "ソフト音源");
            assert!(label.tooltip(this.language).starts_with("ソフト音源 · "));

            let empty = this.track_sound_label(empty_sampler);
            assert!(empty.is_unset());
            assert_eq!(empty.text(this.language), "音源なし");

            let voiceless = this.track_sound_label(singer);
            assert!(voiceless.is_unset());
            assert_eq!(voiceless.text(this.language), "声なし");
            assert_eq!(voiceless.tooltip(this.language), "シンガー · 声なし");

            assert_eq!(this.track_sound_label(bus).text(this.language), "バス");
        });
        assert!(cx.debug_bounds("track-sound-0").is_some());
    }

    #[gpui::test]
    fn a_right_press_on_the_empty_track_list_can_create_a_track(cx: &mut gpui::TestAppContext) {
        let (app, cx, _track, _clip) = with_a_clip(cx);
        let empty = app.read_with(cx, |this, _| {
            let lanes = this
                .canvas
                .lanes
                .get()
                .expect("the clip lanes were painted");
            // The header list sits immediately left of, and has the same vertical span as, the
            // lane canvas. The fixture has one row at the top, so its bottom is empty. That is
            // the important half of this test: a press on the row already has a track menu.
            gpui::point(
                lanes.origin.x - this.panels.header_width / 2.0,
                lanes.origin.y + lanes.size.height - px(8.0),
            )
        });
        let before = app.read_with(cx, |this, _| this.project().tracks.len());

        right_press(cx, empty);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.menu.as_ref().expect("the creation menu opened").title,
                this.t(Key::MenuArrangement)
            );
        });
        choose(&app, cx, &MenuCommand::NewAudioTrack);

        app.read_with(cx, |this, _| {
            let tracks = &this.project().tracks;
            assert_eq!(tracks.len(), before + 1);
            assert!(
                tracks
                    .last()
                    .is_some_and(|track| track.kind.as_audio().is_some())
            );
        });
    }

    #[test]
    fn the_resize_strip_leaves_a_header_worth_pressing() {
        // The strip is the header's bottom padding, so it comes out of the shortest lane there
        // can be. At a third of that the header would be more grab handle than track identity.
        assert!(
            f32::from(RESIZE_BAND) * 3.0 < MIN_TRACK_HEIGHT,
            "a {RESIZE_BAND:?} strip is most of a {MIN_TRACK_HEIGHT} pixel lane"
        );
        // And it is worth pressing itself: a strip thinner than a couple of pixels is a target
        // the pointer has to be aimed at rather than moved towards.
        assert!(RESIZE_BAND >= px(3.0));
    }

    #[gpui::test]
    fn control_wheel_over_the_track_list_resizes_every_lane_and_undo_restores_them(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            for index in 0..20 {
                this.session.add_audio_track(format!("Track {index}"));
            }
        });
        paint(&app, cx);
        let at = app.read_with(cx, |this, _| {
            let lanes = this
                .canvas
                .lanes
                .get()
                .expect("the clip lanes were painted");
            gpui::point(
                lanes.origin.x - this.panels.header_width / 2.0,
                lanes.origin.y + px(12.0),
            )
        });
        assert!(
            cx.debug_bounds("track-height-control").is_none(),
            "the old toolbar slider is no longer present"
        );
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-120.0))),
            modifiers: gpui::Modifiers {
                control: true,
                ..gpui::Modifiers::none()
            },
            ..Default::default()
        });
        app.read_with(cx, |this, _| {
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .all(|track| track.height < 72.0)
            );
        });

        cx.dispatch_action(actions::Undo);
        app.read_with(cx, |this, _| {
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .all(|track| track.height == 72.0)
            );
        });

        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(120.0))),
            modifiers: gpui::Modifiers {
                control: true,
                ..gpui::Modifiers::none()
            },
            ..Default::default()
        });
        app.read_with(cx, |this, _| {
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .all(|track| track.height > 72.0)
            );
        });
    }

    #[gpui::test]
    fn plain_wheel_over_the_track_list_scrolls_without_resizing(cx: &mut gpui::TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            for index in 0..20 {
                this.session.add_audio_track(format!("Track {index}"));
            }
        });
        paint(&app, cx);
        let at = app.read_with(cx, |this, _| {
            let lanes = this
                .canvas
                .lanes
                .get()
                .expect("the clip lanes were painted");
            gpui::point(
                lanes.origin.x - this.panels.header_width / 2.0,
                lanes.origin.y + px(12.0),
            )
        });

        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-120.0))),
            ..Default::default()
        });

        app.read_with(cx, |this, _| {
            assert!(this.lane_scroll > px(0.0), "the list moved down");
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .all(|track| track.height == 72.0),
                "plain wheel input did not change track height"
            );
        });
    }

    #[gpui::test]
    fn the_track_height_command_compacts_the_list_without_a_pointer(cx: &mut gpui::TestAppContext) {
        let (app, cx, track, _) = with_a_clip(cx);
        let before = app.read_with(cx, |this, _| {
            this.project()
                .track(track)
                .expect("the track exists")
                .height
        });

        cx.dispatch_action(actions::DecreaseTrackHeight);

        app.read_with(cx, |this, _| {
            assert!(
                this.project()
                    .track(track)
                    .expect("the track exists")
                    .height
                    < before,
                "the View command is a keyboard-accessible path to the same control"
            );
        });
    }

    #[gpui::test]
    fn a_short_track_header_switches_to_one_line_content(cx: &mut gpui::TestAppContext) {
        let (app, cx) = open(cx);
        let track = app.update(cx, |this, cx| {
            let track = this.project().tracks[0].id;
            this.session
                .set_track_height(track, MIN_TRACK_HEIGHT)
                .unwrap();
            cx.notify();
            track
        });
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.project()
                    .track(track)
                    .expect("the track exists")
                    .height,
                MIN_TRACK_HEIGHT
            );
        });

        paint(&app, cx);

        assert!(
            cx.debug_bounds("track-header-compact-0").is_some(),
            "the shortest lane keeps a one-line track identity"
        );
    }

    #[test]
    fn the_arm_button_shows_where_a_take_would_land_as_well_as_what_was_armed() {
        // Nothing armed and this track selected: its button is the one that says Record would
        // come here, and it says it without claiming anybody pressed it.
        assert_eq!(arm_latch(false, true), Latch::Ready);
        // Armed by hand: filled, and filled whether or not the eye is on it — which is the case
        // the arm button exists for, and the case a user would otherwise have no way of seeing.
        assert_eq!(arm_latch(true, false), Latch::On);
        assert_eq!(arm_latch(true, true), Latch::On);
        // And nothing at all when there is nowhere for a take to go.
        assert_eq!(arm_latch(false, false), Latch::Off);
    }
}
