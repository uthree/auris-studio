//! Touch editing for the same MIDI event table shown beside the desktop piano roll.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::rc::Rc;

use super::{PianoRoll, button, controls::history_controls};
use crate::gpui::{
    Context, Div, Pixels, ScrollStrategy, Stateful, UniformListScrollHandle, div, prelude::*, px,
    rgb, uniform_list,
};
use auris_i18n::Key;
use auris_session::{
    ClipEvent, ClipEventKind, EventRef,
    prelude::{ClipId, SignatureMap, Ticks},
};

#[path = "../../auris-gpui/src/ui/event_list_ui.rs"]
mod shared;
use shared::{
    EventColumn, cell_text, clip_time, follows_to, now_playing, parse_cell, row_cells, rows_in_view,
};

// Measure one label per controller type, not one per event in the clip.
fn column_widths(
    window: &crate::gpui::Window,
    font: Pixels,
    events: &[ClipEvent],
    start: Ticks,
    signatures: &SignatureMap,
) -> [Pixels; 6] {
    use super::canvas_text::measure_label;
    let lang = ui_language();
    let mut seen = [false; 256];
    let mut bend = false;
    let mut tension = false;
    let mut name = measure_label(window, "C#-1", font);
    let mut largest = [9999_i64; 6];
    let mut previous = start;
    for event in events {
        for (value, max) in shared::row_position(event, start, previous, signatures)
            .into_iter()
            .zip(&mut largest)
        {
            *max = (*max).max(value);
        }
        previous = start + event.at;
        match event.kind {
            ClipEventKind::Note { gate, .. } => {
                let max = &mut largest[EventColumn::Gate.index()];
                *max = (*max).max(gate.raw());
                continue;
            }
            ClipEventKind::Controller { number, .. } => {
                if std::mem::replace(&mut seen[number as usize], true) {
                    continue;
                }
            }
            ClipEventKind::Tension { .. } => {
                if std::mem::replace(&mut tension, true) {
                    continue;
                }
            }
            ClipEventKind::Bend { .. } => {
                if std::mem::replace(&mut bend, true) {
                    continue;
                }
            }
        }
        name = name.max(measure_label(
            window,
            shared::event_name(event.kind, lang),
            font,
        ));
    }
    EventColumn::ALL.map(|column| {
        let sample = match column {
            EventColumn::Event => name,
            EventColumn::Value => measure_label(window, "+12.00", font),
            _ => measure_label(
                window,
                "8".repeat(largest[column.index()].to_string().len()),
                font,
            ),
        };
        let heading = measure_label(window, column.label().get(lang), font);
        (sample.max(heading) + px(10.)).max(px(column.width().unwrap_or(0.).max(48.)))
    })
}

#[derive(PartialEq)]
struct Measurement {
    clip: ClipId,
    revision: u64,
    language: auris_i18n::Language,
    font: Pixels,
}

#[derive(Default)]
pub(super) struct EventList {
    // A direct jump to a note must reveal the grid without changing the saved layout.
    pub(super) suspended: bool,
    columns: Option<(Measurement, [Pixels; 6])>,
    clip: Option<ClipId>,
    point: Option<EventRef>,
    scroll: UniformListScrollHandle,
    pub(super) followed: Option<usize>,
}

impl PianoRoll {
    pub(super) fn event_list_visible(&self) -> bool {
        self.grid.shows_event_list() && !self.event_list.suspended
    }

