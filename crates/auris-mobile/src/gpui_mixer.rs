use auris_session::prelude::{EffectSlotId, ParamTarget, Session, TrackId};

use crate::{
    editor::Editor,
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    controls::{history_controls, parameter_row},
};

fn navigate(
    id: &'static str,
    label: &'static str,
    target: Panel,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    button(id, label).on_click(cx.listener(move |view, _, _, cx| view.show_panel(target, cx)))
}

fn owner_for(master: bool, editor: &Editor) -> Option<TrackId> {
    (!master).then(|| editor.track())
}

fn strip_name(editor: &Editor, owner: Option<TrackId>) -> String {
    owner.map_or_else(
        || "Master".into(),
        |id| {
            editor
                .track_rows()
                .find(|track| track.id == id)
                .map_or_else(|| "Track".into(), |track| track.name.to_owned())
        },
    )
}

pub(super) fn mixer_controls(
    editor: &Editor,
    master: bool,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let owner = owner_for(master, editor);
    let Some(strip) = editor.strip(owner) else {
        return div();
    };
    let gain = owner.map_or(ParamTarget::MasterGain, ParamTarget::TrackGain);
    let pan = owner.map_or(ParamTarget::MasterPan, ParamTarget::TrackPan);
    let mute = strip.mute;
    let solo = strip.solo;
    let targets = [(gain, strip.gain_db), (pan, strip.pan)];
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button("mixer-owner", if master { "Track mixer" } else { "Master" }).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.master_mixer = !view.master_mixer;
                            view.parameter_preview = None;
                            cx.notify();
                        }),
                    ),
                )
                .child(navigate("mixer-inserts", "Effects", Panel::Effects, cx))
                .child(history_controls(cx)),
        )
        .child(strip_name(editor, owner))
        .children(targets.map(|(target, value)| {
            let descriptor = Session::mixer_descriptor(target).expect("built-in mixer descriptor");
            parameter_row(target, descriptor, value, preview, cx)
        }))
        .children(owner.map(|_| {
            div()
                .flex()
                .gap(px(6.))
                .child(
                    button("mute", "Mute")
                        .bg(rgb(if mute { 0x26635f } else { 0x354760 }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.set_mute(!mute), cx)
                        })),
                )
                .child(
                    button("solo", "Solo")
                        .bg(rgb(if solo { 0x26635f } else { 0x354760 }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.set_solo(!solo), cx)
                        })),
                )
        }))
}

pub(super) fn effect_chain(editor: &Editor, master: bool, cx: &Context<PianoRoll>) -> Div {
    let owner = owner_for(master, editor);
    let effects = editor
        .strip(owner)
        .map_or(&[][..], |strip| strip.effects.as_slice());
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(navigate("effects-back", "Mixer", Panel::Mixer, cx))
                .child(navigate("add-effect", "+ Effect", Panel::EffectCatalog, cx))
                .child(history_controls(cx)),
        )
        .child(strip_name(editor, owner))
        .children(effects.is_empty().then_some("No effects"))
        .children(effects.iter().enumerate().map(|(index, effect)| {
            let slot = effect.id;
            let enabled = effect.enabled;
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .child(
                    button(("effect", slot.0 as usize), editor.insert_name(effect))
                        .w_full()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.effect_in_editor = Some((owner, slot));
                            view.show_panel(Panel::EffectParameters, cx);
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            button(
                                ("bypass", slot.0 as usize),
                                if enabled { "Bypass" } else { "Enable" },
                            )
                            .bg(rgb(if enabled { 0x354760 } else { 0x765139 }))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.edit(
                                        |editor| editor.enable_insert(owner, slot, !enabled),
                                        cx,
                                    );
                                },
                            )),
                        )
                        .children(
                            [
                                ("Up", -1, index > 0),
                                ("Down", 1, index + 1 < effects.len()),
                            ]
                            .into_iter()
                            .filter(|(_, _, available)| *available)
                            .map(|(label, delta, _)| {
                                button((label, slot.0 as usize), label).on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.edit(
                                            |editor| editor.reorder_insert(owner, slot, delta),
                                            cx,
                                        );
                                    },
                                ))
                            }),
                        )
                        .child(button(("remove", slot.0 as usize), "Remove").on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.remove_insert(owner, slot), cx);
                            }),
                        )),
                )
        }))
}

pub(super) fn effect_catalog(editor: &Editor, master: bool, cx: &Context<PianoRoll>) -> Div {
    let owner = owner_for(master, editor);
    let mut effects = editor.effects();
    effects.sort_by(|a, b| a.1.cmp(&b.1));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(navigate("catalog-back", "Effects", Panel::Effects, cx))
        .children(effects.into_iter().enumerate().map(|(index, (id, name))| {
            button(("catalog-effect", index), name)
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.add_insert(owner, &id), cx);
                    if view.message.is_none() {
                        view.show_panel(Panel::Effects, cx);
                    }
                }))
        }))
}

pub(super) fn effect_editor(
    editor: &mut Editor,
    insert: Option<(Option<TrackId>, EffectSlotId)>,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = div().flex().flex_col().gap(px(8.)).child(
        div()
            .flex()
            .gap(px(6.))
            .child(navigate("insert-back", "Effects", Panel::Effects, cx))
            .child(history_controls(cx)),
    );
    let Some((track, slot)) = insert else {
        return panel;
    };
    match editor.insert_parameters(track, slot) {
        Ok((name, parameters)) => panel
            .child(name)
            .children(
                parameters
                    .is_empty()
                    .then_some("This effect has no parameters"),
            )
            .children(parameters.into_iter().map(|(descriptor, value)| {
                let target = ParamTarget::Effect {
                    track,
                    slot,
                    param: descriptor.id,
                };
                parameter_row(target, descriptor, value, preview, cx)
            })),
        Err(error) => panel.child(error.to_string()),
    }
}
