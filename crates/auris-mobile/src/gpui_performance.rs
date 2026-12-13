//! Touch inspector for the same performance stack used in the desktop window.
use super::{
    PianoRoll, button,
    controls::{Panel, slider_look},
    param_widget::{SliderFill, slider_face},
    part_recipe::subdivision_key,
    performance_dials::*,
    pointer_input::{Pointer, pointer_input},
    technique_choices::{Technique, techniques_shown, techniques_to_add},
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

#[derive(Clone, Copy)]
enum Choice {
    Add(Technique),
    Clock(StrumClock),
    UpNotes(u8),
    Group(u64),
    Capture(ClipId),
    Pattern(GhostPattern),
    Target(Option<u8>),
    ToggleRests,
}

impl Choice {
    fn apply(self, editor: &mut Editor, clip: ClipId) -> crate::editor::Result<()> {
        let stack = editor.session().clip_transforms(clip)?;
        let next = match self {
            Self::Add(technique) => {
                let Some((dial, fraction)) = technique.start() else {
                    return Ok(());
                };
                let family = editor
                    .project()
                    .midi_clip(clip)
                    .and_then(|(id, _)| editor.project().track(id))
                    .map_or(PresetFamily::Other, family_hint);
                adjusted_stack(stack, dial, fraction, clip, family)
            }
            Self::Clock(clock) => with_strum_settings(
                stack,
                Strum {
                    clock,
                    ..strum_settings(stack)
                },
            ),
            Self::UpNotes(up_notes) => with_strum_settings(
                stack,
                Strum {
                    up_notes,
                    ..strum_settings(stack)
                },
            ),
            Self::Group(group) => with_expression_settings(
                stack,
                Expression {
                    group,
                    ..expression_settings(stack, clip.0)
                },
            ),
            Self::Capture(source) => return editor.capture_groove(clip, source),
            Self::Pattern(pattern) => with_ghost_settings(
                stack,
                GhostNotes {
                    pattern,
                    ..ghost_settings(stack, clip.0)
                },
            ),
            Self::Target(target_pitch) => with_ghost_settings(
                stack,
                GhostNotes {
                    target_pitch,
                    ..ghost_settings(stack, clip.0)
                },
            ),
            Self::ToggleRests => {
                let mut settings = ghost_settings(stack, clip.0);
                settings.preserve_rests = !settings.preserve_rests;
                with_ghost_settings(stack, settings)
            }
        };
        editor.update_performance(clip, next)
    }
}

fn added_for(added: &[(ClipId, Technique)], clip: ClipId) -> Vec<Technique> {
    added
        .iter()
        .filter_map(|&(id, t)| (id == clip).then_some(t))
        .collect()
}

fn available(editor: &Editor, clip: ClipId, added: &[(ClipId, Technique)]) -> Vec<Technique> {
    let Some((id, midi)) = editor.project().midi_clip(clip) else {
        return Vec::new();
    };
    let Some(track) = editor.project().track(id) else {
        return Vec::new();
    };
    techniques_to_add(
        family_hint(track),
        &midi.transforms,
        &added_for(added, clip),
    )
    .into_iter()
    .filter(|t| *t != Technique::Pitch || !(editor.is_drum() || editor.is_singer()))
    .collect()
}

pub(super) fn choices(
    editor: &Editor,
    panel: Panel,
    added: &[(ClipId, Technique)],
    cx: &Context<PianoRoll>,
) -> Div {
    let lang = ui_language();
    let mut rows = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            button("performance-back", Panel::Performance.label())
                .flex_shrink_0()
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Performance, cx))),
        )
        .child(panel.label());
    let Some(clip) = editor.roll_clip() else {
        return rows.child(Key::MobileSelectClip.get(lang));
    };
    let session = editor.session();
    let stack = session.clip_transforms(clip).unwrap_or_default();
    let settings = ghost_settings(stack, clip.0);
    let option = |index: usize, label: String, active: bool, choice: Choice| {
        button(("performance-option", index), label)
            .flex_shrink_0()
            .when(active, |row| row.bg(crate::gpui::rgb(0x246662)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit(|editor| choice.apply(editor, clip), cx);
                if view.message.is_none() {
                    if let Choice::Add(technique) = choice
                        && !view.performance_added.contains(&(clip, technique))
                    {
                        view.performance_added.push((clip, technique));
                    }
                    view.show_panel(Panel::Performance, cx);
                }
            }))
    };
    match panel {
        Panel::AddTechnique => {
            for (i, technique) in available(editor, clip, added).into_iter().enumerate() {
                rows = rows.child(option(
                    i,
                    technique.label().get(lang).into(),
                    false,
                    Choice::Add(technique),
                ));
            }
        }
        Panel::StrumClock => {
            let current = strum_settings(stack).clock;
            for (i, clock) in STRUM_CLOCKS.into_iter().enumerate() {
                rows = rows.child(option(
                    i,
                    clock_key(clock).get(lang).into(),
                    current == clock,
                    Choice::Clock(clock),
                ));
            }
        }
        Panel::UpstrokeCount => {
            let current = strum_settings(stack).up_notes;
            for count in UPSTROKE_COUNTS {
                rows = rows.child(option(
                    count as usize,
                    upstroke_label(count, lang),
                    current == count,
                    Choice::UpNotes(count),
                ));
            }
        }
        Panel::EnsembleGroup => {
            let current = expression_settings(stack, clip.0).group;
            for group in ENSEMBLE_GROUPS {
                rows = rows.child(option(
                    group as usize,
                    group.to_string(),
                    current == group,
                    Choice::Group(group),
                ));
            }
        }
        Panel::GrooveSource => {
            let mut sources = groove_sources(session.project(), clip).peekable();
            if sources.peek().is_none() {
                return rows.child(Key::PerformGrooveNoSource.get(lang));
            }
            for (index, (id, label)) in sources.enumerate() {
                rows = rows.child(option(index, label, false, Choice::Capture(id)));
            }
        }
        Panel::GhostPattern => {
            for (index, pattern) in GHOST_PATTERNS.into_iter().enumerate() {
                rows = rows.child(option(
                    index,
                    ghost_pattern_key(pattern).get(lang).into(),
                    settings.pattern == pattern,
                    Choice::Pattern(pattern),
                ));
            }
        }
        Panel::GhostTarget => {
            rows = rows.child(option(
                0,
                Key::PerformGhostChord.get(lang).into(),
                settings.target_pitch.is_none(),
                Choice::Target(None),
            ));
            for pitch in ghost_pitches(session.midi_clip(clip)) {
                rows = rows.child(option(
                    usize::from(pitch) + 1,
                    format!("MIDI {pitch}"),
                    settings.target_pitch == Some(pitch),
                    Choice::Target(Some(pitch)),
                ));
            }
        }
        _ => unreachable!(),
    }
    rows
}

