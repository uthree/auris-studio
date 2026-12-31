//! Ordered performance processors for a single clip. The session owns all edits.
use super::{
    PianoRoll, button, button_frame,
    controls::{history_controls, slider_look},
    disclosure_button, palette,
    param_widget::{ParamControl, control_for, slider_face, slider_fill_for},
    performance_slots as labels,
    pointer_input::{Pointer, pointer_input},
    ui_language,
};
use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::prelude::*;

#[derive(Default)]
pub(super) struct State {
    expanded: std::collections::HashSet<(ClipId, PerformanceSlotId)>,
    adding: bool,
    choices: Option<Target>,
    help: Option<Target>,
    drag: Option<(Target, f32)>,
}

impl State {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }
    #[cfg(target_os = "android")]
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    clip: ClipId,
    revision: u64,
    slot: PerformanceSlotId,
    param: ParamId,
}

impl Target {
    fn commit(self, editor: &mut Editor, value: f32) -> Result<()> {
        if editor.roll_clip() != Some(self.clip) || editor.session().revision() != self.revision {
            return Ok(());
        }
        let session = editor.performance_session();
        session.begin_transaction(auris_session::Edit::SetClipTransforms(self.clip));
        let result = session.set_performance_param(self.clip, self.slot, self.param, value);
        session.end_transaction();
        Ok(result?)
    }
}

fn action(id: &'static str, label: String) -> Stateful<Div> {
    button_frame(id)
        .h_auto()
        .min_h(px(44.))
        .py(px(4.))
        .max_w_full()
        .rounded_lg()
        .child(div().min_w_0().whitespace_normal().child(label))
}

pub(super) fn panel(editor: &Editor, clip: ClipId, state: &State, cx: &Context<PianoRoll>) -> Div {
    let lang = ui_language();
    let slots = editor
        .session()
        .clip_performance_slots(clip)
        .unwrap_or_default();
    let mut rows = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_2()
        .child(history_controls(cx));
    for (index, slot) in slots.iter().enumerate() {
        let id = slot.id;
        let enabled = slot.enabled;
        let expanded = state.expanded.contains(&(clip, id));
        let name = labels::performance_slot_label(lang, slot);
        let header = disclosure_button("slot-details", format!("{} · {name}", index + 1), expanded)
            .flex_1()
            .min_w_0()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.chain.choices = None;
                view.chain.help = None;
                labels::toggle_expanded(&mut view.chain.expanded, clip, id);
                view.chain.cancel_drag();
                cx.notify();
            }));
        let toggle = button(
            "slot-enabled",
            if enabled { Key::ValueOn } else { Key::ValueOff }.get(lang),
        )
        .flex_shrink_0()
        .min_h(px(44.))
        .when(enabled, |b| b.bg(rgb(palette().selected)))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.edit(
                |e| {
                    e.performance_session()
                        .set_performance_slot_enabled(clip, id, !enabled)?;
                    Ok(())
                },
                cx,
            )
        }));
        let mut card = div()
            .id(("performance-slot", id.0 as usize))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .rounded_lg()
            .bg(rgb(palette().surface))
            .p_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(header)
                    .child(toggle),
            );
        if expanded {
            let mut actions = div().flex().flex_wrap().gap_1();
            for (key, delta, shown) in [
                (Key::MenuMoveUp, -1, index > 0),
                (Key::MenuMoveDown, 1, index + 1 < slots.len()),
            ] {
                if shown {
                    let key = key.get(lang);
                    actions = actions.child(action(key, key.into()).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(
                                |e| {
                                    e.performance_session()
                                        .move_performance_slot(clip, id, delta)?;
                                    Ok(())
                                },
                                cx,
                            )
                        },
                    )));
                }
            }
            card = card.child(actions.child(
                action("remove-slot", Key::MenuRemove.get(lang).into()).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.chain.expanded.remove(&(clip, id));
                        view.edit(
                            |e| {
                                e.performance_session().remove_performance_slot(clip, id)?;
                                Ok(())
                            },
                            cx,
                        );
                    },
                )),
            ));
            if let Some(kind) = slot.kind() {
                for descriptor in slot.param_descriptors() {
                    let target = Target {
                        clip,
                        revision: editor.session().revision(),
                        slot: id,
                        param: descriptor.id,
                    };
                    let value = state
                        .drag
                        .filter(|(t, _)| *t == target)
                        .map_or_else(|| slot.param_value(descriptor.id), |(_, v)| v);
                    card = card.child(parameter(target, kind, descriptor, value, state, cx));
                }
            } else {
                for label in labels::drum_contents(lang, slot) {
                    card = card.child(div().pl_2().whitespace_normal().child(label));
                }
            }
        }
        rows = rows.child(card);
    }
    rows = rows.child(
        disclosure_button(
            "add-processor",
            Key::PerformAddProcessor.get(lang).to_owned(),
            state.adding,
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.chain.adding = !view.chain.adding;
            cx.notify();
        })),
    );
    if state.adding {
        for kind in labels::available(editor.is_drum()) {
            let name = labels::performance_kind_label(lang, kind);
            rows = rows.child(action(name, name.into()).on_click(cx.listener(
                move |view, _, _, cx| {
                    let mut added = None;
                    view.edit(
                        |e| {
                            added = Some(e.performance_session().add_performance_slot(clip, kind)?);
                            Ok(())
                        },
                        cx,
                    );
                    if let Some(id) = added {
                        view.chain.expanded.insert((clip, id));
                        view.chain.adding = false;
                    }
                },
            )));
        }
    }
    rows.when(!slots.is_empty(), |rows| {
        rows.child(
            action("perform-freeze", Key::PerformFreeze.get(lang).into()).on_click(cx.listener(
                move |view, _, _, cx| view.edit(|editor| editor.freeze_performance(clip), cx),
            )),
        )
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .child(Key::PerformFreezeTip.get(lang)),
        )
    })
}

