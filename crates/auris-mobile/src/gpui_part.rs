use super::ui_language;
use crate::gpui_roll::palette;
use auris_i18n::Key;

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

use auris_session::prelude::{
    ClipId, ClipPreset, ClipRecipe, Subdivision, Ticks, TrackId, groove_catalog,
};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    controls::history_controls,
    param_widget::{SliderFill, SliderLook, slider_face},
    part_recipe::{
        Dial, dial_text, dials_for, drum_control_applies, octave_choices, octave_text,
        strum_choices, strum_text, takes_a_chord_hand, takes_a_groove, takes_a_subdivision,
        takes_an_octave, voice_choices, with_preset,
    },
    pointer_input::{Pointer, pointer_input},
};

#[derive(Default)]
pub(super) struct PartState {
    place: Option<(TrackId, Ticks)>,
    from_roll: bool,
    slider: Option<(ClipId, Dial, f32)>,
    choosing_groove: bool,
    rhythm: Option<(ClipId, usize)>,
}

impl PianoRoll {
    pub(super) fn show_new_part(&mut self, track: TrackId, at: Ticks, cx: &mut Context<Self>) {
        self.show_panel(Panel::Part, cx);
        self.part.place = Some((track, at));
    }

    fn apply_part_edit(
        &mut self,
        change: impl FnOnce(&mut Editor) -> Result<()>,
        cx: &mut Context<Self>,
    ) {
        self.edit(change, cx);
        if self.message.is_none() {
            self.grid.forget_notes();
        }
    }
}

pub(super) fn edit_part_button(
    editor: Option<&Editor>,
    from: Panel,
    cx: &Context<PianoRoll>,
) -> Option<Stateful<Div>> {
    editor?.selected_part()?;
    Some(
        button("edit-part", t(Key::PartHeading)).on_click(cx.listener(move |view, _, _, cx| {
            view.show_panel(Panel::Part, cx);
            view.part.from_roll = from == Panel::Roll;
        })),
    )
}