pub(super) fn panel(
    editor: &Editor,
    added: &[(ClipId, Technique)],
    preview: Option<Preview>,
    cx: &Context<PianoRoll>,
) -> Div {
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
    let mut details = Vec::new();
    for technique in techniques_shown(family, stack, &added_for(added, clip)) {
        match technique {
            Technique::Sustain => details.push(Sustain),
            Technique::Pedal => details.push(Pedal),
            Technique::Articulate => details.push(Articulate),
            Technique::Voicing => details.push(Voicing),
            Technique::Ghost => details.extend([Brush, GhostDensity, GhostLength, GhostVariation]),
            Technique::Slide => details.push(Slide),
            Technique::Mute => details.push(Mute),
            Technique::Strum => details.extend([
                Stroke,
                StrumUpVelocity,
                StrumLowAccent,
                StrumStringTime,
                StrumVariation,
            ]),
            Technique::Pitch => details.extend(PITCH_DIALS.map(Pitch)),
        }
    }
    details.extend([
        ExpressionBalance,
        PhraseSwell,
        BeatAccent,
        EnsembleShared,
        PerformanceDelay,
        GrooveTiming,
        GrooveVelocity,
        Contour,
    ]);
    let picker = |id: &'static str, panel: Panel, value: String| {
        button(id, format!("{} · {value}", panel.label()))
            .flex_shrink_0()
            .on_click(cx.listener(move |view, _, _, cx| view.show_panel(panel, cx)))
    };
    let mut last_section = None;
    for dial in PERFORM_DIALS.iter().copied().chain(details) {
        if dial == ExpressionBalance && !available(editor, clip, added).is_empty() {
            rows = rows.child(
                button("perform-add-technique", Key::PerformAddTechnique.get(lang))
                    .flex_shrink_0()
                    .on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::AddTechnique, cx)),
                    ),
            );
        }
        if dial == GrooveTiming {
            let reference =
                groove_reference(stack).unwrap_or_else(|| Key::PerformGrooveChoose.get(lang));
            rows = rows.child(
                button(
                    "perform-groove-reference",
                    format!("{} · {reference}", Panel::GrooveSource.label()),
                )
                .flex_shrink_0()
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::GrooveSource, cx))),
            );
        }
        if !offers_dial(family, stack, dial)
            || (matches!(dial, Pitch(_)) && (editor.is_drum() || editor.is_singer()))
            || (matches!(dial, GrooveTiming | GrooveVelocity) && groove_reference(stack).is_none())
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
        if dial == Pitch(PitchDial::VolumeSwell) {
            let name = pitch_settings(stack)
                .volume_contour
                .preset()
                .map(super::contour_graph::preset_key)
                .unwrap_or(Key::VolumeContourCustom);
            rows = rows.child(
                button(
                    "volume-contour-preset",
                    format!("{} · {}", Panel::VolumeContour.label(), name.get(lang)),
                )
                .flex_shrink_0()
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::VolumeContour, cx))),
            );
        }
        if dial == GhostVariation {
            let ghost = ghost_settings(stack, clip.0);
            let target = ghost.target_pitch.map_or_else(
                || Key::PerformGhostChord.get(lang).to_owned(),
                |pitch| format!("MIDI {pitch}"),
            );
            rows = rows
                .child(
                    button(
                        "perform-ghost-pattern",
                        format!(
                            "{} · {}",
                            Panel::GhostPattern.label(),
                            ghost_pattern_key(ghost.pattern).get(lang)
                        ),
                    )
                    .flex_shrink_0()
                    .on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::GhostPattern, cx)),
                    ),
                )
                .child(
                    button(
                        "perform-ghost-target",
                        format!("{} · {target}", Panel::GhostTarget.label()),
                    )
                    .flex_shrink_0()
                    .on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::GhostTarget, cx)),
                    ),
                )
                .child(
                    button("perform-ghost-rests", Key::PerformGhostRests.get(lang))
                        .flex_shrink_0()
                        .when(ghost.preserve_rests, |row| {
                            row.bg(crate::gpui::rgb(0x246662))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| Choice::ToggleRests.apply(editor, clip), cx)
                        })),
                );
        }
        if dial == EnsembleShared {
            rows = rows.child(picker(
                "perform-ensemble-group",
                Panel::EnsembleGroup,
                expression_settings(stack, clip.0).group.to_string(),
            ));
        }
        if dial == StrumVariation {
            let strum = strum_settings(stack);
            rows = rows
                .child(picker(
                    "perform-strum-clock",
                    Panel::StrumClock,
                    clock_key(strum.clock).get(lang).into(),
                ))
                .child(picker(
                    "perform-strum-up-notes",
                    Panel::UpstrokeCount,
                    upstroke_label(strum.up_notes, lang),
                ));
        }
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
    fn technique_and_picker_edits_keep_the_source_and_undo_separately() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.toggle(0, 67).unwrap();
        let clip = editor.roll_clip().unwrap();
        let before = editor.project().clone();
        let stack = |editor: &Editor| editor.session().clip_transforms(clip).unwrap().to_vec();
        Choice::Add(Technique::Strum)
            .apply(&mut editor, clip)
            .unwrap();
        let stroke = stack(&editor);
        assert!(Technique::Strum.in_use(&stroke));
        assert!(!available(&editor, clip, &[]).contains(&Technique::Strum));
        let original = strum_settings(&stroke);
        let clock = if original.clock == StrumClock::Eighths {
            StrumClock::Attacks
        } else {
            StrumClock::Eighths
        };
        Choice::Clock(clock).apply(&mut editor, clip).unwrap();
        Choice::UpNotes(2).apply(&mut editor, clip).unwrap();
        let partial = stack(&editor);
        assert_eq!(
            strum_settings(&partial),
            Strum {
                clock,
                up_notes: 2,
                ..original.clone()
            }
        );
        Choice::Group(4).apply(&mut editor, clip).unwrap();
        assert_eq!(expression_settings(&stack(&editor), clip.0).group, 4);
        assert_eq!(strum_settings(&stack(&editor)), strum_settings(&partial));
        assert_eq!(
            editor.session().midi_clip(clip).unwrap().notes,
            before.midi_clip(clip).unwrap().1.notes
        );
        editor.undo();
        assert_eq!(stack(&editor), partial);
        editor.undo();
        assert_eq!(strum_settings(&stack(&editor)).up_notes, original.up_notes);
        editor.undo();
        assert_eq!(stack(&editor), stroke);
        editor.undo();
        assert_eq!(editor.project(), &before);
        let added = [(clip, Technique::Pitch)];
        assert!(added_for(&added, ClipId(clip.0 + 1)).is_empty());
        assert_eq!(added_for(&added, clip), [Technique::Pitch]);
    }

    #[test]
    fn capturing_again_preserves_strength_and_never_copies_source_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let source = editor.roll_clip().unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(1, 67).unwrap();
        let target = editor.roll_clip().unwrap();
        let original = editor.session().midi_clip(target).unwrap().notes.clone();
        let options = groove_sources(editor.project(), target)
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        assert!(options.contains(&source) && !options.contains(&target));
        Choice::Capture(source).apply(&mut editor, target).unwrap();
        let snapshot = editor.session().clip_transforms(target).unwrap().to_vec();
        assert!(groove_reference(&snapshot).is_some());
        let next = adjusted_stack(
            &snapshot,
            PerformDial::GrooveTiming,
            0.37,
            target,
            PresetFamily::Keys,
        );
        editor.update_performance(target, next).unwrap();
        Choice::Capture(source).apply(&mut editor, target).unwrap();
        let held = editor.session().clip_transforms(target).unwrap();
        assert!((dial_fraction(held, PerformDial::GrooveTiming) - 0.37).abs() < 0.001);
        assert_eq!(editor.session().midi_clip(target).unwrap().notes, original);
    }

    #[test]
    fn ghost_choices_keep_the_take_and_undo_one_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        editor.toggle(0, 42).unwrap();
        editor.toggle(2, 42).unwrap();
        editor.toggle(1, 36).unwrap();
        let clip = editor.roll_clip().unwrap();
        assert_eq!(
            ghost_pitches(editor.session().midi_clip(clip))
                .into_iter()
                .collect::<Vec<_>>(),
            [36, 42]
        );
        let before = editor.project().clone();
        let read = |editor: &Editor| {
            ghost_settings(editor.session().clip_transforms(clip).unwrap(), clip.0)
        };
        Choice::Pattern(GhostPattern::Pickup)
            .apply(&mut editor, clip)
            .unwrap();
        let pattern = read(&editor);
        assert_eq!(pattern.pattern, GhostPattern::Pickup);
        Choice::Target(Some(42)).apply(&mut editor, clip).unwrap();
        let target = read(&editor);
        assert_eq!(target.target_pitch, Some(42));
        Choice::ToggleRests.apply(&mut editor, clip).unwrap();
        assert_ne!(read(&editor).preserve_rests, target.preserve_rests);
        assert_eq!(read(&editor).seed, pattern.seed);
        editor.undo();
        assert_eq!(read(&editor), target);
        editor.undo();
        assert_eq!(read(&editor), pattern);
        editor.undo();
        assert_eq!(editor.project(), &before);
    }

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
