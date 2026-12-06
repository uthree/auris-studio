use std::{cell::Cell, rc::Rc};

use auris_session::prelude::{ParamDescriptor, ParamUnit};

use crate::gpui::{AnyElement, Context, Div, canvas, div, prelude::*, px, relative, rgb};

use super::{PianoRoll, button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Roll,
    Tracks,
    Sound,
    Parameters,
}

impl Panel {
    pub(super) const ALL: [Self; 4] = [Self::Roll, Self::Tracks, Self::Sound, Self::Parameters];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Roll => "Roll",
            Self::Tracks => "Tracks",
            Self::Sound => "Sound",
            Self::Parameters => "Parameters",
        }
    }
}

impl PianoRoll {
    pub(super) fn show_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.panel = panel;
        self.message = None;
        cx.notify();
    }

    pub(super) fn controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let content = div()
            .id(("controls", self.panel as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.));
        let Ok(editor) = &mut self.editor else {
            return content.into_any_element();
        };
        let content = match self.panel {
            Panel::Tracks => content
                .child(
                    div().flex().gap(px(6.)).children(
                        [
                            ("add-track", "+ Track", false),
                            ("add-drums", "+ Drums", true),
                        ]
                        .map(|(id, label, drum)| {
                            button(id, label).on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.add_track(drum), cx);
                            }))
                        }),
                    ),
                )
                .children(
                    editor
                        .track_names()
                        .enumerate()
                        .map(|(index, (name, selected))| {
                            button(("track", index), name.to_owned())
                                .w_full()
                                .flex_shrink_0()
                                .bg(rgb(if selected { 0x26635f } else { 0x354760 }))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.select(index as i32), cx);
                                }))
                        }),
                ),
            Panel::Sound => {
                let current = editor.current_instrument();
                content.children(editor.instruments().into_iter().enumerate().map(
                    |(index, (id, name))| {
                        let selected = current == Some(id.as_str());
                        button(("instrument", index), name)
                            .w_full()
                            .flex_shrink_0()
                            .bg(rgb(if selected { 0x26635f } else { 0x354760 }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.set_instrument(&id), cx);
                            }))
                    },
                ))
            }
            Panel::Parameters => {
                let parameters = editor.instrument_parameters();
                if parameters.is_empty() {
                    content.child("This instrument has no parameters")
                } else {
                    content.children(
                        parameters
                            .into_iter()
                            .map(|(descriptor, value)| parameter_row(descriptor, value, cx)),
                    )
                }
            }
            Panel::Roll => content,
        };
        content.into_any_element()
    }
}

fn parameter_row(descriptor: ParamDescriptor, value: f32, cx: &Context<PianoRoll>) -> Div {
    let param = descriptor.id;
    let row = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(5.))
        .p(px(8.))
        .rounded(px(5.))
        .bg(rgb(0x292e39))
        .child(
            div()
                .flex()
                .justify_between()
                .child(descriptor.name.to_string())
                .child(descriptor.format(value)),
        );
    if descriptor.read_only {
        return row;
    }
    match descriptor.unit {
        ParamUnit::Toggle | ParamUnit::Choice if descriptor.choices.is_empty() => {
            let next = descriptor.next_discrete_value(value);
            row.child(
                button(("toggle", param.index()), descriptor.format(value)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.edit(|editor| editor.set_instrument_parameter(param, next), cx);
                    },
                )),
            )
        }
        ParamUnit::Choice => row.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .children(descriptor.choices.iter().enumerate().map(|(index, label)| {
                    let option = descriptor.discrete_value(index);
                    button(index, label.to_string())
                        .bg(rgb(if value == option { 0x26635f } else { 0x354760 }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.set_instrument_parameter(param, option), cx);
                        }))
                }))
                .id(("choice", param.index())),
        ),
        _ => {
            let bounds = Rc::new(Cell::new(None));
            let layout_bounds = bounds.clone();
            row.child(
                div()
                    .id(("slider", param.index()))
                    .relative()
                    .w_full()
                    .h(px(32.))
                    .rounded(px(5.))
                    .bg(rgb(0x354760))
                    .child(
                        div()
                            .h_full()
                            .w(relative(descriptor.normalize(value)))
                            .bg(rgb(0x26635f)),
                    )
                    .child(
                        canvas(
                            move |area, _, _| layout_bounds.set(Some(area)),
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .on_click(
                        cx.listener(move |view, event: &crate::gpui::ClickEvent, _, cx| {
                            if let Some(area) = bounds.get().filter(|area| area.size.width > px(0.))
                            {
                                let fraction =
                                    (event.position().x - area.origin.x) / area.size.width;
                                let value = descriptor.denormalize(fraction);
                                view.edit(
                                    |editor| editor.set_instrument_parameter(param, value),
                                    cx,
                                );
                            }
                        }),
                    ),
            )
        }
    }
}
