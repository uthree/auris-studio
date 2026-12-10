use std::{cell::Cell, rc::Rc};

use auris_session::prelude::{ParamDescriptor, ParamTarget, ParamUnit, Session};

use crate::{
    editor::{Editor, Result},
    gpui::{AnyElement, Context, Div, ElementId, canvas, div, prelude::*, px, relative, rgb},
};

use super::{PianoRoll, button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Roll,
    Arrangement,
    Tracks,
    Sound,
    Parameters,
    Mixer,
    #[cfg(target_os = "android")]
    DrumLanes,
    #[cfg(target_os = "android")]
    Agent,
}

impl Panel {
    pub(super) const ALL: [Self; 4] = [Self::Roll, Self::Tracks, Self::Sound, Self::Parameters];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Roll => "Roll",
            Self::Arrangement => "Arrangement",
            Self::Tracks => "Tracks",
            Self::Sound => "Sound",
            Self::Parameters => "Parameters",
            Self::Mixer => "Mixer",
            #[cfg(target_os = "android")]
            Self::DrumLanes => "Drum Lanes",
            #[cfg(target_os = "android")]
            Self::Agent => "Agent",
        }
    }
}

impl PianoRoll {
    pub(super) fn show_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.panel != panel {
            self.lane_page = None;
        }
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
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(
                            [
                                ("add-track", "+ Track", false),
                                ("add-drums", "+ Drums", true),
                            ]
                            .map(|(id, label, drum)| {
                                button(id, label).on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.add_track(drum), cx);
                                }))
                            }),
                        )
                        .child(button("open-mixer", "Mixer").on_click(
                            cx.listener(|view, _, _, cx| view.show_panel(Panel::Mixer, cx)),
                        ))
                        .children(drum_panel_button(editor, cx)),
                )
                .children(editor.track_rows().enumerate().map(|(index, track)| {
                    let row = div().flex().flex_col().flex_shrink_0().gap(px(4.)).child(
                        button(("track", index), track.name.to_owned())
                            .w_full()
                            .border_l_1()
                            .border_color(rgb(track.color & 0xffffff))
                            .bg(rgb(if track.selected { 0x26635f } else { 0x354760 }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.select(index as i32), cx);
                            })),
                    );
                    if track.selected {
                        row.child(track_actions(track, index, editor.track_rows().len(), cx))
                    } else {
                        row
                    }
                }))
                .child(history_controls(cx)),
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
            Panel::Mixer => content.child(mixer_controls(editor, cx)),
            #[cfg(target_os = "android")]
            Panel::DrumLanes => content.child(drum_controls(editor, self.lane_page, cx)),
            #[cfg(target_os = "android")]
            Panel::Agent => content,
            Panel::Roll | Panel::Arrangement => content,
        };
        content.into_any_element()
    }
}

fn track_actions(
    track: crate::editor::TrackRow<'_>,
    index: usize,
    count: usize,
    cx: &Context<PianoRoll>,
) -> Div {
    let id = track.id;
    let actions = div().flex().gap(px(6.)).flex_wrap();
    #[cfg(target_os = "android")]
    let actions = {
        let name = track.name.to_owned();
        actions.child(button("rename-track", "Rename").on_click(cx.listener(
            move |view, _, _, cx| {
                view.request_editor_text(
                    "Track name",
                    &name,
                    move |editor, value| editor.rename_track(id, value),
                    cx,
                );
            },
        )))
    };
    actions.children(
        [
            (index.checked_sub(1), "Move up"),
            ((index + 1 < count).then_some(index + 1), "Move down"),
        ]
        .into_iter()
        .filter_map(|(destination, label)| {
            destination.map(|destination| {
                button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.move_track(id, destination), cx);
                }))
            })
        }),
    )
}

pub(super) fn history_controls(cx: &Context<PianoRoll>) -> Div {
    div().flex().gap(px(6.)).children(
        [
            ("Undo", Editor::undo as fn(&mut Editor)),
            ("Redo", Editor::redo),
        ]
        .map(|(label, action)| {
            button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                view.edit(
                    |editor| {
                        action(editor);
                        Ok(())
                    },
                    cx,
                )
            }))
        }),
    )
}

#[cfg(target_os = "android")]
fn drum_panel_button(editor: &Editor, cx: &Context<PianoRoll>) -> Option<AnyElement> {
    editor.is_drum().then(|| {
        button("open-drum-lanes", "Lanes")
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::DrumLanes, cx)))
            .into_any_element()
    })
}

#[cfg(not(target_os = "android"))]
fn drum_panel_button(_: &Editor, _: &Context<PianoRoll>) -> Option<AnyElement> {
    None
}

