//! Touch inspector for the same performance stack used in the desktop window.
use super::{
    PianoRoll, button,
    controls::{Panel, slider_look},
    param_widget::{SliderFill, slider_face},
    part_recipe::subdivision_key,
    performance_dials::*,
    pointer_input::{Pointer, pointer_input},
    ui_language,
};
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px},
};
use auris_i18n::Key;
use auris_session::{performance_presets::family_hint, prelude::*};

#[derive(Clone, Copy)]
pub(super) struct Preview {
    clip: ClipId,
    revision: u64,
    dial: PerformDial,
    fraction: f32,
}

impl Preview {
    fn applies(self, clip: ClipId, revision: u64, dial: PerformDial) -> bool {
        self.clip == clip && self.revision == revision && self.dial == dial
    }
}

pub(super) fn panel(editor: &Editor, preview: Option<Preview>, cx: &Context<PianoRoll>) -> Div {
    let lang = ui_language();
    let mut rows = div().flex().flex_col().gap_2().child(
        button("perform-back", Panel::Parameters.label())
            .flex_shrink_0()
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Parameters, cx))),
    );
    let Some(clip) = editor.roll_clip() else {
        return rows.child(Key::MobileSelectClip.get(lang));
    };
    let session = editor.session();
    let Some((id, midi)) = session.project().midi_clip(clip) else {
        return rows;
    };
    let Some(track) = session.project().track(id) else {
        return rows;
    };
    let family = family_hint(track);
    let revision = session.revision();
    let stack = &midi.transforms;
    rows = rows.child(format!("{} · {}", track.name, midi.name));
    use PerformDial::*;
    let details = [
        ExpressionBalance,
        PhraseSwell,
        BeatAccent,
        EnsembleShared,
        PerformanceDelay,
        GrooveTiming,
        GrooveVelocity,
        Contour,
        Voicing,
        Articulate,
        Pedal,
        Sustain,
        Mute,
        Slide,
        Stroke,
        StrumUpVelocity,
        StrumLowAccent,
        StrumStringTime,
        StrumVariation,
        Brush,
        GhostDensity,
        GhostLength,
        GhostVariation,
    ];
    let mut last_section = None;
    for dial in PERFORM_DIALS
        .iter()
        .copied()
        .chain(details)
        .chain(PITCH_DIALS.map(Pitch))
    {
        if !offers_dial(family, stack, dial)
            || (matches!(dial, Pitch(_)) && (editor.is_drum() || editor.is_singer()))
            || (matches!(dial, GrooveTiming | GrooveVelocity)
                && !stack
                    .iter()
                    .any(|s| matches!(s, NoteTransform::Groove { .. })))
        {
            continue;
        }
        let section = match dial {
            Pitch(_) => Key::PerformPitchSettings,
            Stroke | StrumUpVelocity | StrumLowAccent | StrumStringTime | StrumVariation => {
                Key::PerformStrumSettings
            }
            Brush | GhostDensity | GhostLength | GhostVariation => Key::PerformGhostSettings,
            ExpressionBalance | PhraseSwell | BeatAccent | EnsembleShared | PerformanceDelay
            | GrooveTiming | GrooveVelocity => Key::PerformExpressionSettings,
            _ if PERFORM_DIALS.contains(&dial) => Key::PerformHeading,
            _ => Key::PerformTechniques,
        };
        if last_section != Some(section) {
            rows = rows.child(
                div()
                    .mt_2()
                    .font_weight(crate::gpui::FontWeight::SEMIBOLD)
                    .child(section.get(lang)),
            );
            last_section = Some(section);
        }
        let temp = preview
            .filter(|p| p.applies(clip, revision, dial))
            .map(|p| adjusted_stack(stack, dial, p.fraction, clip, family));
        let shown = temp.as_deref().unwrap_or(stack);
        let bar = div()
            .id(("perform-dial", dial_element_key(dial)))
            .relative()
            .flex()
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .child(slider_face(
                dial_fraction(shown, dial),
                SliderFill::FromStart,
                dial_text(shown, dial, Key::PartStraight.get(lang)).into(),
                slider_look(),
            ));
        rows = rows.child(dial.label().get(lang)).child(pointer_input(
            bar,
            cx,
            move |view, area, phase, position, cx| {
                if area.size.width <= px(0.) {
                    return;
                }
                let fraction = ((position.x - area.origin.x) / area.size.width).clamp(0., 1.);
                let active = view
                    .performance_preview
                    .is_some_and(|p| p.applies(clip, revision, dial));
                match phase {
                    Pointer::Start => {
                        view.performance_preview = Some(Preview {
                            clip,
                            revision,
                            dial,
                            fraction,
                        })
                    }
                    Pointer::Move if active => {
                        view.performance_preview = Some(Preview {
                            clip,
                            revision,
                            dial,
                            fraction,
                        })
                    }
                    Pointer::End if active => {
                        view.performance_preview = None;
                        view.edit(
                            |editor| {
                                if editor.roll_clip() != Some(clip)
                                    || editor.session().revision() != revision
                                {
                                    return Ok(());
                                }
                                let stack = editor.session().clip_transforms(clip)?;
                                editor.update_performance(
                                    clip,
                                    adjusted_stack(stack, dial, fraction, clip, family),
                                )
                            },
                            cx,
                        );
                    }
                    Pointer::Cancel => view.performance_preview = None,
                    _ => return,
                }
                cx.notify();
            },
        ));
        if dial == Stroke {
            let direction = stroke_direction(stack);
            rows = rows.child(
                button(
                    "perform-direction",
                    format!(
                        "{} · {}",
                        Key::PerformDirection.get(lang),
                        direction_label(direction).get(lang)
                    ),
                )
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            let next = match direction {
                                StrokeDirection::LowToHigh => StrokeDirection::HighToLow,
                                StrokeDirection::HighToLow => StrokeDirection::Alternate,
                                StrokeDirection::Alternate => StrokeDirection::LowToHigh,
                            };
                            let stack = editor.session().clip_transforms(clip)?;
                            editor.update_performance(clip, with_direction(stack, next))
                        },
                        cx,
                    );
                })),
            );
        }
        if dial == Swing && swing_percent(stack) > SWING_MIN {
            let grid = swing_grid(stack);
            rows = rows.child(
                button(
                    "perform-grid",
                    format!(
                        "{} · {}",
                        Key::PartSubdivision.get(lang),
                        subdivision_key(grid).get(lang)
                    ),
                )
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            let next = if grid == Subdivision::Eighth {
                                Subdivision::Sixteenth
                            } else {
                                Subdivision::Eighth
                            };
                            let stack = editor.session().clip_transforms(clip)?;
                            editor.update_performance(clip, with_swing_grid(stack, next))
                        },
                        cx,
                    );
                })),
            );
        }
    }
    rows.when(!stack.is_empty(), |rows| {
        rows.child(
            button("perform-freeze", Key::PerformFreeze.get(lang))
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.freeze_performance(clip), cx)
                })),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_performance_keeps_the_score_until_freeze_and_undo_restores_each_step() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let before = editor.project().clone();
        let preview = Preview {
            clip,
            revision: editor.session().revision(),
            dial: PerformDial::Gate,
            fraction: 0.25,
        };
        let next = adjusted_stack(
            &[],
            preview.dial,
            preview.fraction,
            clip,
            PresetFamily::Keys,
        );
        assert!(preview.applies(clip, editor.session().revision(), PerformDial::Gate));
        assert!(!preview.applies(clip, editor.session().revision(), PerformDial::Shape));
        assert_eq!(editor.project(), &before);
        editor.update_performance(clip, next).unwrap();
        assert!(!preview.applies(clip, editor.session().revision(), PerformDial::Gate));
        let played = editor.project().clone();
        let source = &before.midi_clip(clip).unwrap().1.notes;
        assert_eq!(&played.midi_clip(clip).unwrap().1.notes, source);
        editor.freeze_performance(clip).unwrap();
        assert!(editor.session().clip_transforms(clip).unwrap().is_empty());
        assert_ne!(&editor.project().midi_clip(clip).unwrap().1.notes, source);
        editor.undo();
        assert_eq!(editor.project(), &played);
        editor.undo();
        assert_eq!(editor.project(), &before);
    }
}
