//! Strip controls embedded in the shared signal-flow canvas.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::mixer_graph::MixerNode;
use auris_session::prelude::{CommentHost, EffectSlot, ParamTarget, Session, Tap};
use gpui_flow::FlowNode;

use crate::{
    editor::Editor,
    gpui::{
        AnyElement, Context, DispatchPhase, Div, ElementId, IntoElement, MouseButton, SharedString,
        Stateful, TouchDragEvent, TouchPhase, canvas, div, prelude::*, px, rgb,
    },
};

use super::{
    Panel, PianoRoll,
    menu::GraphMenu,
    mixer_note_ui::mixer_note,
    shared::{NODE_WIDTH, node_id, output_levels_shown, strip_of, strip_targets},
};
use crate::gpui_roll::{
    button, controls::slider_bar, meter_widget::MeterReading, mixer::scaled_level_meter,
    mixer_routing_ui::destination_name,
};

impl PianoRoll {
    pub(super) fn signal_flow_strip(
        &mut self,
        node: &FlowNode,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(flow) = &self.signal_flow else {
            return div().into_any_element();
        };
        let Some(identity) = flow
            .document
            .nodes
            .iter()
            .find(|id| node_id(**id) == node.id)
            .copied()
        else {
            return div().into_any_element();
        };
        let Ok(editor) = &self.editor else {
            return div().into_any_element();
        };
        let owner = identity.0;
        let project = editor.project();
        let Some(strip) = strip_of(project, owner) else {
            return div().into_any_element();
        };
        let scale = flow.state.read(cx).viewport.zoom;
        let track = owner.and_then(|id| project.track(id));
        let color = owner
            .and_then(|id| editor.track_rows().find(|row| row.id == id))
            .map_or(palette().accent, |row| row.color & 0xffffff);
        let (peaks, stereo, clipped) = editor.mixer_meter(owner);
        let gap = px(4. * scale);
        let mut card = div()
            .w(px(NODE_WIDTH * scale))
            .p(px(7. * scale))
            .gap(gap)
            .flex()
            .flex_col()
            .border_1()
            .rounded(px(5. * scale))
            .border_color(rgb(if node.selected {
                palette().accent
            } else {
                color
            }))
            .bg(rgb(palette().surface))
            .text_color(rgb(palette().text))
            .text_size(px(12. * scale))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    view.open_signal_menu(GraphMenu::Node(identity), cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(gap)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(palette().muted))
                            .child(node.label.clone()),
                    )
                    .child(tap_control(
                        "signal-node-menu-control",
                        menu_button("signal-node-menu", scale).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.open_signal_menu(GraphMenu::Node(identity), cx);
                            },
                        )),
                    )),
            )
            .children(
                strip
                    .effects
                    .iter()
                    .map(|effect| insert_row(editor, identity, effect, scale, cx)),
            )
            .child(tap_control(
                "graph-add-effect",
                card_button("add-effect", Key::MenuAddEffect.get(ui_language()), scale).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.open_signal_flow_strip(identity, Panel::EffectCatalog, cx);
                    }),
                ),
            ))
            .children(
                strip_targets(identity)
                    .into_iter()
                    .zip([strip.gain_db, strip.pan])
                    .map(|((target, label), value)| {
                        mixer_slider(
                            editor,
                            label.get(ui_language()),
                            target,
                            value,
                            scale,
                            self.parameter_preview,
                            cx,
                        )
                    }),
            );
        if let Some(track) = track {
            let (id, mute, solo) = (track.id, strip.mute, strip.solo);
            card = card.child(
                div()
                    .flex()
                    .gap(gap)
                    .child(tap_control(
                        "graph-mute-control",
                        card_button("mute", Key::MuteInitial.get(ui_language()), scale)
                            .bg(rgb(if mute {
                                palette().danger_soft()
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(
                                    |editor| {
                                        Ok(editor.mixer_session().set_track_mute(id, !mute)?)
                                    },
                                    cx,
                                );
                            })),
                    ))
                    .child(tap_control(
                        "graph-solo-control",
                        card_button("solo", Key::SoloInitial.get(ui_language()), scale)
                            .bg(rgb(if solo {
                                palette().warning_soft()
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(
                                    |editor| {
                                        Ok(editor.mixer_session().set_track_solo(id, !solo)?)
                                    },
                                    cx,
                                );
                            })),
                    )),
            );
        }
        card = card.child(scaled_level_meter(
            Key::MixerSignalLevel.get(ui_language()),
            MeterReading { peaks, stereo },
            clipped,
            scale,
        ));
        if let Some(track) = track {
            card = card.child(tap_control(
                "graph-routing-control",
                card_button("routing", Key::OutputShort.get(ui_language()), scale).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.open_signal_flow_strip(identity, Panel::Routing, cx);
                    }),
                ),
            ));
            if output_levels_shown(&track.outputs) {
                for output in &track.outputs {
                    let mut label = destination_name(project, output.to, ui_language());
                    if output.tap == Tap::PreFader {
                        label.push_str(" · ");
                        label.push_str(Key::OutputPreFaderMark.get(ui_language()));
                    }
                    card = card.child(mixer_slider(
                        editor,
                        label,
                        ParamTarget::Output {
                            track: track.id,
                            to: output.to,
                            tap: output.tap,
                        },
                        output.gain_db,
                        scale,
                        self.parameter_preview,
                        cx,
                    ));
                }
            }
        }
        let notes = editor.session().comments(CommentHost::Mixer(identity));
        card.children(notes.iter().map(|comment| {
            let id = comment.id;
            div()
                .flex()
                .items_start()
                .gap(gap)
                .child(
                    tap_control(
                        ("signal-note-control", id.0),
                        mixer_note(
                            &comment.text,
                            scale,
                            rgb(palette().warning).into(),
                            rgb(palette().raised).into(),
                            rgb(palette().text).into(),
                        )
                        .id(("signal-note", id.0))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, _, _, cx| {
                                cx.stop_propagation();
                                view.open_signal_menu(GraphMenu::Comment(identity, id), cx);
                            }),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_signal_comment(identity, Some(id), cx)
                        })),
                    )
                    .min_w_0()
                    .flex_1(),
                )
                .child(tap_control(
                    ("signal-comment-menu-control", id.0),
                    menu_button("signal-comment-menu", scale).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.open_signal_menu(GraphMenu::Comment(identity, id), cx);
                        },
                    )),
                ))
        }))
        .into_any_element()
    }
}