fn parameter(
    target: Target,
    kind: PerformanceKind,
    d: ParamDescriptor,
    value: f32,
    state: &State,
    cx: &Context<PianoRoll>,
) -> impl IntoElement {
    let lang = ui_language();
    let title = labels::performance_param_label(lang, kind, &d);
    let text = labels::format_performance_param(lang, kind, &d, value);
    let default = d.default;
    let help = labels::parameter_help(lang, &d);
    let showing_help = state.help == Some(target);
    let choosing = state.choices == Some(target);
    let row = div()
        .id(("slot-param", d.id.0 as usize))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().min_w_0().whitespace_normal().child(title))
                .when(help.is_some(), |header| {
                    header.child(
                        button("slot-help", "?")
                            .min_w(px(44.))
                            .min_h(px(44.))
                            .when(showing_help, |b| b.bg(rgb(palette().selected)))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.chain.help = (!showing_help).then_some(target);
                                cx.notify();
                            })),
                    )
                })
                .child(
                    action("reset", Key::MenuResetValue.get(lang).into())
                        .max_w(crate::gpui::relative(0.55))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|e| target.commit(e, default), cx)
                        })),
                ),
        )
        .when_some(help.filter(|_| showing_help), |r, description| {
            r.child(super::controls::parameter_help(description))
        });
    match control_for(&d) {
        ParamControl::Toggle => {
            let next = d.next_discrete_value(value);
            row.child(action("toggle", text).on_click(
                cx.listener(move |view, _, _, cx| view.edit(|e| target.commit(e, next), cx)),
            ))
        }
        ParamControl::Choice => row
            .child(
                disclosure_button("slot-choice", text, choosing)
                    .w_full()
                    .whitespace_normal()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.chain.choices = (!choosing).then_some(target);
                        cx.notify();
                    })),
            )
            .when(choosing, |row| {
                row.children(d.choices.iter().enumerate().map(|(index, item)| {
                    let label = labels::performance_choice_label(lang, kind, &d.key, item);
                    button_frame(("slot-option", index))
                        .h_auto()
                        .min_h(px(44.))
                        .py_1()
                        .rounded_lg()
                        .child(div().flex_1().min_w_0().whitespace_normal().child(label))
                        .when(value.round() == index as f32, |b| {
                            b.bg(rgb(palette().selected))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.chain.choices = None;
                            view.edit(|e| target.commit(e, index as f32), cx)
                        }))
                }))
            }),
        ParamControl::Slider => {
            let bar = div()
                .id("slot-slider")
                .relative()
                .flex()
                .w_full()
                .h(px(44.))
                .flex_shrink_0()
                .child(slider_face(
                    d.normalize(value),
                    slider_fill_for(&d),
                    text.into(),
                    slider_look(),
                ));
            row.child(pointer_input(
                bar,
                cx,
                move |view, area, phase, position, cx| {
                    if area.size.width <= px(0.) {
                        return;
                    }
                    let next = d.denormalize(
                        ((position.x - area.origin.x) / area.size.width).clamp(0., 1.),
                    );
                    let active = view.chain.drag.is_some_and(|(t, _)| t == target);
                    match phase {
                        Pointer::Start => view.chain.drag = Some((target, next)),
                        Pointer::Move if active => view.chain.drag = Some((target, next)),
                        Pointer::End if active => {
                            view.chain.cancel_drag();
                            view.edit(|e| target.commit(e, next), cx);
                        }
                        Pointer::Cancel => view.chain.cancel_drag(),
                        _ => return,
                    }
                    cx.notify();
                },
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{Session, SessionOptions};

    #[test]
    fn performance_choices_show_translated_values_and_keep_stale_taps_out() {
        use auris_i18n::Language;
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        for kind in [
            PerformanceKind::Harmonize,
            PerformanceKind::Arpeggiate,
            PerformanceKind::NoteRepeat,
        ] {
            let slot = editor
                .performance_session()
                .add_performance_slot(clip, kind)
                .unwrap();
            let descriptors = editor
                .session()
                .clip_performance_slots(clip)
                .unwrap()
                .last()
                .unwrap()
                .param_descriptors();
            let mut count = 0;
            for d in descriptors {
                let help = labels::parameter_help(Language::Japanese, &d).unwrap();
                assert_ne!(help.as_str(), &*d.description);
                if !matches!(control_for(&d), ParamControl::Choice) {
                    continue;
                }
                count += 1;
                let target = Target {
                    clip,
                    slot,
                    revision: editor.session().revision(),
                    param: d.id,
                };
                let index = if d.default == 0. { 1 } else { 0 };
                target.commit(&mut editor, index as f32).unwrap();
                target.commit(&mut editor, d.default).unwrap();
                let value = editor
                    .session()
                    .performance_param_value(clip, slot, d.id)
                    .unwrap();
                assert_eq!(value, index as f32);
                for lang in [Language::Japanese, Language::English] {
                    assert_eq!(
                        labels::format_performance_param(lang, kind, &d, value),
                        labels::performance_choice_label(lang, kind, &d.key, &d.choices[index])
                    );
                }
            }
            assert!(count >= 2);
        }
    }

    #[test]
    fn duplicate_processors_keep_ids_bypass_and_settings_across_project_round_trip() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let notes = editor.session().midi_clip(clip).unwrap().notes.clone();
        let first = editor
            .performance_session()
            .add_performance_slot(clip, PerformanceKind::Swing)
            .unwrap();
        let second = editor
            .performance_session()
            .add_performance_slot(clip, PerformanceKind::Swing)
            .unwrap();
        let target = Target {
            clip,
            revision: editor.session().revision(),
            slot: second,
            param: ParamId(0),
        };
        target.commit(&mut editor, 0.67).unwrap();
        let changed = editor
            .session()
            .clip_performance_slots(clip)
            .unwrap()
            .to_vec();
        assert_ne!(changed[0].transform, changed[1].transform);
        target.commit(&mut editor, 0.55).unwrap();
        assert_eq!(
            editor.session().clip_performance_slots(clip).unwrap(),
            changed
        );
        editor.undo();
        let undone = editor.session().clip_performance_slots(clip).unwrap();
        assert_eq!(undone[0].transform, undone[1].transform);
        editor.redo();
        editor
            .performance_session()
            .set_performance_slot_enabled(clip, first, false)
            .unwrap();
        editor
            .performance_session()
            .move_performance_slot(clip, second, -1)
            .unwrap();
        let expected = editor
            .session()
            .clip_performance_slots(clip)
            .unwrap()
            .to_vec();
        assert_eq!(expected[0], changed[1]);
        assert!(!expected[1].enabled);
        editor.save().unwrap();
        let mut desktop = Session::new(SessionOptions::headless()).unwrap();
        desktop.open(editor.document()).unwrap();
        assert_eq!(desktop.clip_performance_slots(clip).unwrap(), expected);
        assert_eq!(desktop.midi_clip(clip).unwrap().notes, notes);
        desktop.remove_performance_slot(clip, second).unwrap();
        desktop.save(editor.document()).unwrap();
        let reopened =
            Editor::open_document(editor.document(), SessionOptions::headless()).unwrap();
        assert_eq!(
            reopened.session().clip_performance_slots(clip).unwrap(),
            &expected[1..]
        );
    }

    #[test]
    fn bypassed_drum_writer_retains_order_and_settings_on_desktop() {
        use auris_i18n::Language;
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        editor.toggle(0, 36).unwrap();
        let clip = editor.roll_clip().unwrap();
        let scope = NoteTransform::ForDrumVoice {
            voice: "kick".into(),
            transforms: vec![
                NoteTransform::Gate { amount: 0.5 },
                NoteTransform::Swing {
                    percent: 62,
                    subdivision: Subdivision::Sixteenth,
                },
            ],
        };
        editor
            .performance_session()
            .set_clip_transforms(clip, vec![scope.clone()])
            .unwrap();
        let slot = &editor.session().clip_performance_slots(clip).unwrap()[0];
        assert_eq!(
            labels::drum_contents(Language::Japanese, slot),
            ["1. 音の長さ（ゲート）", "2. スイング"]
        );
        assert_eq!(
            labels::drum_contents(Language::English, slot),
            ["1. Note Length", "2. Swing"]
        );
        let id = slot.id;
        let session = editor.performance_session();
        session
            .set_performance_slot_enabled(clip, id, false)
            .unwrap();
        session
            .add_performance_slot(clip, PerformanceKind::Gate)
            .unwrap();
        session.move_performance_slot(clip, id, 1).unwrap();
        editor.save().unwrap();
        let mut desktop = Session::new(SessionOptions::headless()).unwrap();
        desktop.open(editor.document()).unwrap();
        let saved = &desktop.clip_performance_slots(clip).unwrap()[1];
        assert_eq!(saved.id, id);
        assert!(!saved.enabled);
        assert_eq!(saved.transform, scope);
    }

    #[test]
    fn freezing_only_bypassed_processors_preserves_notes_and_undo_restores_the_chain() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let session = editor.performance_session();
        session
            .set_clip_transforms(clip, vec![NoteTransform::Gate { amount: 0.5 }])
            .unwrap();
        let slot = session.clip_performance_slots(clip).unwrap()[0].id;
        session
            .set_performance_slot_enabled(clip, slot, false)
            .unwrap();
        let before = session.clip_performance_slots(clip).unwrap().to_vec();
        let notes = session.midi_clip(clip).unwrap().notes.clone();
        assert!(session.clip_transforms(clip).unwrap().is_empty());
        editor.freeze_performance(clip).unwrap();
        assert!(
            editor
                .session()
                .clip_performance_slots(clip)
                .unwrap()
                .is_empty()
        );
        assert_eq!(editor.session().midi_clip(clip).unwrap().notes, notes);
        editor.undo();
        assert_eq!(
            editor.session().clip_performance_slots(clip).unwrap(),
            before
        );
    }

    #[test]
    fn drum_picker_excludes_melodic_only_processors() {
        assert_eq!(
            labels::available(false).collect::<Vec<_>>(),
            PerformanceKind::ALL
        );
        assert!(!labels::available(true).any(|kind| matches!(
            kind,
            PerformanceKind::Pitch | PerformanceKind::Harmonize | PerformanceKind::Arpeggiate
        )));
        assert_eq!(
            labels::available(true).count() + 3,
            PerformanceKind::ALL.len()
        );
    }
}