    pub(super) fn event_list_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        button("roll-event-list", Key::CmdShowEventList.get(ui_language()))
            .bg(rgb(if self.event_list_visible() {
                palette().selected
            } else {
                palette().raised
            }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.set_event_list(!view.event_list_visible());
                if view.event_list_visible() {
                    if view.split_arrangement {
                        view.spectrograms.cancel_render();
                    }
                    view.prepare_event_list(true);
                }
                cx.notify();
            }))
    }

    fn prepare_event_list(&mut self, reveal_selected: bool) {
        let editor = self.editor.as_ref().ok();
        let clip = editor.and_then(|editor| editor.roll_clip());
        if self.event_list.clip != clip {
            self.event_list.clip = clip;
            self.event_list.point = None;
            self.event_list.followed = None;
            self.event_list.scroll = UniformListScrollHandle::new();
        }
        if reveal_selected
            && let (Some(editor), Some(clip)) = (editor, clip)
            && let Ok(events) = editor.session().clip_events(clip)
            && let Some(row) = events.iter().position(|event| self.event_selected(*event))
        {
            self.event_list
                .scroll
                .scroll_to_item_strict(row, ScrollStrategy::Center);
        }
    }

    pub(super) fn render_event_list(
        &mut self,
        width: Pixels,
        window: &crate::gpui::Window,
        standalone: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        self.prepare_event_list(false);
        let (font, row_height) = super::ruler_labels::event_metrics(window.rem_size().into());
        let row_height = px(row_height);
        let font = px(font);
        let close = button("close-event-list", super::Panel::Roll.label()).on_click(cx.listener(
            |view, _, _, cx| {
                view.set_event_list(false);
                cx.notify();
            },
        ));
        let panel = div()
            .text_size(font)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .items_center()
                    .child(close)
                    .child(Key::EventList.get(ui_language()))
                    .child(history_controls(cx))
                    .children(standalone.then(|| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                button(
                                    "midi-list-play",
                                    if self.audio.playing {
                                        auris_i18n::Key::WorkshopStop.get(ui_language())
                                    } else {
                                        auris_i18n::Key::MobilePlay.get(ui_language())
                                    },
                                )
                                .on_click(cx.listener(|view, _, _, cx| view.toggle_playback(cx))),
                            )
                            .child(
                                button(
                                    "midi-list-save",
                                    auris_i18n::Key::CmdSave.get(ui_language()),
                                )
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.save_current_project(cx)),
                                ),
                            )
                    })),
            );
        let Some(id) = self.event_list.clip else {
            return panel.child(Key::EventListEmpty.get(ui_language()));
        };
        let Ok(editor) = &self.editor else {
            return panel;
        };
        let Ok(events) = editor.session().clip_events(id) else {
            return panel;
        };
        if events.is_empty() {
            return panel.child(Key::EventListEmpty.get(ui_language()));
        }
        let start = editor.clip_start();
        let signatures = Rc::new(editor.signatures().clone());
        let selections: Rc<[bool]> = events
            .iter()
            .map(|event| self.event_selected(*event))
            .collect::<Vec<_>>()
            .into();
        let events: Rc<[ClipEvent]> = events.into();
        let (sounding, cursor) = self
            .playhead
            .filter(|_| self.audio.playing)
            .and_then(|at| {
                let clip = editor.session().midi_clip(id)?;
                clip_time(
                    at,
                    clip.start,
                    clip.length,
                    (clip.loop_end > clip.length).then_some(clip.loop_end),
                )
            })
            .map_or_else(
                || (vec![false; events.len()], None),
                |at| now_playing(&events, at),
            );
        let in_view = {
            let handle = self.event_list.scroll.0.borrow();
            let base = &handle.base_handle;
            rows_in_view(
                base.offset().y.as_f32(),
                base.bounds().size.height.as_f32(),
                row_height.as_f32(),
            )
        };
        if let Some(row) = cursor
            && cursor != self.event_list.followed
            && follows_to(self.event_list.followed, row, in_view)
        {
            self.event_list
                .scroll
                .scroll_to_item(row, ScrollStrategy::Bottom);
        }
        self.event_list.followed = cursor;
        let playing: Rc<[bool]> = sounding.into();
        let length = editor.length();
        let key = Measurement {
            clip: id,
            revision: editor.session().revision(),
            language: ui_language(),
            font,
        };
        let columns = match &self.event_list.columns {
            Some((previous, columns)) if *previous == key => *columns,
            _ => {
                let columns = column_widths(window, font, &events, start, &signatures);
                self.event_list.columns = Some((key, columns));
                columns
            }
        };
        let table_width = width.max(columns.iter().copied().fold(px(0.), |sum, w| sum + w));
        let header =
            div()
                .flex()
                .h(row_height)
                .flex_shrink_0()
                .items_center()
                .bg(rgb(palette().raised))
                .children(EventColumn::ALL.map(|col| {
                    cell(col, columns[col.index()]).child(col.label().get(ui_language()))
                }));
        let list = uniform_list(
            "midi-events",
            events.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let event = events[index];
                        let previous = index
                            .checked_sub(1)
                            .map_or(start, |row| start + events[row].at);
                        let cells = row_cells(&event, start, previous, &signatures, ui_language());
                        let color = match event.kind {
                            ClipEventKind::Note { .. } => palette().text,
                            ClipEventKind::Controller { .. } => palette().accent_text,
                            ClipEventKind::Bend { .. } | ClipEventKind::Tension { .. } => {
                                palette().warning
                            }
                        };
                        let background = if selections[index] {
                            palette().selected
                        } else if playing[index] {
                            palette().soft
                        } else if index % 2 == 0 {
                            palette().surface
                        } else {
                            palette().background
                        };
                        div()
                            .id(("midi-event-row", index))
                            .flex()
                            .w_full()
                            .h(row_height)
                            .items_center()
                            .bg(rgb(background))
                            .when(event.at >= length, |row| row.opacity(0.65))
                            .text_color(rgb(color))
                            .children(EventColumn::ALL.into_iter().zip(cells).map(
                                |(col, value)| {
                                    cell(col, columns[col.index()])
                                        .id(col.index())
                                        .child(value)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.touch_event_cell(id, event, col, cx);
                                        }))
                                },
                            ))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.event_list.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        // One horizontal scroll surface keeps the headings above their cells.
        // The virtual list still owns vertical scrolling and playback following.
        panel.child(
            div()
                .id("midi-event-columns")
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_x_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(table_width)
                        .flex_shrink_0()
                        .min_h_0()
                        .child(header)
                        .child(list),
                ),
        )
    }

    fn event_selected(&self, event: ClipEvent) -> bool {
        match event.event {
            EventRef::Note(index) => self
                .event_list
                .clip
                .is_some_and(|clip| self.grid.is_event_note_selected(clip, index)),
            _ => self.event_list.point == Some(event.event),
        }
    }

    fn focus_event_row(&mut self, id: ClipId, event: ClipEvent) {
        self.event_list.point = match event.event {
            EventRef::Note(_) => None,
            key => Some(key),
        };
        self.follow_event_in_grid(id, event);
    }

    fn touch_event_cell(
        &mut self,
        id: ClipId,
        event: ClipEvent,
        column: EventColumn,
        cx: &mut Context<Self>,
    ) {
        let was_selected = self.event_selected(event);
        self.focus_event_row(id, event);
        cx.notify();
        // Tapping the event name selects the row. A second tap edits a note's pitch.
        if (!was_selected && column == EventColumn::Event) || !column.applies_to(event.event) {
            return;
        }
        self.edit_event_cell(id, event, column, cx);
    }

    fn edit_event_cell(
        &mut self,
        id: ClipId,
        event: ClipEvent,
        column: EventColumn,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else {
            return;
        };
        let Ok(events) = editor.session().clip_events(id) else {
            return;
        };
        let Some(row) = events.iter().position(|item| *item == event) else {
            return;
        };
        let revision = editor.session().revision();
        let document = editor.document().to_owned();
        let initial = cell_text(
            &events,
            row,
            column,
            editor.clip_start(),
            editor.signatures(),
        );
        let hint = column.hint(event.event);
        let has_next = column.next_row(&events, event.event).is_some();
        let count = events.len();
        let title = crate::gpui_text_input::DialogTitle::new(|lang| {
            format!(
                "{}/{} · {} · {}",
                row + 1,
                count,
                column.label().get(lang),
                hint.get(lang)
            )
        });
        self.await_text(
            crate::gpui_text_input::request_advancing_field(title, &initial, has_next),
            move |view, text, cx| {
                let _advance = crate::gpui_text_input::FieldAdvance;
                let mut saved_event = None;
                view.edit(
                    |editor| {
                        if editor.document() != document
                            || editor.roll_clip() != Some(id)
                            || editor.session().revision() != revision
                        {
                            return Err(Key::MobileEventChanged.get(ui_language()).into());
                        }
                        let edit = parse_cell(
                            &events,
                            row,
                            column,
                            text,
                            editor.clip_start(),
                            editor.signatures(),
                        )
                        .ok_or_else(|| hint.get(ui_language()))?;
                        let key = editor.edit_roll_event(id, event.event, edit)?;
                        let rows = editor.session().clip_events(id)?;
                        let next = column.next_row(&rows, key);
                        saved_event = next
                            .or_else(|| rows.iter().position(|item| item.event == key))
                            .map(|index| (index, rows[index], next.is_some()));
                        Ok(())
                    },
                    cx,
                );
                if let Some((index, updated, advance)) = saved_event {
                    view.focus_event_row(id, updated);
                    view.event_list
                        .scroll
                        .scroll_to_item_strict(index, ScrollStrategy::Center);
                    if advance && view.event_list_visible() {
                        view.edit_event_cell(id, updated, column, cx);
                    }
                    cx.notify();
                }
            },
            cx,
        );
    }
}

fn cell(column: EventColumn, width: Pixels) -> Div {
    let element = div()
        .h_full()
        .flex()
        .items_center()
        .min_w_0()
        .px(px(3.))
        .truncate()
        .overflow_hidden();
    match column.width() {
        Some(_) => element.w(width).flex_shrink_0().justify_end(),
        None => element.flex_1(),
    }
}