pub(super) fn part_controls(editor: &Editor, state: &PartState, cx: &Context<PianoRoll>) -> Div {
    let back = if state.from_roll {
        Panel::Roll
    } else {
        Panel::Arrangement
    };
    let navigation = div()
        .flex()
        .gap(px(6.))
        .child(
            button("part-back", back.label()).on_click(cx.listener(move |view, _, _, cx| {
                view.show_panel(back, cx);
            })),
        );
    let panel = div().flex().flex_col().gap(px(8.)).child(navigation);

    if let Some((track, at)) = state.place {
        let Some(target) = editor.project().track(track) else {
            return panel.child(t(Key::ErrorUnknownTrack));
        };
        let bar = editor.signatures().bar_of(at);
        return panel
            .child(t(Key::MenuGenerateClip))
            .child(format!("{} / {} {bar}", target.name, t(Key::SnapBar)))
            .child(option_buttons(
                "write-role",
                presets(target.kind.is_drum()),
                None,
                cx,
                move |view, preset, cx| {
                    view.apply_part_edit(
                        |editor| {
                            let seed = editor.session().fresh_seed();
                            editor.write_part(track, at, preset, seed)
                        },
                        cx,
                    );
                    if view.message.is_none() {
                        view.part.place = None;
                        view.grid.bar = 0;
                    }
                },
            ));
    }

    let Some((clip, recipe)) = editor.selected_part() else {
        return panel.child(history_controls(cx));
    };
    let id = clip.id;
    if let Some((target, page)) = state.rhythm
        && target == id
    {
        return rhythm_grid(editor, id, page, cx);
    }
    let drums = recipe.preset.is_drums();
    let allow_dial = |dial| !drums || drum_control_applies(recipe, dial);
    let controls =
        panel
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .items_center()
                    .child(clip.name.clone())
                    .child(auris_i18n::messages::note_count(
                        ui_language(),
                        clip.notes.len(),
                    ))
                    .when(!state.from_roll, |row| {
                        row.child(button("part-roll", t(Key::MobileRoll)).on_click(
                            cx.listener(|view, _, _, cx| view.show_panel(Panel::Roll, cx)),
                        ))
                    }),
            )
            .children(
                (clip.notes.is_empty() && !drums && editor.harmony().is_empty())
                    .then_some(t(Key::MobileAddPartChords)),
            )
            .children(
                editor
                    .part_hand_edited(id)
                    .then_some(t(Key::PartEditedByHand)),
            )
            .child(take_controls(id, recipe.seed, cx))
            .child(history_controls(cx))
            .child(
                button("part-rhythm-grid", t(Key::PartRhythmEdit)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.part.rhythm = Some((id, 0));
                        cx.notify();
                    },
                )),
            )
            .child(recipe_options(
                id,
                t(Key::PartPreset),
                presets(drums),
                recipe.preset,
                cx,
                |recipe, preset| {
                    *recipe = with_preset(recipe, preset);
                },
            ))
            .children(
                dials_for(recipe)
                    .iter()
                    .copied()
                    .filter(|dial| allow_dial(*dial))
                    .map(|dial| dial_row(id, dial, recipe, state.slider, cx)),
            );
    let controls = controls
        .when(takes_a_subdivision(recipe.preset), |controls| {
            controls.child(recipe_options(
                id,
                t(Key::PartSubdivision),
                Subdivision::ALL
                    .map(|value| (value, t(super::part_recipe::subdivision_key(value)))),
                recipe.subdivision,
                cx,
                |recipe, value| recipe.subdivision = value,
            ))
        })
        .when(takes_an_octave(recipe.preset), |controls| {
            controls.child(recipe_options(
                id,
                t(Key::PartOctave),
                octave_choices().map(|value| (value, octave_text(value))),
                recipe.octave,
                cx,
                |recipe, value| recipe.octave = value,
            ))
        })
        .when(takes_a_chord_hand(recipe.preset), |controls| {
            controls
                .child(dial_row(id, Dial::Centre, recipe, state.slider, cx))
                .child(recipe_options(
                    id,
                    t(Key::PartVoices),
                    voice_choices().map(|value| {
                        (
                            value,
                            if value == 0 {
                                t(Key::PartVoicesAuto).into()
                            } else {
                                value.to_string()
                            },
                        )
                    }),
                    recipe.voices,
                    cx,
                    |recipe, value| recipe.voices = value,
                ))
                .child(recipe_options(
                    id,
                    t(Key::PartLowRoot),
                    [(false, t(Key::ValueOff)), (true, t(Key::ValueOn))],
                    recipe.low_root,
                    cx,
                    |recipe, value| recipe.low_root = value,
                ))
                .child(recipe_options(
                    id,
                    t(Key::PartStrum),
                    strum_choices().map(|value| (value, strum_text(value, t(Key::ValueOff)))),
                    recipe.strum,
                    cx,
                    |recipe, value| recipe.strum = value,
                ))
        })
        .when(takes_a_groove(recipe.preset), |controls| {
            controls.child(groove_row(id, &recipe.groove, state.choosing_groove, cx))
        });

    #[cfg(target_os = "android")]
    let controls = controls.child(rhythm_row(id, recipe.rhythm.clone(), cx));
    controls
}

fn presets(drums: bool) -> impl Iterator<Item = (ClipPreset, &'static str)> {
    ClipPreset::ALL
        .into_iter()
        .filter(move |preset| preset.is_drums() == drums)
        .map(|preset| (preset, t(super::part_recipe::preset_key(preset))))
}

fn option_buttons<T: Copy + PartialEq + 'static, L: Into<crate::gpui::SharedString>>(
    label: &'static str,
    options: impl IntoIterator<Item = (T, L)>,
    current: Option<T>,
    cx: &Context<PianoRoll>,
    select: impl Fn(&mut PianoRoll, T, &mut Context<PianoRoll>) + Copy + 'static,
) -> Stateful<Div> {
    div()
        .id(label)
        .flex()
        .flex_wrap()
        .gap(px(4.))
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (value, text))| {
                    button(index, text)
                        .bg(rgb(if current == Some(value) {
                            palette().selected
                        } else {
                            palette().raised
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| select(view, value, cx)))
                }),
        )
}

