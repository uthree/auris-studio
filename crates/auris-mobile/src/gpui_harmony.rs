use super::ui_language;
use crate::gpui_roll::palette;
use auris_i18n::Key as TextKey;

fn t(key: TextKey) -> &'static str {
    key.get(ui_language())
}

use auris_session::prelude::{SignatureMap, Ticks};

use crate::{
    editor::Editor,
    gpui::{Context, Div, Pixels, div, prelude::*, px, relative, rgb},
};

use super::{
    Panel, PianoRoll, button, controls::history_controls, transport_position::format_position,
};

#[derive(Clone, Copy)]
enum HarmonyKind {
    Key,
    Chord,
    #[cfg(target_os = "android")]
    Progression,
}

pub(super) fn harmony_controls(
    editor: &Editor,
    progression_at: Option<Ticks>,
    cx: &Context<PianoRoll>,
) -> Div {
    let harmony = editor.harmony();
    let signatures = editor.signatures();
    use super::progression_ui::{clear_end, progression_choices, progression_target};
    if let Some(at) = progression_at {
        let (from, bars) = progression_target(
            editor.loop_region(),
            editor.session().snap_harmony(at),
            signatures,
        );
        let to = clear_end(from, bars, signatures);
        let start = format_position(from, signatures);
        let range = format!("{} – {}", start, format_position(to, signatures));
        let target = if bars == 0 { start } else { range.clone() };
        let mut choices = div().flex().flex_wrap().gap(px(6.));
        for (index, (name, label)) in progression_choices(ui_language()).enumerate() {
            choices = choices.child(button(("progression", index), label).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.arrangement.progression_at = None;
                    view.edit(
                        |editor| editor.apply_progression(Some(name), from, bars, to),
                        cx,
                    );
                },
            )));
        }
        let mut picker = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                button("close-progressions", t(TextKey::WorkshopBack)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.arrangement.progression_at = None;
                        cx.notify();
                    },
                )),
            )
            .child(format!("{} · {}", t(TextKey::MenuWriteProgression), target))
            .child(choices);
        if harmony.chord_at(from).is_some()
            || harmony
                .chords
                .points()
                .iter()
                .any(|point| point.tick >= from && point.tick < to)
        {
            picker = picker.child(
                button(
                    "clear-progressions",
                    format!("{} · {}", t(TextKey::MenuClearHarmony), range),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.arrangement.progression_at = None;
                    view.edit(|editor| editor.apply_progression(None, from, bars, to), cx);
                })),
            );
        }
        return picker;
    }
    let chords = harmony.chords.points();
    let actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button("harmony-back", t(TextKey::MenuArrangement))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx))),
        )
        .child(history_controls(cx))
        .child(
            button("tuning", t(TextKey::TuningTitle)).on_click(cx.listener(|view, _, _, cx| {
                view.arrangement.tuning_open = true;
                cx.notify();
            })),
        );
    let key_actions = div()
        .flex()
        .items_center()
        .justify_between()
        .child(t(TextKey::CmdShowKeyLane));
    let chord_actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .items_center()
        .justify_between()
        .child(t(TextKey::CmdShowChordLane));
    #[cfg(target_os = "android")]
    let key_actions = key_actions.child(add_button(
        "add-key",
        format!("+ {}", t(TextKey::CmdShowKeyLane)),
        HarmonyKind::Key,
        cx,
    ));
    let chord_actions = chord_actions.child(
        button("progression-picker", t(TextKey::MenuWriteProgression)).on_click(cx.listener(
            |view, _, _, cx| {
                let Ok(editor) = &view.editor else {
                    return;
                };
                let at = view
                    .playhead
                    .unwrap_or_else(|| editor.signatures().bar_start(view.arrangement.first_bar()));
                #[cfg(target_os = "android")]
                if progression_target(editor.loop_region(), at, editor.signatures()).1 == 0 {
                    view.request_harmony_position(
                        at,
                        |view, at, cx| {
                            view.arrangement.progression_at = Some(at);
                            cx.notify();
                        },
                        cx,
                    );
                    return;
                }
                view.arrangement.progression_at = Some(at);
                cx.notify();
            },
        )),
    );
    #[cfg(target_os = "android")]
    let chord_actions = chord_actions.child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(add_button(
                "add-chord",
                format!("+ {}", t(TextKey::CurrentChord)),
                HarmonyKind::Chord,
                cx,
            ))
            .child(add_button(
                "add-progression",
                t(TextKey::MobileTypeProgression).to_owned(),
                HarmonyKind::Progression,
                cx,
            )),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(actions)
        .child(key_actions)
        .children(
            harmony
                .keys
                .points()
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    let at = point.tick;
                    harmony_row(at, signatures)
                        .child(
                            button(
                                ("key-value", index),
                                auris_i18n::audio::key_name(&point.key.to_text(), ui_language()),
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.edit_harmony_value(HarmonyKind::Key, at, cx);
                                },
                            )),
                        )
                        .children((at != Ticks::ZERO).then(|| {
                            button(("remove-key", index), t(TextKey::MenuRemove)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.remove_harmony_key(at), cx);
                                }),
                            )
                        }))
                }),
        )
        .child(chord_actions)
        .children(chords.is_empty().then_some(t(TextKey::AnalysisNoChord)))
        .children(chords.iter().enumerate().map(|(index, point)| {
            let at = point.tick;
            let caption = point.chord.map_or_else(
                || t(TextKey::AnalysisNoChord).to_string(),
                |numeral| format!("{}  ({numeral})", numeral.name_in(harmony.key_at(at))),
            );
            let row = harmony_row(at, signatures)
                .when(point.chord.is_some(), |row| {
                    row.child(
                        button(("audition-chord", index), t(TextKey::PhysicalAudition)).on_click(
                            cx.listener(move |view, _, _, cx| view.audition_chord(at, false, cx)),
                        ),
                    )
                })
                .child(
                    button(("chord-value", index), caption).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit_harmony_value(HarmonyKind::Chord, at, cx);
                        },
                    )),
                )
                .child(
                    button(("remove-chord", index), t(TextKey::MenuRemove)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(|editor| editor.remove_harmony_chord(at), cx);
                        },
                    )),
                );
            #[cfg(target_os = "android")]
            let row = row.child(
                button(("move-chord", index), t(TextKey::EditMoveChord))
                    .on_click(cx.listener(move |view, _, _, cx| view.move_harmony_chord(at, cx))),
            );
            row
        }))
}

