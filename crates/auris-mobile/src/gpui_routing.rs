use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::{Key, messages};
use auris_session::prelude::{EffectSlotId, Output, ParamTarget, Session, Tap, TrackId};

use crate::{
    editor::{Editor, RoutingChange},
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    controls::{history_controls, parameter_row},
    mixer_routing_ui::{destination_name, output_choices, output_summary, sidechain_choices},
};

pub(super) fn add_bus_button(
    access: Option<&super::access::Frame>,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    super::access::control(
        access,
        button("add-bus", Key::MenuNewBusTrack.get(ui_language())),
        Key::MenuNewBusTrack as usize,
        Key::MenuNewBusTrack.get(ui_language()).to_owned(),
        false,
        cx,
        |view, cx| {
            view.edit(
                |editor| {
                    let name = messages::new_bus_name(ui_language(), editor.track_rows().len() + 1);
                    editor.add_bus_track(name);
                    Ok(())
                },
                cx,
            );
            view.master_mixer = false;
            view.parameter_preview = None;
        },
    )
}

pub(super) fn output_button(
    nav: &super::Navigation,
    editor: &Editor,
    track: TrackId,
    cx: &Context<PianoRoll>,
) -> Div {
    let project = editor.project();
    let outputs = project.track(track).map_or(&[][..], |track| &track.outputs);
    let summary = output_summary(project, outputs, ui_language());
    let title = Key::OutputShort.get(ui_language());
    div().flex().items_center().gap(px(8.)).child(title).child(
        nav.bind(
            button("mixer-output-picker", summary.clone())
                .min_w_0()
                .flex_1()
                .truncate(),
            Key::OutputShort as usize,
            &format!("{title} · {summary}"),
            false,
            cx,
            |view, cx| view.show_panel(Panel::Routing, cx),
        ),
    )
}

pub(super) fn routing_controls(
    editor: &Editor,
    back: Panel,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = routing_panel(back, cx);
    let track_id = editor.track();
    let Some(track) = editor.project().track(track_id) else {
        return panel;
    };
    panel
        .child(track.name.clone())
        .child(Panel::Routing.label())
        .children(
            output_choices(editor.session(), track_id, ui_language())
                .enumerate()
                .map(|(index, choice)| {
                    let row = checked_button(
                        ("output-destination", index),
                        &choice.label,
                        choice.checked,
                    );
                    if choice.enabled {
                        row.on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(
                                |editor| {
                                    editor.change_routing(
                                        track_id,
                                        RoutingChange::Destination(choice.to),
                                    )
                                },
                                cx,
                            );
                        }))
                    } else {
                        row.opacity(0.45)
                    }
                }),
        )
        .children(
            track
                .outputs
                .iter()
                .copied()
                .enumerate()
                .map(|(index, output)| {
                    output_controls(editor, track_id, index, output, preview, cx)
                }),
        )
}

fn output_controls(
    editor: &Editor,
    track: TrackId,
    index: usize,
    output: Output,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    let Output { to, gain_db, tap } = output;
    let target = ParamTarget::Output { track, to, tap };
    let mut descriptor = Session::mixer_descriptor(target).expect("mixer output descriptor");
    descriptor.name = Key::OutputLevel.get(ui_language()).into();
    let before_fader = tap == Tap::PreFader;
    div()
        .id(("routing-output", index))
        .flex()
        .flex_col()
        .gap(px(6.))
        .border_t_1()
        .border_color(rgb(palette().border))
        .pt(px(8.))
        .child(output_label(editor, output))
        .child(parameter_row(target, descriptor, gain_db, preview, cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    checked_button(
                        ("output-tap", index),
                        Key::MenuOutputPreFader.get(ui_language()),
                        before_fader,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| {
                                editor.change_routing(track, RoutingChange::SwitchTap(to, tap))
                            },
                            cx,
                        );
                    })),
                )
                .child(
                    button(
                        ("remove-output", index),
                        Key::MenuRemoveOutput.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| editor.change_routing(track, RoutingChange::Remove(to, tap)),
                            cx,
                        );
                    })),
                )
                .child(
                    button(
                        ("output-automation", index),
                        Key::MenuAutomate.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.show_automation_lane(target, cx)),
                    ),
                ),
        )
}

fn output_label(editor: &Editor, output: Output) -> String {
    let name = destination_name(editor.project(), output.to, ui_language());
    if output.tap == Tap::PreFader {
        format!("{name} · {}", Key::OutputPreFaderMark.get(ui_language()))
    } else {
        name
    }
}

pub(super) fn output_automation_choices(
    editor: &Editor,
    track: TrackId,
) -> impl Iterator<Item = (ParamTarget, String)> + '_ {
    editor
        .project()
        .track(track)
        .into_iter()
        .flat_map(move |entry| {
            entry.outputs.iter().copied().map(move |output| {
                let target = ParamTarget::Output {
                    track,
                    to: output.to,
                    tap: output.tap,
                };
                (
                    target,
                    format!(
                        "{} · {}",
                        Key::OutputLevel.get(ui_language()),
                        output_label(editor, output)
                    ),
                )
            })
        })
}

pub(super) fn sidechain_button(
    editor: &mut Editor,
    track: Option<TrackId>,
    slot: EffectSlotId,
    cx: &Context<PianoRoll>,
) -> Option<Stateful<Div>> {
    if !editor.supports_sidechain(track, slot) {
        return None;
    }
    let name = editor
        .session()
        .effect_sidechain(track, slot)
        .and_then(|source| editor.project().track(source))
        .map(|source| source.name.as_str())
        .unwrap_or_else(|| Key::MenuSidechainNone.get(ui_language()));
    Some(
        button(
            "effect-sidechain-picker",
            format!("{} · {name}", Key::MenuSidechain.get(ui_language())),
        )
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::EffectSidechain, cx))),
    )
}

pub(super) fn sidechain_controls(
    editor: &Editor,
    insert: Option<(Option<TrackId>, EffectSlotId)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = routing_panel(Panel::EffectParameters, cx).child(Panel::EffectSidechain.label());
    let Some((track, slot)) =
        insert.filter(|(track, slot)| editor.session().effect_enabled(*track, *slot).is_some())
    else {
        return panel;
    };
    panel.children(
        sidechain_choices(editor.session(), track, slot, ui_language())
            .enumerate()
            .map(|(index, choice)| {
                checked_button(("sidechain-source", index), &choice.label, choice.checked).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| editor.set_sidechain(track, slot, choice.source),
                            cx,
                        );
                        if view.message.is_none() {
                            view.show_panel(Panel::EffectParameters, cx);
                        }
                    }),
                )
            }),
    )
}

fn checked_button(id: (&'static str, usize), label: &str, checked: bool) -> Stateful<Div> {
    button(id, "")
        .gap(px(8.))
        .bg(rgb(if checked {
            palette().selected
        } else {
            palette().raised
        }))
        .child(
            div()
                .w(px(16.))
                .flex_shrink_0()
                .child(if checked { "✓" } else { "" }),
        )
        .child(div().min_w_0().truncate().child(label.to_owned()))
}

fn routing_panel(back: Panel, cx: &Context<PianoRoll>) -> Div {
    div().flex().flex_col().gap(px(8.)).child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("routing-back", back.label())
                    .on_click(cx.listener(move |view, _, _, cx| view.show_panel(back, cx))),
            )
            .child(history_controls(cx)),
    )
}