fn recipe_options<T: Copy + PartialEq + 'static, L: Into<crate::gpui::SharedString>>(
    id: ClipId,
    label: &'static str,
    options: impl IntoIterator<Item = (T, L)>,
    current: T,
    cx: &Context<PianoRoll>,
    update: impl Fn(&mut ClipRecipe, T) + Copy + 'static,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_shrink_0()
        .child(label)
        .child(option_buttons(
            label,
            options,
            Some(current),
            cx,
            move |view, value, cx| {
                view.apply_part_edit(
                    |editor| {
                        editor.edit_part(id, |recipe| {
                            let mut next = recipe.clone();
                            update(&mut next, value);
                            next
                        })
                    },
                    cx,
                );
            },
        ))
}

fn dial_row(
    id: ClipId,
    dial: Dial,
    recipe: &ClipRecipe,
    preview: Option<(ClipId, Dial, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let label = t(dial.label());
    let mut draft;
    let recipe =
        if let Some((_, _, value)) = preview.filter(|(clip, key, _)| *clip == id && *key == dial) {
            draft = recipe.clone();
            dial.set(&mut draft, value);
            &draft
        } else {
            recipe
        };
    let slider = div()
        .id(label)
        .relative()
        .w_full()
        .h(px(34.))
        .child(slider_face(
            dial.fraction(recipe),
            SliderFill::FromStart,
            dial_text(dial, recipe).into(),
            SliderLook {
                radius: px(5.),
                background: rgb(palette().sunken).into(),
                border: rgb(palette().border).into(),
                edge: rgb(palette().border).into(),
                accent: rgb(palette().accent).into(),
                ink: rgb(palette().text).into(),
            },
        ));
    let slider = pointer_input(slider, cx, move |view, area, phase, position, cx| {
        if area.size.width <= px(0.) {
            return;
        }
        let value = ((position.x - area.origin.x) / area.size.width).clamp(0., 1.);
        let active = view
            .part
            .slider
            .is_some_and(|(clip, key, _)| clip == id && key == dial);
        match phase {
            Pointer::Start => view.part.slider = Some((id, dial, value)),
            Pointer::Move if active => view.part.slider = Some((id, dial, value)),
            Pointer::End if active => {
                view.part.slider = None;
                view.apply_part_edit(
                    |editor| {
                        editor.edit_part(id, |recipe| {
                            let mut next = recipe.clone();
                            dial.set(&mut next, value);
                            next
                        })
                    },
                    cx,
                );
            }
            Pointer::Cancel if active => view.part.slider = None,
            _ => return,
        }
        cx.notify();
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_shrink_0()
        .child(label)
        .child(slider)
        .child(super::controls::parameter_help(
            t(dial.description()).to_owned(),
        ))
}

fn take_controls(id: ClipId, seed: u64, cx: &Context<PianoRoll>) -> Div {
    let seed_text = format!("{} {seed}", t(Key::PartTake));
    #[cfg(target_os = "android")]
    let seed_control =
        button("take-number", seed_text).on_click(cx.listener(move |view, _, _, cx| {
            view.request_text(
                Key::PartTakeNumber,
                &seed.to_string(),
                move |view, text, cx| {
                    view.apply_part_edit(
                        |editor| {
                            let value = text
                                .trim()
                                .parse::<u64>()
                                .map_err(|_| t(Key::MobileInvalidTake))?;
                            editor.edit_part(id, |recipe| recipe.with_seed(value))
                        },
                        cx,
                    );
                },
                cx,
            );
        }));
    #[cfg(not(target_os = "android"))]
    let seed_control = div().child(seed_text);

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .child(seed_control)
        .child(
            button("previous-take", t(Key::PartPreviousTake)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.apply_part_edit(
                        |editor| {
                            editor.edit_part(id, |recipe| {
                                recipe.with_seed(recipe.seed.wrapping_sub(1))
                            })
                        },
                        cx,
                    );
                },
            )),
        )
        .child(
            button("another-take", t(Key::MenuRerollClip)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.apply_part_edit(|editor| editor.next_part_take(id), cx);
                },
            )),
        )
        .child(
            button("write-again", t(Key::MenuRegenerateClip)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.apply_part_edit(|editor| editor.rewrite_part(id), cx);
                },
            )),
        )
        .child(
            button("keep-part", t(Key::MenuFreezeClip)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.apply_part_edit(|editor| editor.keep_part(id), cx);
                },
            )),
        )
}

