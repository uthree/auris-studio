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
//! on the grid before the wander moves them off it. A transpose set some other way survives
//! everything this panel does, and so does the lean the composer installs on a generated part;
//! neither has a dial here yet.

pub use super::performance_dials::*;
use auris_i18n::Key;
#[cfg(test)]
use auris_session::live_agent::performance::ShapeParts;
use auris_session::prelude::*;

use gpui::{AnyElement, IntoElement, MouseDownEvent, Pixels, Point, div, prelude::*};

use crate::app::{AurisApp, Drag};
use crate::ui::context_menu::{ContextMenu, MenuCommand, subdivision_key};
use crate::ui::widgets::{
    ButtonStyle, SLIDER_PERCENT_STEP, SliderFill, SliderKeyboardEvent, button, disclosure, divider,
    value_slider,
};

fn perform_keyboard_step(dial: PerformDial) -> f32 {
    match dial {
        PerformDial::Swing => 1.0 / f32::from(SWING_MAX - SWING_MIN),
        PerformDial::Sustain => SUSTAIN_STEP_TICKS as f32 / SUSTAIN_MAX_TICKS as f32,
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
                    let settings =
                        ghost_settings(this.session.clip_transforms(clip).unwrap_or(&[]), clip.0);
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformGhostPattern));
                    for pattern in [
                        GhostPattern::Sixteenths,
                        GhostPattern::Offbeats,
                        GhostPattern::Pickup,
                        GhostPattern::Repeating,
                    ] {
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
                    let settings =
                        ghost_settings(this.session.clip_transforms(clip).unwrap_or(&[]), clip.0);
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
                    let pitches: std::collections::BTreeSet<_> = this
                        .session
                        .midi_clip(clip)
                        .into_iter()
                        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
                        .collect();
                    for pitch in pitches {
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
                    let mut settings =
                        ghost_settings(this.session.clip_transforms(clip).unwrap_or(&[]), clip.0);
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
    /// Returns rows rather than a panel, the way [`Self::part_rows`] does and for the same
    /// reason.
    pub(crate) fn perform_rows(&mut self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let Some(clip) = self.selected_clip else {
            return Vec::new();
        };
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return Vec::new();
        };
        let stack = stack.to_vec();
        let theme = self.theme.clone();
        let straight = self.t(Key::PartStraight);
        let family = self.clip_preset_family(clip);

        let mut rows: Vec<AnyElement> = vec![self.perform_preset_row(clip, &stack, cx)];

        for dial in PERFORM_DIALS {
            let dial = *dial;
            if !offers_dial(family, &stack, dial) {
                continue;
            }
            let fraction = dial_fraction(&stack, dial);
            rows.push(
                value_slider(
                    ("perform-dial", dial_element_key(dial)),
                    self.t(dial.label()),
                    dial_text(&stack, dial, straight),
                    fraction,
                    theme.accent,
                    SliderFill::FromStart,
                    perform_keyboard_step(dial),
                    &theme,
                    cx.listener(move |this, event: &MouseDownEvent, _, _| {
                        this.begin_drag(Drag::PerformDial {
                            clip,
                            dial,
                            start_fraction: fraction,
                            start_x: event.position.x,
                        });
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

        if swing_percent(&stack) > SWING_MIN {
            rows.push(
                self.picker_row(
                    "perform-swing-grid",
                    Key::PartSubdivision,
                    self.t(subdivision_key(swing_grid(&stack))).to_string(),
                    Self::opens_menu(cx, move |this, at| this.perform_swing_grid_menu(at, clip)),
                )
                .into_any_element(),
            );
        }

        rows.push(
            self.group_heading(Key::PerformTechniques)
                .into_any_element(),
        );
        rows.extend(self.technique_rows(clip, &stack, cx));

        if !stack.is_empty() {
            rows.push(
                div()
                    .flex()
                    .child(div().flex_1().child(button(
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
                    )))
                    .into_any_element(),
            );
        }

        rows.push(divider(&theme).into_any_element());
        rows.extend(self.expression_detail_rows(clip, &stack, cx));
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
            .map(swing_grid)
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
        let next = adjusted_stack(stack, dial, fraction, clip, self.clip_preset_family(clip));
        let _ = self.session.set_clip_transforms(clip, next);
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
        let next = with_swing_grid(stack, subdivision);
        let _ = self.session.set_clip_transforms(clip, next);
    }

    fn perform_stroke_menu(&self, anchor: Point<Pixels>, clip: ClipId) -> ContextMenu {
        let current = self
            .session
            .clip_transforms(clip)
            .map(stroke_direction)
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
        let next = with_direction(stack, direction);
        let _ = self.session.set_clip_transforms(clip, next);
    }
}

fn ghost_pattern_key(pattern: GhostPattern) -> Key {
    match pattern {
        GhostPattern::Sixteenths => Key::PerformGhostSixteenths,
        GhostPattern::Offbeats => Key::PerformGhostOffbeats,
        GhostPattern::Pickup => Key::PerformGhostPickup,
        GhostPattern::Repeating => Key::PerformGhostRepeating,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instrument_is_offered_its_own_techniques_and_keeps_any_already_on_it() {
        let empty: &[NoteTransform] = &[];
        assert!(!offers_dial(PresetFamily::Keys, empty, PerformDial::Mute));
        assert!(!offers_dial(PresetFamily::Keys, empty, PerformDial::Slide));
        assert!(offers_dial(PresetFamily::Keys, empty, PerformDial::Pedal));
        assert!(!offers_dial(
            PresetFamily::Guitar,
            empty,
            PerformDial::Pedal
        ));
        assert!(offers_dial(PresetFamily::Guitar, empty, PerformDial::Brush));
        assert!(!offers_dial(PresetFamily::Bass, empty, PerformDial::Brush));
        assert!(!offers_dial(PresetFamily::Drums, empty, PerformDial::Gate));
        // Swing and the wander are every part's.
        for family in PresetFamily::ALL {
            assert!(offers_dial(family, empty, PerformDial::Swing));
            assert!(offers_dial(family, empty, PerformDial::Humanize));
        }
        // A stage that got there some other way stays in reach, so it can be turned off.
        let muted = [NoteTransform::Mute { amount: 0.5 }];
        assert!(offers_dial(PresetFamily::Keys, &muted, PerformDial::Mute));
    }

    #[test]
    fn the_shape_dial_scales_what_is_there_and_starts_from_the_line() {
        // Nothing yet: the contour, which reads the written line.
        let started = with_shape(&[], 0.6, 3, true);
        assert_eq!(started, vec![NoteTransform::Contour { amount: 0.6 }]);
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
            NoteTransform::Humanize {
                amount: 0.2,
                seed: 9,
            },
            NoteTransform::Stroke {
                spread_ms: 23.0,
                direction: StrokeDirection::HighToLow,
            },
            NoteTransform::Brush { amount: 0.3 },
            NoteTransform::Gate { amount: 0.8 },
        ];
        for (dial, fraction, settings) in [
            (
                PerformDial::Swing,
                0.4,
                serde_json::json!({"swing_percent":60}),
            ),
            (PerformDial::Gate, 0.5, serde_json::json!({"gate":0.5})),
            (
                PerformDial::Sustain,
                0.25,
                serde_json::json!({"sustain_ticks":960}),
            ),
            (
                PerformDial::Humanize,
                0.4,
                serde_json::json!({"humanize":0.4}),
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
            (PerformDial::Brush, 0.4, serde_json::json!({"brush":0.4})),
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
            (PerformDial::Pedal, 0.8, serde_json::json!({"pedal":0.8})),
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
            (
                PerformDial::Pitch(PitchDial::OctaveAbove),
                0.5,
                serde_json::json!({"octave_above":0.5}),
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

    #[gpui::test]
    fn performance_detail_sections_show_their_disclosure_state(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.open_clip_in_editor(clip);
            this.show_techniques(
                clip,
                &[
                    crate::ui::techniques::Technique::Ghost,
                    crate::ui::techniques::Technique::Strum,
                    crate::ui::techniques::Technique::Pitch,
                ],
            );
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(3000.0)));
        click("score-performed", cx);
        paint(&app, cx);

        for (section, indicator) in [
            (
                "perform-ghost-details",
                "perform-ghost-details-disclosure-collapsed",
            ),
            (
                "perform-strum-details",
                "perform-strum-details-disclosure-collapsed",
            ),
            (
                "perform-expression-details",
                "perform-expression-details-disclosure-collapsed",
            ),
            (
                "perform-pitch-details",
                "perform-pitch-details-disclosure-collapsed",
            ),
        ] {
            assert!(
                cx.debug_bounds(indicator).is_some(),
                "{section} should point right while its rows are hidden"
            );
        }

        click("perform-ghost-details", cx);
        paint(&app, cx);
        assert!(
            cx.debug_bounds("perform-ghost-details-disclosure-expanded")
                .is_some()
        );
    }

    #[gpui::test]
    fn ghost_detail_controls_update_preview_without_changing_the_source(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for start in [0, 960, 1920, 2880] {
                this.session
                    .add_note(clip, Note::new(60, Ticks(start), Ticks(120)))
                    .unwrap();
            }
            this.open_clip_in_editor(clip);
            this.set_perform_dial(clip, PerformDial::Brush, 0.5);
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(1800.0)));
        click("score-performed", cx);
        click("perform-ghost-details", cx);
        paint(&app, cx);
        let before = app.read_with(cx, |this, _| {
            this.session.midi_clip(clip).unwrap().notes.clone()
        });
        let at = cx.debug_bounds("perform-dial-7").unwrap().center();
        crate::harness::press(cx, at);
        crate::harness::drag_to(cx, point(at.x + px(120.0), at.y));
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                ghost_settings(this.session.clip_transforms(clip).unwrap(), 0).density,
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
                ghost_settings(this.session.clip_transforms(clip).unwrap(), 0).density,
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
            NoteTransform::Lean { ticks: 10 },
            NoteTransform::Ghost {
                settings: settings.clone(),
            },
        ];
        let silent = with_dial(&stack, PerformDial::Brush, 0.0, 456);
        let restored = with_dial(&silent, PerformDial::Brush, 1.0, 456);
        assert_eq!(ghost_settings(&restored, 0), settings);
        assert!(matches!(restored[0], NoteTransform::Lean { ticks: 10 }));
    }

    #[gpui::test]
    fn articulation_controls_edit_the_stack_and_freeze_is_undoable(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let original = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for pitch in [60, 64, 67] {
                this.session
                    .add_note(clip, Note::new(pitch, Ticks::ZERO, Ticks::QUARTER))
                    .unwrap();
            }
            this.select_track(track);
            this.select_clip(Some(clip));
            this.show_techniques(
                clip,
                &[
                    crate::ui::techniques::Technique::Strum,
                    crate::ui::techniques::Technique::Mute,
                    crate::ui::techniques::Technique::Ghost,
                    crate::ui::techniques::Technique::Slide,
                ],
            );
            this.session.midi_clip(clip).unwrap().notes.clone()
        });
        paint(&app, cx);
        for (selector, dial) in [
            ("perform-dial-3", PerformDial::Stroke),
            ("perform-dial-4", PerformDial::Mute),
            ("perform-dial-5", PerformDial::Brush),
            ("perform-dial-6", PerformDial::Slide),
        ] {
            let center = cx
                .debug_bounds(selector)
                .expect("articulation slider is drawn")
                .center();
            drag(cx, center, point(center.x + px(40.0), center.y));
            app.update(cx, |this, _| {
                assert!(dial_fraction(this.session.clip_transforms(clip).unwrap(), dial) > 0.0);
                assert_eq!(this.session.midi_clip(clip).unwrap().notes, original);
                this.session.undo();
                assert_eq!(
                    dial_fraction(this.session.clip_transforms(clip).unwrap(), dial),
                    0.0
                );
                this.session.redo();
            });
            paint(&app, cx);
        }
        click("perform-stroke-direction", cx);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::SetPerformStrokeDirection {
                clip,
                direction: StrokeDirection::HighToLow,
            },
        );
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                stroke_direction(this.session.clip_transforms(clip).unwrap()),
                StrokeDirection::HighToLow
            );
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
        assert!(with_dial(&[], PerformDial::Sustain, 0.0, 7).is_empty());
    }

    #[test]
    fn the_sustain_dial_steps_in_sixteenths_and_reads_in_beats() {
        // A quarter of the way is a quarter note: four sixteenth steps of a whole-note range.
        let stack = with_dial(&[], PerformDial::Sustain, 0.25, 7);
        assert_eq!(stack, vec![NoteTransform::Sustain { ticks: 960 }]);
        assert_eq!(dial_text(&stack, PerformDial::Sustain, ""), "+1 ♩");
        // Between steps snaps to the nearer sixteenth, and reads back where it snapped.
        let stack = with_dial(&[], PerformDial::Sustain, 0.4, 7);
        assert_eq!(sustain_ticks(&stack), 1440);
        assert_eq!(dial_text(&stack, PerformDial::Sustain, ""), "+1.5 ♩");
        assert_eq!(dial_fraction(&stack, PerformDial::Sustain), 0.375);
        assert_eq!(dial_text(&[], PerformDial::Sustain, ""), "0");
        // The pedal joins after the wander, so it holds to the moved strike.
        let stack = with_dial(&stack, PerformDial::Humanize, 0.3, 7);
        assert!(
            matches!(stack[1], NoteTransform::Sustain { .. }),
            "{stack:?}"
        );
    }

    #[test]
    fn the_panel_keeps_the_swing_in_front_of_the_wander() {
        // Turned up in the opposite order, the stack still plays swing first: the swing has to
        // find its offbeats on the grid before the humanise moves them off it.
        let stack = with_dial(&[], PerformDial::Humanize, 0.3, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 1.0, 7);
        assert!(matches!(stack[0], NoteTransform::Swing { .. }), "{stack:?}");
        assert!(matches!(stack[1], NoteTransform::Humanize { .. }));
    }

    #[test]
    fn moving_a_dial_keeps_the_seed_and_the_grid_it_had() {
        let stack = vec![
            NoteTransform::Swing {
                percent: 60,
                subdivision: Subdivision::Eighth,
            },
            NoteTransform::Humanize {
                amount: 0.2,
                seed: 99,
            },
        ];
        let moved = with_dial(&stack, PerformDial::Humanize, 0.7, 1);
        assert!(matches!(moved[1], NoteTransform::Humanize { seed: 99, .. }));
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
    fn a_transform_the_panel_does_not_know_survives_every_dial() {
        let stack = vec![NoteTransform::Transpose { semitones: -12 }];
        let stack = with_dial(&stack, PerformDial::Swing, 0.6, 7);
        let stack = with_dial(&stack, PerformDial::Gate, 0.4, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 0.0, 7);
        assert!(
            stack
                .iter()
                .any(|transform| matches!(transform, NoteTransform::Transpose { semitones: -12 })),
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
