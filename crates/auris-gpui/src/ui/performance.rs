//! The dials on any clip's performance: a non-destructive transform stack.
//!
//! The section sits under the part dials in the inspector and is offered for *every* MIDI clip,
//! because the stack is not the composer's: a phrase played by hand takes a humanise or a swing
//! exactly as a written one does. Everything here that decides something is a free function over
//! a `&[NoteTransform]`, for the reason given in [`crate::ui::context_menu`]; the `impl AurisApp`
//! block draws the rows and hangs the gestures off them.
//!
//! The panel is deliberately narrower than the model. A stack can hold any transforms in any
//! order — the session and a file both honour that — but the panel offers one of each, kept in
//! the order that reads musically: swing before humanise, so the swing still finds its offbeats
//! on the grid before the wander moves them off it.

pub use super::performance_dials::*;
use auris_i18n::Key;
#[cfg(test)]
use auris_session::live_agent::performance::ShapeParts;
use auris_session::prelude::*;

use gpui::{AnyElement, IntoElement, MouseDownEvent, Pixels, Point, div, prelude::*};

use crate::app::{AurisApp, Drag};
use crate::ui::context_menu::{ContextMenu, MenuCommand, subdivision_key};
use crate::ui::widgets::{
    ButtonStyle, SLIDER_PERCENT_STEP, SliderFill, SliderKeyboardEvent, button, disclosure,
    value_slider,
};

fn perform_keyboard_step(dial: PerformDial) -> f32 {
    match dial {
        PerformDial::Swing => 1.0 / f32::from(SWING_MAX - SWING_MIN),
        _ => SLIDER_PERCENT_STEP,
    }
}