fn groove_row(id: ClipId, current: &str, choosing: bool, cx: &Context<PianoRoll>) -> Div {
    let grooves = groove_catalog();
    let known = grooves.iter().find(|groove| groove.name == current);
    let label = format!(
        "{} · {}",
        t(Key::PartGroove),
        known.map_or(current, |groove| auris_i18n::audio::theory_description(
            groove.description,
            ui_language()
        ))
    );
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_shrink_0()
        .child(
            button("pick-groove", label).on_click(cx.listener(|view, _, _, cx| {
                view.part.choosing_groove = !view.part.choosing_groove;
                cx.notify();
            })),
        )
        .children(choosing.then(|| {
            option_buttons(
                "grooves",
                grooves.iter().map(|groove| {
                    (
                        groove.name,
                        auris_i18n::audio::theory_description(groove.description, ui_language()),
                    )
                }),
                known.map(|groove| groove.name),
                cx,
                move |view, name, cx| {
                    view.apply_part_edit(
                        |editor| {
                            editor.edit_part(id, |recipe| ClipRecipe {
                                groove: name.into(),
                                ..recipe.clone()
                            })
                        },
                        cx,
                    );
                    view.part.choosing_groove = false;
                },
            )
        }))
}

#[cfg(target_os = "android")]
fn rhythm_row(id: ClipId, rhythm: Option<String>, cx: &Context<PianoRoll>) -> Div {
    let label = format!(
        "{} · {}",
        t(Key::PartRhythm),
        rhythm.as_deref().unwrap_or(t(Key::PartRhythmAuto))
    );
    div()
        .flex_shrink_0()
        .child(
            button("part-rhythm", label).on_click(cx.listener(move |view, _, _, cx| {
                view.request_text(
                    crate::gpui_text_input::DialogTitle::new(|lang| {
                        format!("{} (x X o .)", Key::PartRhythm.get(lang))
                    }),
                    rhythm.as_deref().unwrap_or(""),
                    move |view, text, cx| {
                        view.apply_part_edit(|editor| editor.set_part_rhythm(id, text), cx);
                    },
                    cx,
                );
            })),
        )
}

// Keep a whole number of beats visible without shrinking the touch targets.
fn rhythm_page(steps: usize, beat: usize, page: usize) -> std::ops::Range<usize> {
    let width = (8 / beat).max(1) * beat;
    let start = page.min(steps.saturating_sub(1) / width) * width;
    start..(start + width).min(steps)
}