fn insert_row(
    editor: &Editor,
    identity: MixerNode,
    effect: &EffectSlot,
    scale: f32,
    cx: &Context<PianoRoll>,
) -> Div {
    let (slot, enabled) = (effect.id, effect.enabled);
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(2. * scale))
        .child(
            div()
                .flex()
                .gap(px(3. * scale))
                .child(
                    tap_control(
                        ("open-insert", slot.0),
                        card_button(
                            "open",
                            editor.insert_name(effect, crate::gpui_roll::ui_language()),
                            scale,
                        )
                        .w_full()
                        .min_w_0()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.effect_in_editor = Some((identity.0, slot));
                            view.open_signal_flow_strip(identity, Panel::EffectParameters, cx);
                        })),
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(tap_control(
                    ("toggle-insert", slot.0),
                    card_button("enabled", if enabled { "●" } else { "○" }, scale)
                        .bg(rgb(if enabled {
                            palette().selected
                        } else {
                            palette().raised
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(
                                |editor| editor.enable_insert(identity.0, slot, !enabled),
                                cx,
                            );
                        })),
                ))
                .child(tap_control(
                    ("manage-insert", slot.0),
                    card_button("manage", "…", scale).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.open_signal_flow_strip(identity, Panel::Effects, cx);
                        },
                    )),
                )),
        )
        .children(
            effect
                .sidechain
                .and_then(|id| editor.project().track(id))
                .map(|source| {
                    div()
                        .truncate()
                        .text_color(rgb(palette().muted))
                        .child(format!(
                            "{} ← {}",
                            Key::MenuSidechain.get(ui_language()),
                            source.name,
                        ))
                }),
        )
}

fn mixer_slider(
    editor: &Editor,
    label: impl Into<SharedString>,
    target: ParamTarget,
    stored: f32,
    scale: f32,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let Some(descriptor) = Session::mixer_descriptor(target) else {
        return div();
    };
    let value = preview
        .filter(|(active, _)| *active == target)
        .map_or(stored, |(_, value)| value);
    let label = div()
        .truncate()
        .text_color(rgb(palette().muted))
        .child(label.into());
    if editor.session().is_automated(target) {
        return div().child(label).child(descriptor.format(value));
    }
    let readout = descriptor.format(value);
    div().child(label).child(
        div()
            .id(format!("graph-slider-{target:?}"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(slider_bar(
                "value",
                target,
                descriptor,
                value,
                readout,
                crate::gpui_roll::controls::SliderSize::Graph(scale),
                cx,
            )),
    )
}

fn card_button(id: &'static str, label: impl Into<SharedString>, scale: f32) -> Stateful<Div> {
    button(id, "")
        .min_h_0()
        .px(px(5. * scale))
        .h(px(24. * scale))
        .child(div().truncate().child(label.into()))
}

fn menu_button(id: &'static str, scale: f32) -> Stateful<Div> {
    let size = px((24. * scale).min(42.));
    button(id, "⋯")
        .min_h_0()
        .px_0()
        .w(size)
        .h(size)
        .justify_center()
        .flex_shrink_0()
}

/// Give the button its normal synthesized tap while preventing the canvas from claiming it
/// as the start of a node drag.
fn tap_control(id: impl Into<ElementId>, button: Stateful<Div>) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(button)
        .child(
            canvas(
                |_, _, _| {},
                |bounds, (), window, _| {
                    window.on_mouse_event(move |event: &TouchDragEvent, dispatch, _, cx| {
                        if dispatch == DispatchPhase::Bubble
                            && event.phase == TouchPhase::Started
                            && bounds.contains(&event.start_position)
                        {
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}