#[cfg(target_os = "android")]
fn drum_controls(
    editor: &Editor,
    page: Option<(auris_session::prelude::TrackId, usize)>,
    cx: &Context<PianoRoll>,
) -> Div {
    if !editor.is_drum() {
        return div()
            .child("Select a drum track to edit lanes")
            .child(history_controls(cx));
    }
    let track = editor.track();
    let rows = editor.rows();
    let next_note = (0..=127).find(|note| !rows.iter().any(|row| row.pitch == *note));
    let (page, pages) = super::drum_page(track, page, rows.len(), 6);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(next_note.map(|note| {
                    button("add-lane", "+ Lane").on_click(cx.listener(move |view, _, _, cx| {
                        view.request_editor_text(
                            "MIDI note (0-127)",
                            &note.to_string(),
                            move |editor, value| editor.add_drum_lane(track, value),
                            cx,
                        );
                    }))
                }))
                .child(history_controls(cx)),
        )
        .children((pages > 1).then(|| super::drum_page_controls(track, page, pages, cx)))
        .children(rows.into_iter().skip(page * 6).take(6).filter_map(|row| {
            let (id, name) = row.lane?;
            let pitch = row.pitch;
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(div().flex_1().child(format!("{} ({pitch})", row.label)))
                    .child(
                        button(("rename-lane", usize::from(pitch)), "Rename").on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.request_editor_text(
                                    "Drum lane name",
                                    &name,
                                    move |editor, value| editor.rename_drum_lane(track, id, value),
                                    cx,
                                );
                            }),
                        ),
                    )
                    .child(
                        button(("remove-lane", usize::from(pitch)), "Remove").on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.remove_drum_lane(track, id), cx);
                            }),
                        ),
                    ),
            )
        }))
}

fn parameter_row(descriptor: ParamDescriptor, value: f32, cx: &Context<PianoRoll>) -> Div {
    let param = descriptor.id;
    let row = control_header(descriptor.name.as_ref(), descriptor.format(value));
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
        _ => row.child(value_bar(
            ("slider", param.index()),
            descriptor.normalize(value),
            cx,
            move |editor, fraction| {
                editor.set_instrument_parameter(param, descriptor.denormalize(fraction))
            },
        )),
    }
}

fn control_header(label: &str, value: String) -> Div {
    div()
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
                .child(label.to_owned())
                .child(value),
        )
}

fn value_bar(
    id: impl Into<ElementId>,
    value: f32,
    cx: &Context<PianoRoll>,
    set: impl Fn(&mut Editor, f32) -> Result<()> + 'static,
) -> impl IntoElement {
    let bounds = Rc::new(Cell::new(None));
    let layout = bounds.clone();
    div()
        .id(id)
        .relative()
        .w_full()
        .h(px(32.))
        .rounded(px(5.))
        .bg(rgb(0x354760))
        .child(div().h_full().w(relative(value)).bg(rgb(0x26635f)))
        .child(
            canvas(move |area, _, _| layout.set(Some(area)), |_, _, _, _| ())
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .on_click(
            cx.listener(move |view, event: &crate::gpui::ClickEvent, _, cx| {
                if let Some(area) = bounds.get().filter(|area| area.size.width > px(0.)) {
                    let fraction = (event.position().x - area.origin.x) / area.size.width;
                    view.edit(|editor| set(editor, fraction.clamp(0., 1.)), cx);
                }
            }),
        )
}

fn mixer_controls(editor: &Editor, cx: &Context<PianoRoll>) -> Div {
    let strip = editor.mixer();
    let volume = strip.gain_db;
    let pan = strip.pan;
    let mute = strip.mute;
    let solo = strip.solo;
    let gain = Session::mixer_descriptor(ParamTarget::TrackGain(editor.track()))
        .expect("volume descriptor");
    let balance =
        Session::mixer_descriptor(ParamTarget::TrackPan(editor.track())).expect("pan descriptor");
    let name = editor
        .track_rows()
        .find(|track| track.selected)
        .map_or(String::new(), |track| track.name.to_owned());
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(name)
        .child(
            control_header("Volume", gain.format(volume)).child(value_bar(
                "volume",
                gain.normalize(volume),
                cx,
                move |editor, fraction| {
                    editor.set_volume(gain.denormalize(fraction).round() as i32)
                },
            )),
        )
        .child(control_header("Pan", balance.format(pan)).child(value_bar(
            "pan",
            balance.normalize(pan),
            cx,
            move |editor, fraction| {
                editor.set_pan((balance.denormalize(fraction) * 100.).round() as i32)
            },
        )))
        .child(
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
                ),
        )
}