fn harmony_row(at: Ticks, signatures: &SignatureMap) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .child(div().min_w(px(70.)).child(format_position(at, signatures)))
}

#[cfg(target_os = "android")]
fn add_button(
    id: &'static str,
    label: String,
    kind: HarmonyKind,
    cx: &Context<PianoRoll>,
) -> crate::gpui::Stateful<Div> {
    button(id, label).on_click(cx.listener(move |view, _, _, cx| view.add_harmony(kind, cx)))
}

/// Visible time span and transient chord markers shared by both lane layouts.
#[derive(Clone, Copy)]
pub(super) struct HarmonyWindow {
    pub(super) from: Ticks,
    pub(super) to: Ticks,
    pub(super) sounding: Option<Ticks>,
    pub(super) preview: Option<Ticks>,
}

pub(super) fn harmony_lanes(
    editor: &Editor,
    HarmonyWindow {
        from,
        to,
        sounding,
        preview,
    }: HarmonyWindow,
    key_width: Pixels,
    listen: bool,
    show_keys: bool,
    cx: &Context<PianoRoll>,
) -> Div {
    let harmony = editor.harmony();
    let key_points = harmony.keys.changes_in(from, to);
    let mut keys = Vec::with_capacity(key_points.len() + 1);
    keys.push((from, harmony.keys.change_at(from), harmony.key_at(from)));
    keys.extend(
        key_points
            .iter()
            .filter(|point| point.tick > from)
            .map(|point| (point.tick, point.tick, point.key)),
    );
    let fraction = move |at: Ticks| (at - from).raw() as f32 / (to - from).raw() as f32;
    let key_lane = div()
        .relative()
        .flex_1()
        .min_h(px(24.))
        .h(crate::gpui::rems(24. / 16.))
        .bg(rgb(palette().background))
        .children(keys.iter().enumerate().map(|(index, &(starts, at, key))| {
            let ends = keys.get(index + 1).map_or(to, |&(tick, _, _)| tick);
            lane_block(
                fraction(starts),
                fraction(ends),
                auris_i18n::audio::key_name(&key.to_text(), ui_language()),
                palette().raised,
            )
            .id(("harmony-key-block", index))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit_harmony_value(HarmonyKind::Key, at, cx);
            }))
        }));
    let chord_lane = div()
        .id("harmony-chord-lane")
        .relative()
        .flex_1()
        .min_h(px(27.))
        .h(crate::gpui::rems(27. / 16.))
        .bg(rgb(palette().surface))
        .children(
            harmony
                .events_in(from, to, editor.signatures())
                .into_iter()
                .enumerate()
                .map(|(index, event)| {
                    let fill = palette().chord_fill(
                        event.numeral.degree,
                        sounding.is_some_and(|tick| tick >= event.start && tick < event.end()),
                    );
                    let handle =
                        !listen && harmony.chords.change_at(event.start) == Some(event.start);
                    lane_block(
                        fraction(event.start),
                        fraction(event.end()),
                        event.name(),
                        fill,
                    )
                    .rounded(px(3.))
                    .text_color(rgb(super::canvas_ink(rgb(fill).into())))
                    .id(("harmony-chord-block", index))
                    .when(handle, |block| {
                        block.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(px(5.))
                                .rounded(px(3.))
                                .bg(rgb(palette().chord_color(event.numeral.degree))),
                        )
                    })
                }),
        )
        .children(
            preview
                .filter(|tick| *tick >= from && *tick < to)
                .map(|tick| {
                    div()
                        .absolute()
                        .left(relative(fraction(tick)))
                        .top_0()
                        .h_full()
                        .w(px(2.))
                        .bg(rgb(palette().accent_text))
                }),
        );
    let chord_lane = if listen {
        use super::pointer_input::{Pointer, pointer_input};
        pointer_input(chord_lane, cx, move |view, area, phase, pos, cx| {
            match phase {
                Pointer::Start => {
                    if view.release_audition() {
                        cx.notify();
                    }
                    view.arrangement.chord_sweep = true;
                }
                Pointer::Move if view.arrangement.chord_sweep => {}
                Pointer::End if view.arrangement.chord_sweep => {
                    view.arrangement.chord_sweep = false;
                    view.end_chord_sweep();
                    return;
                }
                Pointer::Cancel if view.arrangement.chord_sweep => {
                    view.arrangement.chord_sweep = false;
                    if view.release_audition() {
                        cx.notify();
                    }
                    return;
                }
                _ => return,
            }
            if !area.contains(&pos) {
                if view.release_audition() {
                    cx.notify();
                }
                return;
            }
            let fraction = (pos.x - area.origin.x) / area.size.width.max(px(1.));
            let tick = from + Ticks((fraction * (to - from).raw() as f32).floor() as i64);
            view.audition_chord(tick.min(to - Ticks(1)), true, cx);
        })
    } else {
        use super::pointer_input::{Pointer, scrolling_input};
        use super::ruler_labels::ChordPress;
        scrolling_input(chord_lane, cx, None, move |view, area, phase, pos, cx| {
            let last = view.arrangement.chord_press.take();
            let Ok(editor) = &view.editor else { return };
            let revision = editor.session().revision();
            let x = f32::from(pos.x - area.origin.x);
            let width = f32::from(area.size.width).max(1.);
            let scale = (to - from).raw() as f32 / width;
            #[cfg(target_os = "android")]
            if view.is_recording() {
                return;
            }
            match phase {
                Pointer::Start => {
                    let tick = from + Ticks((x * scale).floor() as i64);
                    let harmony = editor.harmony();
                    if harmony.chord_at(tick).is_some()
                        && let Some(at) = harmony.chords.change_at(tick)
                    {
                        let edge =
                            (harmony.keys.change_at(tick) <= at).then(|| fraction(at) * width);
                        view.arrangement.chord_press = Some(ChordPress::new(at, revision, x, edge));
                    }
                }
                Pointer::Move | Pointer::End => {
                    let Some(mut press) = last else { return };
                    if revision != press.revision || !area.contains(&pos) {
                        cx.notify();
                        return;
                    }
                    press.update(x, scale, |tick| editor.session().snap_harmony(tick));
                    if matches!(phase, Pointer::Move) {
                        view.arrangement.chord_press = Some(press);
                    } else if press.tap() {
                        view.edit_harmony_value(HarmonyKind::Chord, press.at, cx);
                    } else if let Some(target) = press.preview.filter(|t| *t != press.at) {
                        view.edit(|editor| editor.move_harmony_chord(press.at, target), cx);
                    }
                    cx.notify();
                }
                Pointer::Cancel => cx.notify(),
            }
        })
    };
    let label = |text| {
        div()
            .w(key_width)
            .flex_shrink_0()
            .text_size(crate::gpui::rems(0.75))
            .flex()
            .items_center()
            .child(div().min_w_0().truncate().child(text))
    };
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(3.))
        .children(show_keys.then(|| {
            div()
                .flex()
                .child(label(t(TextKey::CmdShowKeyLane)))
                .child(key_lane)
        }))
        .child(
            div()
                .flex()
                .child(
                    label(t(if listen {
                        TextKey::PhysicalAudition
                    } else {
                        TextKey::CmdShowChordLane
                    }))
                    .id("chord-lane-listen")
                    .bg(rgb(if listen {
                        palette().selected
                    } else {
                        palette().raised
                    }))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.release_audition();
                        view.arrangement.chord_sweep = false;
                        view.arrangement.listen_chords = !view.arrangement.listen_chords;
                        cx.notify();
                    })),
                )
                .child(chord_lane),
        )
}