fn rhythm_grid(editor: &Editor, id: ClipId, page: usize, cx: &Context<PianoRoll>) -> Div {
    let row = || div().flex().items_center().flex_wrap().gap(px(4.));
    let mut panel = div().flex().flex_col().gap(px(6.)).child(
        row()
            .child(
                button("close-rhythm", t(Key::PartHeading)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.part.rhythm = None;
                        cx.notify();
                    },
                )),
            )
            .child(history_controls(cx)),
    );
    let Ok(grid) = editor.session().clip_rhythm_grid(id) else {
        return panel.child(t(Key::PartRhythmUnavailable));
    };
    let Some(first) = grid.rows.first() else {
        return panel.child(t(Key::PartRhythmNoVoices));
    };
    let steps = first.steps.len();
    let visible = rhythm_page(steps, grid.steps_per_beat, page);
    let nav = |name, key, target| {
        button(name, t(key)).on_click(cx.listener(move |view, _, _, cx| {
            view.part.rhythm = Some((id, target));
            cx.notify();
        }))
    };
    panel = panel.child(
        row()
            .when(visible.start > 0, |r| {
                r.child(nav(
                    "rhythm-prev",
                    Key::MobilePrevious,
                    page.saturating_sub(1),
                ))
            })
            .child(format!(
                "{}  {}–{} / {}",
                t(Key::PartRhythm),
                visible.start + 1,
                visible.end,
                steps
            ))
            .when(visible.end < steps, |r| {
                r.child(nav("rhythm-next", Key::MobileNext, page + 1))
            }),
    );
    let line = || div().flex().gap(px(3.)).w_full().flex_shrink_0();
    panel = panel.child(line().children(visible.clone().map(|step| {
        div()
            .flex_1()
            .min_w_0()
            .text_center()
            .child(super::part_recipe::rhythm_heading(
                step,
                grid.steps_per_beat,
            ))
    })));
    for (index, voice) in grid.rows.into_iter().enumerate() {
        let label = t(voice
            .role
            .map_or(Key::PartRhythm, super::part_recipe::role_key));
        let action = |step| {
            let name = voice.voice.clone();
            cx.listener(move |view, _, _, cx| {
                view.apply_part_edit(|editor| editor.change_rhythm_cell(id, &name, step), cx);
            })
        };
        panel = panel.child(
            row()
                .child(label)
                .when(voice.editable, |r| {
                    r.child(
                        button(("rhythm-auto", index), t(Key::PartRhythmAuto))
                            .when(voice.automatic, |b| b.bg(rgb(palette().selected)))
                            .on_click(action(None)),
                    )
                })
                .when(!voice.editable, |r| r.child(t(Key::PartRhythmFixed))),
        );
        panel = panel.child(line().children(visible.clone().map(|step| {
            let active = voice.steps[step];
            button(
                ("rhythm-cell", index * steps + step),
                super::part_recipe::rhythm_mark(active),
            )
            .flex_1()
            .min_w_0()
            .px(px(0.))
            .justify_center()
            .rounded_none()
            .border_1()
            .border_color(rgb(if step % grid.steps_per_beat == 0 {
                palette().muted
            } else {
                palette().soft
            }))
            .when(active, |b| b.bg(rgb(palette().selected)))
            .when(voice.editable, |b| b.on_click(action(Some(step))))
            .when(!voice.editable, |b| b.opacity(0.6))
        })));
    }
    panel.child(t(Key::PartRhythmGridHint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhythm_pages_keep_triplets_together_and_cover_the_partial_last_page() {
        assert_eq!(rhythm_page(15, 3, 0), 0..6);
        assert_eq!(rhythm_page(15, 3, 1), 6..12);
        assert_eq!(rhythm_page(15, 3, 2), 12..15);
        assert_eq!(rhythm_page(16, 4, 1), 8..16);
    }

    #[test]
    fn drum_cells_edit_one_voice_and_undo_and_reset_restore_automatic_rhythm() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(temp.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        editor
            .write_part(editor.track(), editor.timeline_end(), ClipPreset::Drums, 2)
            .unwrap();
        let clip = editor.roll_clip().unwrap();
        let before = editor.session().clip_rhythm_grid(clip).unwrap();
        assert!(before.rows.len() >= 2);
        let voice = &before.rows[0].voice;
        editor.change_rhythm_cell(clip, voice, Some(9)).unwrap();
        let after = editor.session().clip_rhythm_grid(clip).unwrap();
        assert_ne!(after.rows[0].steps[9], before.rows[0].steps[9]);
        assert_eq!(after.rows[1].steps, before.rows[1].steps);
        assert!(!after.rows[0].automatic);
        editor.undo();
        assert!(editor.session().clip_rhythm_grid(clip).unwrap().rows[0].automatic);
        editor.redo();
        editor.change_rhythm_cell(clip, voice, None).unwrap();
        assert!(editor.session().clip_rhythm_grid(clip).unwrap().rows[0].automatic);
    }
}
