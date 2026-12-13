use super::ui_language;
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

pub(super) fn harmony_controls(editor: &Editor, cx: &Context<PianoRoll>) -> Div {
    let harmony = editor.harmony();
    let signatures = editor.signatures();
    let chords = harmony.chords.points();
    let actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button("harmony-back", t(TextKey::MenuArrangement))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx))),
        )
        .child(history_controls(cx));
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
                t(TextKey::MenuWriteProgression).to_owned(),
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

pub(super) fn harmony_lanes(
    editor: &Editor,
    (from, to): (Ticks, Ticks),
    key_width: Pixels,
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
    let fraction = |at: Ticks| (at - from).raw() as f32 / (to - from).raw() as f32;
    let key_lane = div()
        .relative()
        .flex_1()
        .h(px(24.))
        .bg(rgb(0x202632))
        .children(keys.iter().enumerate().map(|(index, &(starts, at, key))| {
            let ends = keys.get(index + 1).map_or(to, |&(tick, _, _)| tick);
            lane_block(
                fraction(starts),
                fraction(ends),
                auris_i18n::audio::key_name(&key.to_text(), ui_language()),
                0x354760,
            )
            .id(("harmony-key-block", index))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit_harmony_value(HarmonyKind::Key, at, cx);
            }))
        }));
    let chord_lane = div()
        .relative()
        .flex_1()
        .h(px(27.))
        .bg(rgb(0x292e39))
        .children(
            harmony
                .events_in(from, to, editor.signatures())
                .into_iter()
                .enumerate()
                .map(|(index, event)| {
                    let at = harmony.chords.change_at(event.start).unwrap_or(event.start);
                    lane_block(
                        fraction(event.start),
                        fraction(event.end()),
                        event.name(),
                        0x26635f,
                    )
                    .id(("harmony-chord-block", index))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_harmony_value(HarmonyKind::Chord, at, cx);
                    }))
                }),
        );
    let label = |text| {
        div()
            .w(key_width)
            .flex_shrink_0()
            .text_size(px(12.))
            .pt(px(4.))
            .child(text)
    };
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .child(label(t(TextKey::CmdShowKeyLane)))
                .child(key_lane),
        )
        .child(
            div()
                .flex()
                .child(label(t(TextKey::CmdShowChordLane)))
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
        .border_color(rgb(0x171b24))
        .bg(rgb(color))
        .flex()
        .items_center()
        .text_size(px(12.))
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
            t(TextKey::HintPosition),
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
            HarmonyKind::Key => (t(TextKey::HintKey), harmony.key_at(at).to_text()),
            HarmonyKind::Chord => (
                t(TextKey::SetChordTitle),
                harmony
                    .numeral_at(at)
                    .map_or_else(String::new, |numeral| numeral.to_text()),
            ),
            HarmonyKind::Progression => (t(TextKey::HintProgression), "| I | IV V |".to_owned()),
        };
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