fn lane_block(from: f32, to: f32, name: String, color: u32) -> Div {
    div()
        .absolute()
        .left(relative(from))
        .w(relative(to - from))
        .h_full()
        .overflow_hidden()
        .border_l_1()
        .border_color(rgb(palette().background))
        .bg(rgb(color))
        .flex()
        .items_center()
        .text_size(crate::gpui::rems(0.75))
        .child(div().min_w_0().truncate().px(px(5.)).child(name))
}

#[cfg(target_os = "android")]
impl PianoRoll {
    fn request_harmony_position(
        &mut self,
        initial: Ticks,
        choose: impl FnOnce(&mut Self, Ticks, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        use super::transport_position::parse_position;

        let Ok(editor) = &self.editor else {
            return;
        };
        let position = format_position(initial, editor.signatures());
        let shown = position.clone();
        self.request_text(
            TextKey::HintPosition,
            &position,
            move |view, text, cx| {
                let Ok(editor) = &view.editor else {
                    return;
                };
                let at = if text.trim() == shown {
                    Some(initial)
                } else {
                    parse_position(text, editor.signatures())
                };
                if let Some(at) = at {
                    choose(view, at, cx);
                } else {
                    view.message =
                        Some(auris_i18n::messages::not_a_position(ui_language(), text).into());
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn add_harmony(&mut self, kind: HarmonyKind, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else {
            return;
        };
        let at = self
            .playhead
            .unwrap_or_else(|| editor.signatures().bar_start(self.arrangement.first_bar()));
        self.request_harmony_position(
            at,
            move |view, tick, cx| {
                view.edit_harmony_value(kind, tick, cx);
            },
            cx,
        );
    }

    fn move_harmony_chord(&mut self, from: Ticks, cx: &mut Context<Self>) {
        self.request_harmony_position(
            from,
            move |view, to, cx| view.edit(|editor| editor.move_harmony_chord(from, to), cx),
            cx,
        );
    }

    fn edit_harmony_value(&mut self, kind: HarmonyKind, at: Ticks, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else {
            return;
        };
        let harmony = editor.harmony();
        let (title, initial) = match kind {
            HarmonyKind::Key => (TextKey::HintKey, harmony.key_at(at).to_text()),
            HarmonyKind::Chord => (
                TextKey::SetChordTitle,
                harmony
                    .numeral_at(at)
                    .map_or_else(String::new, |numeral| numeral.to_text()),
            ),
            HarmonyKind::Progression => (TextKey::HintProgression, "| I | IV V |".to_owned()),
        };
        if matches!(kind, HarmonyKind::Chord) {
            use std::sync::atomic::{AtomicI32, Ordering};
            static NEXT: AtomicI32 = AtomicI32::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let key = harmony.key_at(editor.session().snap_harmony(at));
            let request = crate::gpui_text_input::request_chord(&initial, id);
            if request.is_ok() {
                self.midi.begin_chord(id, key);
            }
            self.await_text(
                request,
                move |view, text, cx| {
                    view.edit(|editor| editor.set_harmony_chord(at, text), cx);
                },
                cx,
            );
            return;
        }
        self.request_editor_text(
            title,
            &initial,
            move |editor, text| match kind {
                HarmonyKind::Key => editor.set_harmony_key(at, text),
                HarmonyKind::Chord => editor.set_harmony_chord(at, text),
                HarmonyKind::Progression => editor.stamp_harmony(at, text),
            },
            cx,
        );
    }
}

#[cfg(not(target_os = "android"))]
impl PianoRoll {
    fn edit_harmony_value(&mut self, _kind: HarmonyKind, _at: Ticks, cx: &mut Context<Self>) {
        self.show_panel(Panel::Harmony, cx);
    }
}
