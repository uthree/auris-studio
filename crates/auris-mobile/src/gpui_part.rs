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
        Dial, dial_text, dials_for, drum_control_applies, next_seed, octave_choices, octave_text,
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
        button("edit-part", "Part").on_click(cx.listener(move |view, _, _, cx| {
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
            return panel.child("The track is no longer present");
        };
        let bar = editor.signatures().bar_of(at);
        return panel
            .child("Write a Part Here\u{2026}")
            .child(format!("{} / Bar {bar}", target.name))
            .child(option_buttons(
                "write-role",
                presets(target.kind.is_drum()),
                None,
                cx,
                move |view, preset, cx| {
                    view.apply_part_edit(
                        |editor| {
                            let seed = next_seed(editor.project());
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
                    .child(format!("{} notes", clip.notes.len()))
                    .when(!state.from_roll, |row| {
                        row.child(button("part-roll", "Roll").on_click(
                            cx.listener(|view, _, _, cx| view.show_panel(Panel::Roll, cx)),
                        ))
                    }),
            )
            .children(
                (clip.notes.is_empty() && !drums && editor.harmony().is_empty())
                    .then_some("Add chords in Harmony and write the part again."),
            )
            .children(
                editor
                    .part_hand_edited(id)
                    .then_some("Edited by hand \u{2014} writing it again replaces the edits"),
            )
            .child(take_controls(id, recipe.seed, cx))
            .child(history_controls(cx))
            .child(recipe_options(
                id,
                "Preset",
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
                "Subdivision",
                Subdivision::ALL.map(|value| {
                    (
                        value,
                        match value {
                            Subdivision::Eighth => "1/8",
                            Subdivision::Sixteenth => "1/16",
                            Subdivision::EighthTriplet => "1/8T",
                            Subdivision::SixteenthTriplet => "1/16T",
                        },
                    )
                }),
                recipe.subdivision,
                cx,
                |recipe, value| recipe.subdivision = value,
            ))
        })
        .when(takes_an_octave(recipe.preset), |controls| {
            controls.child(recipe_options(
                id,
                "Octave",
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
                    "Notes per chord",
                    voice_choices().map(|value| {
                        (
                            value,
                            if value == 0 {
                                "Auto".into()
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
                    "Root below",
                    [(false, "Off"), (true, "On")],
                    recipe.low_root,
                    cx,
                    |recipe, value| recipe.low_root = value,
                ))
                .child(recipe_options(
                    id,
                    "Strum",
                    strum_choices().map(|value| (value, strum_text(value, "Off"))),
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
        .map(|preset| {
            (
                preset,
                match preset {
                    ClipPreset::Lead => "Lead",
                    ClipPreset::Chords => "Chords",
                    ClipPreset::Pad => "Pad",
                    ClipPreset::Arp => "Arpeggio",
                    ClipPreset::Bass => "Bass",
                    ClipPreset::Drums => "Drums",
                    ClipPreset::Kick => "Kick",
                    ClipPreset::Snare => "Snare",
                    ClipPreset::Hat => "Hi-hat",
                },
            )
        })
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
                            0x26635f
                        } else {
                            0x354760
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
    let label = match dial {
        Dial::Density => "Density",
        Dial::Syncopation => "Syncopation",
        Dial::Intensity => "Intensity",
        Dial::Dynamics => "Dynamics",
        Dial::Fill => "Fill",
        Dial::Centre => "Centre note",
    };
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
                background: rgb(0x242b38).into(),
                border: rgb(0x3c4659).into(),
                edge: rgb(0x64728b).into(),
                accent: rgb(0x52c9bc).into(),
                ink: rgb(0xe0e8f5).into(),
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
}

fn take_controls(id: ClipId, seed: u64, cx: &Context<PianoRoll>) -> Div {
    let seed_text = format!("Take {seed}");
    #[cfg(target_os = "android")]
    let seed_control =
        button("take-number", seed_text).on_click(cx.listener(move |view, _, _, cx| {
            view.request_text(
                "Take number",
                &seed.to_string(),
                move |view, text, cx| {
                    view.apply_part_edit(
                        |editor| {
                            let value = text
                                .trim()
                                .parse::<u64>()
                                .map_err(|_| "Enter a whole, non-negative take number")?;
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
            button("previous-take", "Previous take").on_click(cx.listener(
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
        .child(button("another-take", "Another Take").on_click(cx.listener(
            move |view, _, _, cx| {
                view.apply_part_edit(|editor| editor.next_part_take(id), cx);
            },
        )))
        .child(
            button("write-again", "Write It Again").on_click(cx.listener(move |view, _, _, cx| {
                view.apply_part_edit(|editor| editor.rewrite_part(id), cx);
            })),
        )
        .child(
            button("keep-part", "Keep This One").on_click(cx.listener(move |view, _, _, cx| {
                view.apply_part_edit(|editor| editor.keep_part(id), cx);
            })),
        )
}

fn groove_row(id: ClipId, current: &str, choosing: bool, cx: &Context<PianoRoll>) -> Div {
    let grooves = groove_catalog();
    let known = grooves.iter().find(|groove| groove.name == current);
    let label = format!(
        "Groove: {}",
        known.map_or(current, |groove| groove.description)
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
                grooves
                    .iter()
                    .map(|groove| (groove.name, groove.description)),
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
    let label = format!("Rhythm: {}", rhythm.as_deref().unwrap_or("Automatic"));
    div()
        .flex_shrink_0()
        .child(
            button("part-rhythm", label).on_click(cx.listener(move |view, _, _, cx| {
                view.request_text(
                    "Rhythm (x X o .)",
                    rhythm.as_deref().unwrap_or(""),
                    move |view, text, cx| {
                        view.apply_part_edit(|editor| editor.set_part_rhythm(id, text), cx);
                    },
                    cx,
                );
            })),
        )
}