impl AurisApp {
    pub(crate) fn performance_slider(
        &self,
        clip: ClipId,
        dial: PerformDial,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let fraction = dial_fraction(stack, dial);
        value_slider(
            ("perform-dial", dial_element_key(dial)),
            self.t(dial.label()),
            dial_text(stack, dial, self.t(Key::PartStraight)),
            fraction,
            self.theme.accent,
            if matches!(
                dial,
                PerformDial::BeatAccent | PerformDial::PerformanceDelay
            ) {
                SliderFill::FromCentre
            } else {
                SliderFill::FromStart
            },
            perform_keyboard_step(dial),
            &self.theme,
            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                this.begin_drag(Drag::PerformDial {
                    clip,
                    dial,
                    start_fraction: fraction,
                    start_x: event.position.x,
                })
            }),
            cx.listener(move |this, event: &SliderKeyboardEvent, _, cx| {
                this.set_perform_dial(clip, dial, event.fraction);
                cx.notify();
            }),
        )
        .debug_selector(move || format!("perform-dial-{}", dial_element_key(dial)))
        .into_any_element()
    }
    /// The order a chord stroke sounds its pitches in.
    pub(crate) fn stroke_direction_row(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        self.picker_row(
            "perform-stroke-direction",
            Key::PerformDirection,
            self.t(direction_label(stroke_direction(stack))).to_string(),
            Self::opens_menu(cx, move |this, at| this.perform_stroke_menu(at, clip)),
        )
        .into_any_element()
    }

    pub(crate) fn ghost_detail_rows(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> Vec<AnyElement> {
        if !crate::ui::performance::offers_stage(
            self.clip_preset_family(clip),
            stack,
            auris_session::live_agent::performance::ResetStage::Ghost,
        ) {
            return Vec::new();
        }
        let theme = &self.theme;
        let mut rows = vec![
            disclosure(
                "perform-ghost-details",
                self.t(Key::PerformGhostSettings),
                self.performance_details[0],
                theme,
                cx.listener(|this, _, _, cx| {
                    this.performance_details[0] = !this.performance_details[0];
                    cx.notify();
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        ];
        if !self.performance_details[0] {
            return rows;
        }
        let settings = ghost_settings(stack, clip.0);
        for dial in [
            PerformDial::GhostDensity,
            PerformDial::GhostLength,
            PerformDial::GhostVariation,
        ] {
            let fraction = dial_fraction(stack, dial);
            rows.push(
                value_slider(
                    ("perform-dial", dial_element_key(dial)),
                    self.t(dial.label()),
                    dial_text(stack, dial, self.t(Key::PartStraight)),
                    fraction,
                    theme.accent,
                    SliderFill::FromStart,
                    perform_keyboard_step(dial),
                    theme,
                    cx.listener(move |this, event: &MouseDownEvent, _, _| {
                        this.begin_drag(Drag::PerformDial {
                            clip,
                            dial,
                            start_fraction: fraction,
                            start_x: event.position.x,
                        })
                    }),
                    cx.listener(move |this, event: &SliderKeyboardEvent, _, cx| {
                        this.set_perform_dial(clip, dial, event.fraction);
                        cx.notify();
                    }),
                )
                .debug_selector(move || format!("perform-dial-{}", dial_element_key(dial)))
                .into_any_element(),
            );
        }
        rows.push(
            self.picker_row(
                "perform-ghost-pattern",
                Key::PerformGhostPattern,
                self.t(ghost_pattern_key(settings.pattern)).to_string(),
                Self::opens_menu(cx, move |this, at| {
                    let settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformGhostPattern));
                    for pattern in GHOST_PATTERNS {
                        menu = menu.toggle(
                            this.t(ghost_pattern_key(pattern)),
                            MenuCommand::SetGhostSettings {
                                clip,
                                settings: GhostNotes {
                                    pattern,
                                    ..settings.clone()
                                },
                            },
                            pattern == settings.pattern,
                        );
                    }
                    menu
                }),
            )
            .into_any_element(),
        );
        rows.push(
            self.picker_row(
                "perform-ghost-target",
                Key::PerformGhostTarget,
                settings.target_pitch.map_or_else(
                    || self.t(Key::PerformGhostChord).to_string(),
                    |pitch| format!("MIDI {pitch}"),
                ),
                Self::opens_menu(cx, move |this, at| {
                    let settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformGhostTarget)).toggle(
                        this.t(Key::PerformGhostChord),
                        MenuCommand::SetGhostSettings {
                            clip,
                            settings: GhostNotes {
                                target_pitch: None,
                                ..settings.clone()
                            },
                        },
                        settings.target_pitch.is_none(),
                    );
                    for pitch in ghost_pitches(this.session.midi_clip(clip)) {
                        menu = menu.toggle(
                            format!("MIDI {pitch}"),
                            MenuCommand::SetGhostSettings {
                                clip,
                                settings: GhostNotes {
                                    target_pitch: Some(pitch),
                                    ..settings.clone()
                                },
                            },
                            settings.target_pitch == Some(pitch),
                        );
                    }
                    menu
                }),
            )
            .into_any_element(),
        );
        rows.push(
            button(
                "perform-ghost-rests",
                self.t(Key::PerformGhostRests),
                ButtonStyle::Ghost,
                settings.preserve_rests,
                theme.accent_soft,
                theme,
                cx.listener(move |this, _, _, cx| {
                    let mut settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    settings.preserve_rests = !settings.preserve_rests;
                    this.run_menu_command(MenuCommand::SetGhostSettings { clip, settings }, cx);
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        );
        rows
    }

    /// The selected clip's performance section, or nothing when no MIDI clip is selected.
    ///
    /// Built on the same ordered chain-slot and inline-disclosure pattern as track effects so
    /// score processors can be added, bypassed, reordered, and edited in place.
    pub(crate) fn perform_rows(&mut self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let Some(clip) = self.selected_clip else {
            return Vec::new();
        };
        let Ok(slots) = self.session.clip_performance_slots(clip) else {
            return Vec::new();
        };
        let slots = slots.to_vec();
        let active_stack: Vec<NoteTransform> = slots
            .iter()
            .filter(|slot| slot.enabled)
            .map(|slot| slot.transform.clone())
            .collect();
        let theme = self.theme.clone();

        let mut rows: Vec<AnyElement> = vec![self.perform_preset_row(clip, &active_stack, cx)];

        for slot in &slots {
            let slot_id = slot.id;
            let enabled = slot.enabled;
            let name = self.performance_slot_label(slot);
            let menu_name = name.clone();
            let menu_name_btn = name.clone();
            let slot_key = ((clip.0 as usize) << 16) ^ (slot_id.0 as usize);
            let expanded = self.expanded_performance_slots.contains(&(clip, slot_id));
            let kind = slot.kind();
            let inline_body = if expanded {
                kind.map(|kind| {
                    let descriptors = slot.param_descriptors();
                    self.performance_param_controls(clip, slot_id, kind, &descriptors, cx)
                })
            } else {
                None
            };

            let header = div()
                .debug_selector(move || format!("perf-slot-row-{}", slot_id.0))
                .flex()
                .flex_shrink_0()
                .min_w_0()
                .items_center()
                .gap_1()
                .h(crate::theme::Metrics::CONTROL_HEIGHT)
                .px_1()
                .rounded(crate::theme::Metrics::RADIUS_SM)
                .cursor_pointer()
                .when(expanded, |this| {
                    this.bg(theme.surface_sunken)
                        .border_1()
                        .border_color(theme.accent)
                })
                .when(self.dragging_performance(clip, slot_id), |this| {
                    this.bg(theme.surface_raised).opacity(0.8)
                })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        if this.drag.is_none() {
                            this.begin_drag(Drag::PerformanceReorder {
                                clip,
                                slot: slot_id,
                                moved: false,
                            });
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, _: &gpui::MouseMoveEvent, _, cx| {
                    this.drag_performance_onto(clip, Some(slot_id), cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let menu = this.performance_slot_menu(
                            event.position,
                            clip,
                            slot_id,
                            menu_name.clone(),
                        );
                        this.open_menu(menu);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id(("perf-expand", slot_key))
                        .debug_selector(move || format!("perf-expand-{}", slot_id.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(gpui::px(18.0))
                        .h(gpui::px(18.0))
                        .rounded(crate::theme::Metrics::RADIUS_SM)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_raised))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_performance_slot_expanded(clip, slot_id);
                            cx.notify();
                        }))
                        .child(crate::ui::icons::icon(
                            if expanded {
                                crate::ui::icons::Icon::ChevronDown
                            } else {
                                crate::ui::icons::Icon::ChevronRight
                            },
                            gpui::px(12.0),
                            theme.text_muted,
                        )),
                )
                .child(
                    button(
                        ("perf-enabled", slot_key),
                        self.t(if enabled { Key::ValueOn } else { Key::ValueOff }),
                        ButtonStyle::Ghost,
                        enabled,
                        theme.accent_soft,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_performance_slot(clip, slot_id);
                            cx.notify();
                        }),
                    )
                    .flex_shrink_0()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .tooltip(self.tip(
                        if enabled {
                            Key::MenuEnabled
                        } else {
                            Key::PluginBypassed
                        },
                        "",
                    )),
                )
                .child(
                    div()
                        .id(("perf-name", slot_key))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .child(name.clone())
                        .tooltip(crate::ui::tooltip::text_tip(
                            kind.map(|kind| self.performance_kind_description(kind).to_string())
                                .unwrap_or(name),
                        )),
                )
                .child(
                    div()
                        .id(("perf-menu", slot_key))
                        .debug_selector(move || format!("perf-menu-{}", slot_id.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(gpui::px(20.0))
                        .h(gpui::px(20.0))
                        .rounded(crate::theme::Metrics::RADIUS_SM)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_raised))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(Self::opens_menu(cx, move |this, at| {
                            this.performance_slot_menu(at, clip, slot_id, menu_name_btn.clone())
                        }))
                        .child(crate::ui::icons::icon(
                            crate::ui::icons::Icon::More,
                            gpui::px(12.0),
                            theme.text_muted,
                        )),
                );

            let mut slot_box = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .min_w_0()
                .gap_1()
                .child(header);
            if expanded && kind.is_none() {
                for label in super::performance_slots::drum_contents(self.language(), slot) {
                    slot_box =
                        slot_box.child(div().pl_2().text_xs().whitespace_normal().child(label));
                }
            }
            if let Some(body) = inline_body {
                slot_box = slot_box.child(
                    div()
                        .pl_2()
                        .pb_1()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .min_w_0()
                        .gap_1()
                        .children(body),
                );
            }
            rows.push(slot_box.into_any_element());
        }

        // Empty trailing slot mirroring the effect chain's "+ Effect" row, also serving as the
        // drop target for moving a slot to the end of the chain.
        rows.push(
            div()
                .debug_selector(|| "inspector-performance-add".into())
                .on_mouse_move(cx.listener(move |this, _: &gpui::MouseMoveEvent, _, cx| {
                    this.drag_performance_onto(clip, None, cx);
                }))
                .child(
                    crate::ui::widgets::icon_label(
                        ("perf-empty", clip.0 as usize),
                        crate::ui::icons::Icon::Plus,
                        self.t(Key::PerformHeading),
                        &theme,
                        Self::opens_menu(cx, move |this, at| {
                            this.performance_picker_menu(at, clip)
                        }),
                    )
                    .tooltip(self.t(Key::PerformAddTip)),
                )
                .into_any_element(),
        );

        if !slots.is_empty() {
            rows.push(
                div()
                    .flex()
                    .child(
                        div().flex_1().child(
                            button(
                                "perform-freeze",
                                self.t(Key::PerformFreeze),
                                ButtonStyle::Normal,
                                false,
                                theme.accent,
                                &theme,
                                cx.listener(move |this, _, _, cx| {
                                    let _ = this.session.freeze_clip_transforms(clip);
                                    cx.notify();
                                }),
                            )
                            .tooltip(self.tip(Key::PerformFreezeTip, "")),
                        ),
                    )
                    .into_any_element(),
            );
        }

        rows
    }

    /// The two grids a swing can delay.
    ///
    /// Straight ones only: the transform leaves a triplet grid untouched, and a menu must not
    /// offer a position that does nothing.
    pub(crate) fn perform_swing_grid_menu(
        &self,
        anchor: Point<Pixels>,
        clip: ClipId,
    ) -> ContextMenu {
        let current = self
            .session
            .clip_transforms(clip)
            .map(|stack| swing_grid(&stack))
            .unwrap_or(DEFAULT_SWING_GRID);
        let mut menu = ContextMenu::new(anchor, self.t(Key::PartSubdivision));
        for subdivision in [Subdivision::Eighth, Subdivision::Sixteenth] {
            menu = menu.toggle(
                self.t(subdivision_key(subdivision)),
                MenuCommand::SetPerformSwingGrid { clip, subdivision },
                current == subdivision,
            );
        }
        menu
    }

    /// Moves one performance dial.
    ///
    /// A move too small to change the stored stack writes nothing at all, for the reason
    /// [`Self::set_dial`] gives — and the session's own no-change check backs it up.
    pub(crate) fn set_perform_dial(&mut self, clip: ClipId, dial: PerformDial, fraction: f32) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let next = adjusted_stack(&stack, dial, fraction, clip, self.clip_preset_family(clip));
        let _ = self.session.edit_active_transforms(clip, next);
    }

    /// Applies a performance dial drag, measured in pixels from where it began.
    pub(crate) fn drag_perform_dial(
        &mut self,
        clip: ClipId,
        dial: PerformDial,
        start_fraction: f32,
        delta: f32,
    ) {
        self.set_perform_dial(
            clip,
            dial,
            crate::ui::widgets::dragged(start_fraction, delta),
        );
    }

    /// Points the selected clip's swing at a different grid.
    pub(crate) fn set_perform_swing_grid(&mut self, clip: ClipId, subdivision: Subdivision) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let next = with_swing_grid(&stack, subdivision);
        let _ = self.session.edit_active_transforms(clip, next);
    }

    fn perform_stroke_menu(&self, anchor: Point<Pixels>, clip: ClipId) -> ContextMenu {
        let current = self
            .session
            .clip_transforms(clip)
            .map(|stack| stroke_direction(&stack))
            .unwrap_or(StrokeDirection::LowToHigh);
        let mut menu = ContextMenu::new(anchor, self.t(Key::PerformDirection));
        for direction in [
            StrokeDirection::LowToHigh,
            StrokeDirection::HighToLow,
            StrokeDirection::Alternate,
        ] {
            menu = menu.toggle(
                self.t(direction_label(direction)),
                MenuCommand::SetPerformStrokeDirection { clip, direction },
                current == direction,
            );
        }
        menu
    }

    /// Updates a stroke's direction without changing its spread or any other stage.
    pub(crate) fn set_perform_stroke_direction(
        &mut self,
        clip: ClipId,
        direction: StrokeDirection,
    ) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let next = with_direction(&stack, direction);
        let _ = self.session.edit_active_transforms(clip, next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instrument_is_offered_its_own_techniques_and_keeps_any_already_on_it() {
        let empty: &[NoteTransform] = &[];
        assert!(!offers_dial(
            PresetFamily::Keys,
            empty,
            PerformDial::Pitch(crate::ui::pitch_performance::PitchDial::Vibrato)
        ));
        assert!(offers_dial(PresetFamily::Keys, empty, PerformDial::Legato));
        assert!(offers_dial(
            PresetFamily::Guitar,
            empty,
            PerformDial::Legato
        ));
        assert!(!offers_dial(
            PresetFamily::Drums,
            empty,
            PerformDial::Legato
        ));
        assert!(offers_dial(
            PresetFamily::Guitar,
            empty,
            PerformDial::GhostLevel
        ));
        assert!(!offers_dial(PresetFamily::Drums, empty, PerformDial::Gate));
        // Swing and the wander are every part's.
        for family in PresetFamily::ALL {
            assert!(offers_dial(family, empty, PerformDial::Swing));
            assert!(offers_dial(family, empty, PerformDial::Humanize));
        }
        // A stage that got there some other way stays in reach, so it can be turned off.
        let pitched = [NoteTransform::Pitch {
            settings: PitchPerformance {
                vibrato: 0.4,
                ..Default::default()
            },
        }];
        assert!(offers_dial(
            PresetFamily::Keys,
            &pitched,
            PerformDial::Pitch(crate::ui::pitch_performance::PitchDial::Vibrato)
        ));
    }

    #[test]
    fn the_shape_dial_scales_what_is_there_and_starts_from_the_line() {
        // Nothing yet: the contour, which reads the written line.
        let started = with_shape(&[], 0.6, 3, true);
        assert_eq!(
            started,
            vec![NoteTransform::Interpretation {
                settings: Interpretation {
                    contour: 0.6,
                    ..Interpretation::default()
                },
            }]
        );
        // A kit has no line, so its shape starts from the swell.
        let kit = with_shape(&[], 0.6, 3, false);
        assert_eq!(ShapeParts::of(&kit).swell, 0.6);
        assert_eq!(ShapeParts::of(&kit).contour, 0.0);
        // Proportions survive, the accent keeps its sign, and the strongest lands on the dial.
        let mut set = with_dial(&[], PerformDial::Contour, 0.4, 3);
        set = with_dial(&set, PerformDial::PhraseSwell, 0.2, 3);
        set = with_dial(&set, PerformDial::BeatAccent, 0.4, 3);
        let doubled = with_shape(&set, 0.8, 3, true);
        let parts = ShapeParts::of(&doubled);
        assert_eq!((parts.contour, parts.swell, parts.accent), (0.8, 0.4, -0.4));
        assert_eq!(dial_fraction(&doubled, PerformDial::Shape), 0.8);
    }

    #[test]
    fn the_balance_splits_the_wander_without_moving_the_humanise_dial() {
        assert_eq!(split_wander(0.4, 0.5), (0.4, 0.4));
        assert_eq!(split_wander(0.4, 0.0), (0.4, 0.0));
        assert_eq!(split_wander(0.4, 1.0), (0.0, 0.4));
        assert_eq!(split_wander(0.4, 0.75), (0.2, 0.4));
        for balance in [0.0, 0.1, 0.25, 0.5, 0.6, 0.9, 1.0] {
            let (timing, velocity) = split_wander(0.8, balance);
            assert!(
                (wander_balance(timing, velocity) - balance).abs() < 1e-6,
                "{balance}"
            );
            assert_eq!(timing.max(velocity), 0.8);
        }
        assert_eq!(wander_balance(0.0, 0.0), 0.5);
    }

    #[test]
    fn live_agent_parameters_match_the_existing_performance_controls() {
        use crate::ui::pitch_performance::PitchDial;
        use auris_session::{Session, SessionOptions, live_agent::Command};
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let stack = vec![
            NoteTransform::Gate { amount: 0.8 },
            NoteTransform::Ghost {
                settings: GhostNotes {
                    density: 1.0,
                    velocity: 0.09,
                    pattern: GhostPattern::Sixteenths,
                    preserve_rests: false,
                    seed: 7,
                    ..GhostNotes::default()
                },
            },
            NoteTransform::Strum {
                settings: Strum {
                    spread_ms: 23.0,
                    direction: StrokeDirection::HighToLow,
                    clock: StrumClock::Attacks,
                    ..Strum::default()
                },
            },
            NoteTransform::Expression {
                settings: Expression {
                    timing: 0.2,
                    velocity: 0.2,
                    seed: 9,
                    ..Expression::default()
                },
            },
        ];
        for (dial, fraction, settings) in [
            (
                PerformDial::Swing,
                0.4,
                serde_json::json!({"swing_percent":60}),
            ),
            (PerformDial::Gate, 0.5, serde_json::json!({"gate":0.5})),
            (
                PerformDial::Humanize,
                0.4,
                serde_json::json!({"expression":{"timing":0.4,"velocity":0.4}}),
            ),
            (
                PerformDial::ExpressionBalance,
                0.75,
                serde_json::json!({"expression":{"timing":0.1}}),
            ),
            (
                PerformDial::StrumUpVelocity,
                0.6,
                serde_json::json!({"strum":{"up_velocity":0.6}}),
            ),
            (PerformDial::Shape, 0.5, serde_json::json!({"shape":0.5})),
            (
                PerformDial::Contour,
                0.6,
                serde_json::json!({"contour":0.6}),
            ),
            (
                PerformDial::Voicing,
                0.5,
                serde_json::json!({"voicing":0.5}),
            ),
            (
                PerformDial::Articulate,
                0.7,
                serde_json::json!({"articulation":0.7}),
            ),
            (PerformDial::Legato, 0.8, serde_json::json!({"legato":0.8})),
            (
                PerformDial::Pitch(PitchDial::Brightness),
                0.4,
                serde_json::json!({"pitch":{"brightness":0.4}}),
            ),
            (
                PerformDial::Pitch(PitchDial::Intonation),
                0.5,
                serde_json::json!({"pitch":{"intonation":0.5}}),
            ),
            (
                PerformDial::GhostDensity,
                0.6,
                serde_json::json!({"ghost":{"density":0.6}}),
            ),
            (
                PerformDial::Pitch(PitchDial::Vibrato),
                0.2,
                serde_json::json!({"pitch":{"vibrato":0.2}}),
            ),
        ] {
            session.set_clip_transforms(clip, stack.clone()).unwrap();
            let expected = with_dial(&stack, dial, fraction, clip.0);
            let command: Command = serde_json::from_value(
                serde_json::json!({"action":"set_performance","clip":clip.0,"settings":settings}),
            )
            .unwrap();
            session.agent_command(command).unwrap();
            assert_eq!(session.clip_transforms(clip).unwrap(), expected, "{dial:?}");
        }
    }
    use crate::harness::{choose, click, drag, paint, with_a_clip};
    use gpui::{TestAppContext, point, px};

    // Saved on Android 14 after moving an active Swing above a bypassed one.
    #[gpui::test]
    fn android_performance_chain_round_trip(cx: &mut TestAppContext) {
        let root = tempfile::tempdir().unwrap();
        let document = root.path().join("Android.auris");
        let original = include_bytes!("../../tests/fixtures/android-performance.auris");
        std::fs::write(&document, original).unwrap();
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| this.open_project_at(document.clone(), cx));
        cx.run_until_parked();
        let clip = ClipId(2);
        app.update(cx, |this, _| {
            assert_eq!(this.session.path(), Some(document.as_path()));
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(TrackId(1));
            this.select_clip(Some(clip));
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(3000.0)));
        paint(&app, cx);
        click("perf-expand-1", cx);
        click("perf-expand-2", cx);
        paint(&app, cx);
        click("perf-menu-1", cx);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::MovePerformanceSlot {
                clip,
                slot: PerformanceSlotId(1),
                delta: -1,
            },
        );
        paint(&app, cx);
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());
        assert!(cx.debug_bounds("perf-slot-2-param-0").is_some());
        app.update(cx, |this, _| this.session.save(&document).unwrap());
        let chain = |bytes: &[u8]| {
            let project: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            project["tracks"][0]["kind"]["clips"][0]["transforms"]
                .as_array()
                .unwrap()
                .clone()
        };
        let mut expected = chain(original);
        expected.swap(0, 1);
        assert_eq!(chain(&std::fs::read(document).unwrap()), expected);
    }

    #[gpui::test]
    fn performance_detail_sections_show_their_disclosure_state(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let (s1, s2, fx1, fx2) = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
            let s1 = this
                .session
                .add_performance_slot(clip, PerformanceKind::Ghost)
                .unwrap();
            let s2 = this
                .session
                .add_performance_slot(clip, PerformanceKind::Strum)
                .unwrap();
            let fx1 = this
                .session
                .add_effect(Some(track), "auris.fx.delay")
                .unwrap();
            let fx2 = this
                .session
                .add_effect(Some(track), "auris.fx.reverb")
                .unwrap();
            (s1, s2, fx1, fx2)
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(3000.0)));
        paint(&app, cx);

        // Slots start collapsed until expanded; multiple slots can be expanded at once.
        assert_eq!((s1, s2), (PerformanceSlotId(1), PerformanceSlotId(2)));
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_none());
        assert!(cx.debug_bounds("perf-slot-2-param-0").is_none());
        click("perf-expand-1", cx);
        click("perf-expand-2", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());
        assert!(cx.debug_bounds("perf-slot-2-param-0").is_some());

        // Effect slots also support expanding multiple slots inline at once.
        let fx1_key = crate::ui::inspector::insert_element_key(Some(fx1));
        let fx2_key = crate::ui::inspector::insert_element_key(Some(fx2));
        let fx1_sel: &'static str = Box::leak(format!("fx-expand-{fx1_key}").into_boxed_str());
        let fx2_sel: &'static str = Box::leak(format!("fx-expand-{fx2_key}").into_boxed_str());
        assert!(cx.debug_bounds("fx-inline-param-0").is_none());
        click(fx1_sel, cx);
        click(fx2_sel, cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.expanded_effect_slots.contains(&fx1));
            assert!(this.expanded_effect_slots.contains(&fx2));
            assert!(this.expanded_performance_slots.contains(&(clip, s1)));
            assert!(this.expanded_performance_slots.contains(&(clip, s2)));
        });
    }

    #[gpui::test]
    fn toggling_slot_enabled_does_not_toggle_inline_expansion(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let (slot, fx) = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
            let slot = this
                .session
                .add_performance_slot(clip, PerformanceKind::Ghost)
                .unwrap();
            let fx = this
                .session
                .add_effect(Some(track), "auris.fx.delay")
                .unwrap();
            (slot, fx)
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(3000.0)));
        paint(&app, cx);

        let perf_key = ((clip.0 as usize) << 16) ^ (slot.0 as usize);
        let perf_enabled_sel: &'static str = Box::leak(
            gpui::ElementId::from(("perf-enabled", perf_key))
                .to_string()
                .into_boxed_str(),
        );
        let fx_key = crate::ui::inspector::insert_element_key(Some(fx));
        let fx_enabled_sel: &'static str = Box::leak(
            gpui::ElementId::from(("fx-enabled", fx_key))
                .to_string()
                .into_boxed_str(),
        );

        // Collapsed performance slot: toggling enabled must not expand its details.
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_none());
        click(perf_enabled_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let slots = this.session.clip_performance_slots(clip).unwrap();
            assert!(!slots.iter().find(|s| s.id == slot).unwrap().enabled);
            assert!(!this.expanded_performance_slots.contains(&(clip, slot)));
        });
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_none());

        // Expanded performance slot: toggling enabled must keep its details expanded.
        click("perf-expand-1", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());
        click(perf_enabled_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let slots = this.session.clip_performance_slots(clip).unwrap();
            assert!(slots.iter().find(|s| s.id == slot).unwrap().enabled);
            assert!(this.expanded_performance_slots.contains(&(clip, slot)));
        });
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());

        // Collapsed effect slot: toggling enabled must not expand its details either.
        assert!(cx.debug_bounds("fx-inline-param-0").is_none());
        click(fx_enabled_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.session.effect_enabled(Some(track), fx), Some(false));
            assert!(!this.expanded_effect_slots.contains(&fx));
        });
        assert!(cx.debug_bounds("fx-inline-param-0").is_none());
    }

    #[gpui::test]
    fn ghost_detail_controls_update_preview_without_changing_the_source(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for start in [0, 960, 1920, 2880] {
                this.session
                    .add_note(clip, Note::new(60, Ticks(start), Ticks(120)))
                    .unwrap();
            }
            this.open_clip_in_editor(clip);
            this.add_performance_slot(clip, PerformanceKind::Ghost);
            this.session.clip_performance_slots(clip).unwrap()[0].id
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(1800.0)));
        click("score-performed", cx);
        paint(&app, cx);
        let before = app.read_with(cx, |this, _| {
            this.session.midi_clip(clip).unwrap().notes.clone()
        });
        assert_eq!(slot, PerformanceSlotId(1));
        let at = cx.debug_bounds("perf-slot-1-param-0").unwrap().center();
        crate::harness::press(cx, at);
        crate::harness::drag_to(cx, point(at.x + px(120.0), at.y));
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                ghost_settings(&this.session.clip_transforms(clip).unwrap(), 0).density,
                1.0
            );
            assert_eq!(this.score_preview_notes().unwrap().len(), 7);
            assert_eq!(this.session.midi_clip(clip).unwrap().notes, before);
        });
        crate::harness::release(cx, point(at.x + px(120.0), at.y));
        app.update(cx, |this, _| this.undo());
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                ghost_settings(&this.session.clip_transforms(clip).unwrap(), 0).density,
                0.5
            )
        });
    }

    #[test]
    fn ghost_controls_preserve_the_take_when_silenced_and_keep_custom_order() {
        let settings = GhostNotes {
            seed: 99,
            density: 0.23,
            target_pitch: Some(38),
            ..GhostNotes::default()
        };
        let stack = vec![
            NoteTransform::Gate { amount: 0.7 },
            NoteTransform::Ghost {
                settings: settings.clone(),
            },
        ];
        let silent = with_dial(&stack, PerformDial::GhostLevel, 0.0, 456);
        let restored = with_dial(&silent, PerformDial::GhostLevel, 1.0, 456);
        assert_eq!(ghost_settings(&restored, 0), settings);
        assert!(matches!(restored[0], NoteTransform::Gate { .. }));
    }

    #[gpui::test]
    fn articulation_controls_edit_the_stack_and_freeze_is_undoable(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let (original, strum_slot, ghost_slot) = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for start in [0, 480, 960, 1440, 1920, 2400, 2880, 3360] {
                for pitch in [60, 64, 67] {
                    this.session
                        .add_note(clip, Note::new(pitch, Ticks(start), Ticks(120)))
                        .unwrap();
                }
            }
            this.select_track(track);
            this.select_clip(Some(clip));
            this.add_performance_slot(clip, PerformanceKind::Strum);
            this.add_performance_slot(clip, PerformanceKind::Ghost);
            let slots = this.session.clip_performance_slots(clip).unwrap();
            (
                this.session.midi_clip(clip).unwrap().notes.clone(),
                slots[0].id,
                slots[1].id,
            )
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2200.0)));
        paint(&app, cx);
        assert_eq!(
            (strum_slot, ghost_slot),
            (PerformanceSlotId(1), PerformanceSlotId(2))
        );
        for (slot, param, selector) in [
            (strum_slot, ParamId(0), "perf-slot-1-param-0"),
            (ghost_slot, ParamId(1), "perf-slot-2-param-1"),
        ] {
            let before = app.read_with(cx, |this, _| {
                this.session
                    .performance_param_value(clip, slot, param)
                    .unwrap()
            });
            let center = cx
                .debug_bounds(selector)
                .expect("inline performance slider is drawn")
                .center();
            drag(cx, center, point(center.x + px(40.0), center.y));
            app.update(cx, |this, _| {
                let after = this
                    .session
                    .performance_param_value(clip, slot, param)
                    .unwrap();
                assert!(after > before);
                assert_eq!(this.session.midi_clip(clip).unwrap().notes, original);
                this.session.undo();
                let undone = this
                    .session
                    .performance_param_value(clip, slot, param)
                    .unwrap();
                assert!((undone - before).abs() < 1e-4);
                this.session.redo();
            });
            paint(&app, cx);
        }
        let dir_bounds = cx.debug_bounds("perf-slot-1-param-1").unwrap();
        let dir_at = point(dir_bounds.right() - px(12.0), dir_bounds.center().y);
        crate::harness::press(cx, dir_at);
        crate::harness::release(cx, dir_at);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::SetPerformanceParam {
                clip,
                slot: strum_slot,
                param: ParamId(1), // direction = HighToLow
                value: 1.0,
            },
        );
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                stroke_direction(&this.session.clip_transforms(clip).unwrap()),
                StrokeDirection::HighToLow
            );
        });
        // Reordering swaps ghost before strum via the slot's action menu.
        click("perf-menu-2", cx);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::MovePerformanceSlot {
                clip,
                slot: ghost_slot,
                delta: -1,
            },
        );
        app.read_with(cx, |this, _| {
            let ids: Vec<_> = this
                .session
                .clip_performance_slots(clip)
                .unwrap()
                .iter()
                .map(|s| s.id)
                .collect();
            assert_eq!(ids, vec![ghost_slot, strum_slot]);
        });
        click("perform-freeze", cx);
        app.update(cx, |this, _| {
            assert!(this.session.clip_transforms(clip).unwrap().is_empty());
            assert!(this.session.midi_clip(clip).unwrap().notes.len() > original.len());
            this.session.undo();
            assert_eq!(this.session.midi_clip(clip).unwrap().notes, original);
            assert!(!this.session.clip_transforms(clip).unwrap().is_empty());
        });
    }

    #[gpui::test]
    fn builtin_effects_expand_inline_on_add_click_and_drag_edit(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
            this.add_effect_to(Some(track), "auris.fx.delay");
            this.project().track(track).unwrap().mixer.effects[0].id
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2400.0)));
        paint(&app, cx);

        // Adding a built-in effect expands it inline immediately without opening a popup window.
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.plugin_window.is_none());
            assert!(this.expanded_effect_slots.contains(&slot));
        });

        // Dragging an inline parameter slider edits the effect and undoes in one step.
        let target = ParamTarget::Effect {
            track: Some(track),
            slot,
            param: ParamId(0),
        };
        let descriptor = app.update(cx, |this, _| {
            this.session.effect_descriptors(slot)[0].clone()
        });
        let before = app.read_with(cx, |this, _| this.session.param_value(target, &descriptor));
        let center = cx.debug_bounds("fx-inline-param-0").unwrap().center();
        drag(cx, center, point(center.x + px(40.0), center.y));
        paint(&app, cx);
        app.update(cx, |this, _| {
            let after = this.session.param_value(target, &descriptor);
            assert!(
                (after - before).abs() > 1e-4,
                "expected inline drag to move parameter"
            );
            this.session.undo();
            let undone = this.session.param_value(target, &descriptor);
            assert!((undone - before).abs() < 1e-4);
        });

        // Clicking the effect name collapses and re-expands the slot inline.
        let slot_key = crate::ui::inspector::insert_element_key(Some(slot));
        let name_sel: &'static str = Box::leak(format!("insert-name-{slot_key}").into_boxed_str());
        click(name_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.expanded_effect_slots.contains(&slot));
        });
        click(name_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(this.expanded_effect_slots.contains(&slot));
        });
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
    }

    #[gpui::test]
    fn builtin_instrument_expands_inline_and_edits_parameters(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2400.0)));
        paint(&app, cx);

        // Built-in instrument starts collapsed; clicking expand shows its parameters inline.
        assert!(cx.debug_bounds("inst-inline-param-0").is_none());
        click("inst-expand", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("inst-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.plugin_window.is_none());
            assert!(this.expanded_instruments.contains(&track));
        });

        // Dragging an inline continuous parameter edits the instrument and undoes in one step.
        let descriptor = app.update(cx, |this, _| {
            this.session
                .instrument_controls(track)
                .iter()
                .find(|d| {
                    crate::ui::plugin_editor::control_for(d)
                        == crate::ui::plugin_editor::ParamControl::Slider
                })
                .expect("synth has at least one continuous parameter")
                .clone()
        });
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let before = app.read_with(cx, |this, _| this.session.param_value(target, &descriptor));
        let param_sel: &'static str =
            Box::leak(format!("inst-inline-param-{}", descriptor.id.0).into_boxed_str());
        let center = cx.debug_bounds(param_sel).unwrap().center();
        drag(cx, center, point(center.x + px(40.0), center.y));
        paint(&app, cx);
        app.update(cx, |this, _| {
            let after = this.session.param_value(target, &descriptor);
            assert!(
                (after - before).abs() > 1e-4,
                "expected inline drag to move instrument parameter"
            );
            this.session.undo();
            let undone = this.session.param_value(target, &descriptor);
            assert!((undone - before).abs() < 1e-4);
        });

        // Clicking the instrument name collapses and re-expands the inline controls.
        click("inst-name", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.expanded_instruments.contains(&track));
        });
        click("inst-name", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(this.expanded_instruments.contains(&track));
        });
    }

    #[test]
    fn a_dial_reads_back_what_it_was_set_to() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.35, 7);
        assert_eq!(dial_fraction(&stack, PerformDial::Humanize), 0.35);
        let stack = with_dial(&stack, PerformDial::Swing, 0.68, 7);
        assert_eq!(swing_percent(&stack), 67);
        let stack = with_dial(&stack, PerformDial::Gate, 0.5, 7);
        assert_eq!(dial_fraction(&stack, PerformDial::Gate), 0.5);
    }

    #[test]
    fn a_neutral_dial_stores_no_transform_at_all() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.4, 7);
        assert_eq!(stack.len(), 1);
        assert!(with_dial(&stack, PerformDial::Humanize, 0.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Swing, 0.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Gate, 1.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Legato, 0.0, 7).is_empty());
    }

    #[test]
    fn the_panel_keeps_the_swing_in_front_of_the_wander() {
        // Turned up in the opposite order, the stack still plays swing first: the swing has to
        // find its offbeats on the grid before the humanise moves them off it.
        let stack = with_dial(&[], PerformDial::Humanize, 0.3, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 1.0, 7);
        assert!(matches!(stack[0], NoteTransform::Swing { .. }), "{stack:?}");
        assert!(matches!(stack[1], NoteTransform::Expression { .. }));
    }

    #[test]
    fn moving_a_dial_keeps_the_seed_and_the_grid_it_had() {
        let stack = vec![
            NoteTransform::Swing {
                percent: 60,
                subdivision: Subdivision::Eighth,
            },
            NoteTransform::Expression {
                settings: Expression {
                    timing: 0.2,
                    velocity: 0.2,
                    seed: 99,
                    ..Expression::default()
                },
            },
        ];
        let moved = with_dial(&stack, PerformDial::Humanize, 0.7, 1);
        assert!(matches!(
            &moved[1],
            NoteTransform::Expression { settings } if settings.seed == 99
        ));
        let moved = with_dial(&moved, PerformDial::Swing, 1.0, 1);
        assert!(matches!(
            moved[0],
            NoteTransform::Swing {
                percent: 75,
                subdivision: Subdivision::Eighth,
            }
        ));
    }

    #[test]
    fn an_unrelated_stage_survives_every_dial() {
        let stack = vec![NoteTransform::ForDrumVoice {
            voice: "hat".into(),
            transforms: vec![NoteTransform::Gate { amount: 0.5 }],
        }];
        let stack = with_dial(&stack, PerformDial::Swing, 0.6, 7);
        let stack = with_dial(&stack, PerformDial::Gate, 0.4, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 0.0, 7);
        assert!(
            stack
                .iter()
                .any(|transform| matches!(transform, NoteTransform::ForDrumVoice { voice, .. } if voice == "hat")),
            "{stack:?}"
        );
    }

    #[test]
    fn the_swing_grid_is_changed_in_place_and_nowhere_else() {
        let stack = with_dial(&[], PerformDial::Swing, 0.6, 7);
        let pointed = with_swing_grid(&stack, Subdivision::Eighth);
        assert_eq!(swing_grid(&pointed), Subdivision::Eighth);
        assert_eq!(swing_percent(&pointed), swing_percent(&stack));
        assert!(with_swing_grid(&[], Subdivision::Eighth).is_empty());
    }

    #[test]
    fn quick_controls_edit_only_the_first_matching_processor() {
        let swing = with_dial(&[], PerformDial::Swing, 0.6, 7);
        let swing = with_swing_grid(&swing, Subdivision::Sixteenth);
        let pair = [swing[0].clone(), swing[0].clone()];
        let changed = with_swing_grid(&pair, Subdivision::Eighth);
        assert_eq!(swing_grid(&changed), Subdivision::Eighth);
        assert_eq!(changed[1], pair[1]);

        let expression = with_dial(&[], PerformDial::Humanize, 0.6, 7);
        let pair = [expression[0].clone(), expression[0].clone()];
        assert_eq!(with_dial(&pair, PerformDial::Humanize, 0., 7), expression);
    }

    #[test]
    fn the_readout_speaks_percentages_and_straight_in_words() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.35, 7);
        assert_eq!(dial_text(&stack, PerformDial::Humanize, "straight"), "35%");
        assert_eq!(
            dial_text(&stack, PerformDial::Swing, "straight"),
            "straight"
        );
        let stack = with_dial(&stack, PerformDial::Swing, 0.68, 7);
        assert_eq!(dial_text(&stack, PerformDial::Swing, "straight"), "67%");
    }

    #[test]
    fn every_dial_gets_its_own_element_key() {
        let mut keys: Vec<usize> = PERFORM_DIALS
            .iter()
            .map(|dial| dial_element_key(*dial))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), PERFORM_DIALS.len());
    }
}
