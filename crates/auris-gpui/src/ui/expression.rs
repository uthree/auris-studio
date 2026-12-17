//! Independent expression controls.
use crate::app::AurisApp;
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::performance::{PerformDial, rank};
use crate::ui::widgets::disclosure;
use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{AnyElement, Context, IntoElement, prelude::*};

pub(crate) fn expression_settings(stack: &[NoteTransform], seed: u64) -> Expression {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Expression { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or(Expression {
            seed,
            ..Expression::default()
        })
}

pub(crate) fn with_expression_settings(
    stack: &[NoteTransform],
    settings: Expression,
) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let stage = NoteTransform::Expression { settings };
    if let Some(at) = out
        .iter()
        .position(|t| matches!(t, NoteTransform::Expression { .. }))
    {
        out[at] = stage;
    } else {
        let at = out
            .iter()
            .position(|t| rank(t) > rank(&stage))
            .unwrap_or(out.len());
        out.insert(at, stage);
    }
    out
}

impl AurisApp {
    pub(crate) fn expression_detail_rows(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = &self.theme;
        let mut rows = vec![
            disclosure(
                "perform-expression-details",
                self.t(Key::PerformExpressionSettings),
                self.performance_details[2],
                theme,
                cx.listener(|this, _, _, cx| {
                    this.performance_details[2] = !this.performance_details[2];
                    cx.notify();
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        ];
        if !self.performance_details[2] {
            return rows;
        }
        // The balance splits a wander the humanise dial set; with none, there is nothing to split.
        if crate::ui::performance::dial_fraction(stack, PerformDial::Humanize) > 0.0 {
            rows.push(self.performance_slider(clip, PerformDial::ExpressionBalance, stack, cx));
        }
        // The shape dial's three parts, each on its own: the contour where there is a line to read.
        if crate::ui::performance::offers_dial(
            self.clip_preset_family(clip),
            stack,
            PerformDial::Contour,
        ) {
            rows.push(self.performance_slider(clip, PerformDial::Contour, stack, cx));
        }
        for dial in [
            PerformDial::PhraseSwell,
            PerformDial::BeatAccent,
            PerformDial::EnsembleShared,
            PerformDial::PerformanceDelay,
        ] {
            rows.push(self.performance_slider(clip, dial, stack, cx));
        }
        let settings = expression_settings(stack, clip.0);
        rows.push(
            self.picker_row(
                "perform-ensemble-group",
                Key::PerformEnsembleGroup,
                settings.group.to_string(),
                Self::opens_menu(cx, move |this, at| {
                    let settings = expression_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformEnsembleGroup));
                    for group in 1..=4 {
                        menu = menu.toggle(
                            group.to_string(),
                            MenuCommand::SetExpressionSettings {
                                clip,
                                settings: Expression {
                                    group,
                                    ..settings.clone()
                                },
                            },
                            group == settings.group,
                        );
                    }
                    menu
                }),
            )
            .into_any_element(),
        );
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{click, paint, resize};
    use crate::ui::performance::{dial_fraction, with_dial};
    use gpui::{TestAppContext, px, size};

    #[gpui::test]
    fn independent_controls_update_the_performance_layer(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = crate::harness::with_a_synth_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session
                .add_note(clip, Note::new(60, Ticks(480), Ticks(120)))
                .unwrap();
            this.open_clip_in_editor(clip);
            this.add_performance_slot(clip, PerformanceKind::Expression);
            this.session.clip_performance_slots(clip).unwrap()[0].id
        });
        resize(&app, cx, size(px(1920.0), px(2200.0)));
        click("score-performed", cx);
        paint(&app, cx);
        // Added slot starts expanded with its inline timing, velocity, and delay sliders.
        assert_eq!(slot, PerformanceSlotId(1));
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());
        assert!(cx.debug_bounds("perf-slot-1-param-4").is_some());
        app.update(cx, |this, _| {
            let _ = this
                .session
                .set_performance_param(clip, slot, ParamId(0), 0.0);
            let _ = this
                .session
                .set_performance_param(clip, slot, ParamId(1), 0.5);
            let _ = this
                .session
                .set_performance_param(clip, slot, ParamId(4), 25.0);
        });
        paint(&app, cx);
        // All velocity + delay: delay moves the note and only its strength wanders.
        app.read_with(cx, |this, _| {
            assert!(this.score_preview_notes().unwrap()[0].start > Ticks(480));
            assert_ne!(
                this.score_preview_notes().unwrap()[0].velocity,
                this.session.midi_clip(clip).unwrap().notes[0].velocity
            );
            assert_eq!(
                this.session.midi_clip(clip).unwrap().notes[0].start,
                Ticks(480)
            );
        });
    }

    #[test]
    fn independent_axes_keep_the_seed_and_master_preserves_their_ratio() {
        let original = vec![NoteTransform::Expression {
            settings: Expression {
                timing: 0.8,
                velocity: 0.8,
                seed: 91,
                ..Expression::default()
            },
        }];
        let leaning = with_dial(&original, PerformDial::ExpressionBalance, 0.75, 10);
        let settings = expression_settings(&leaning, 10);
        assert_eq!(
            (settings.timing, settings.velocity, settings.seed),
            (0.4, 0.8, 91)
        );
        let master = with_dial(&leaning, PerformDial::Humanize, 0.4, 10);
        let settings = expression_settings(&master, 10);
        assert_eq!((settings.timing, settings.velocity), (0.2, 0.4));
        assert_eq!(dial_fraction(&master, PerformDial::ExpressionBalance), 0.75);
        let muted = with_dial(&master, PerformDial::Humanize, 0.0, 10);
        assert!(muted.is_empty());
    }
}
