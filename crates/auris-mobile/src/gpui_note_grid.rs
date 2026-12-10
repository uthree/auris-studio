use std::{ops::RangeInclusive, rc::Rc};

use auris_session::{
    PianoRollGrid,
    prelude::{Quantize, Ticks, TimeSignature},
};

use crate::{
    editor::{ROLL_OCTAVES, RollEdit, RollNote},
    gpui::{
        Bounds, Context, Div, Hsla, Pixels, Point, Window, canvas, div, fill, point, prelude::*,
        px, rgb, size,
    },
};

use super::{
    Panel, PianoRoll,
    arrangement_paint::region_tint,
    button, drum_page, drum_page_controls,
    pointer_input::{Pointer, pointer_input},
    roll_grid::fixed_note_grid,
    roll_note::{
        dragged_velocity, midi_velocity, paint_note_body, paint_velocity_bar, resize_grab,
    },
};

const MOBILE_GRIDS: [PianoRollGrid; 6] = [
    PianoRollGrid::Eighth,
    PianoRollGrid::Sixteenth,
    PianoRollGrid::ThirtySecond,
    PianoRollGrid::EighthTriplet,
    PianoRollGrid::SixteenthTriplet,
    PianoRollGrid::ThirtySecondTriplet,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum RollMenu {
    Grid,
    Quantize,
}

pub(super) struct GridState {
    pub(super) bar: usize,
    octave: i8,
    division: PianoRollGrid,
    menu: Option<RollMenu>,
    velocity: bool,
    selected: Option<RollNote>,
    note_drag: Option<NoteDrag>,
    loop_drag: Option<(i64, i64)>,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            bar: 0,
            octave: 4,
            division: PianoRollGrid::Sixteenth,
            menu: None,
            velocity: false,
            selected: None,
            note_drag: None,
            loop_drag: None,
        }
    }
}

#[derive(Clone, Copy)]
struct NoteDrag {
    origin: Point<Pixels>,
    current: Point<Pixels>,
    action: DragAction,
}

#[derive(Clone, Copy)]
enum DragAction {
    Create,
    Move(RollNote),
    Resize(RollNote),
    Velocity(RollNote),
}

impl NoteDrag {
    fn moved(self) -> bool {
        let delta = self.current - self.origin;
        delta.x.abs() >= px(3.) || delta.y.abs() >= px(3.)
    }

    fn note_edit(self, grid: Grid<'_>) -> Option<(RollNote, RollEdit)> {
        if !self.moved() {
            return None;
        }
        let travel = (self.current.x - self.origin.x) / grid.area.size.width.max(px(1.));
        let delta =
            Ticks((travel * grid.length.raw() as f32).round() as i64).snap_nearest(grid.cell);
        match self.action {
            DragAction::Create => None,
            DragAction::Move(note) => Some((
                note,
                RollEdit::Move {
                    delta,
                    pitch: grid.pitch(self.current.y)?,
                },
            )),
            DragAction::Resize(note) => {
                Some((note, RollEdit::Resize(note.start + note.length + delta)))
            }
            DragAction::Velocity(note) => Some((
                note,
                RollEdit::Velocity(dragged_velocity(
                    midi_velocity(note.velocity),
                    self.current.y - self.origin.y,
                )),
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct Grid<'a> {
    area: Bounds<Pixels>,
    start: Ticks,
    length: Ticks,
    cell: Ticks,
    pitches: &'a [u8],
}

fn tick_in_bar(area: Bounds<Pixels>, x: Pixels, length: Ticks) -> Ticks {
    let fraction = ((x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
    Ticks((fraction * length.raw() as f32).floor() as i64)
}

impl Grid<'_> {
    fn row_height(self) -> Pixels {
        self.area.size.height / self.pitches.len().max(1) as f32
    }

    fn pitch(self, y: Pixels) -> Option<u8> {
        let row = ((y - self.area.origin.y) / self.row_height()).floor() as usize;
        self.pitches
            .get(row.min(self.pitches.len().saturating_sub(1)))
            .copied()
    }

    fn tick(self, x: Pixels) -> Ticks {
        self.start + tick_in_bar(self.area, x, self.length)
    }

    fn cell_start(self, x: Pixels) -> Ticks {
        self.tick(x)
            .min(self.start + self.length - Ticks(1))
            .snap_floor(self.cell)
            .max_zero()
    }

    fn x(self, tick: Ticks) -> Pixels {
        let fraction = (tick - self.start).raw() as f32 / self.length.raw() as f32;
        self.area.origin.x + self.area.size.width * fraction
    }

    fn note_bounds(self, note: RollNote) -> Option<Bounds<Pixels>> {
        let row = self.pitches.iter().position(|pitch| *pitch == note.pitch)?;
        let x = self.x(note.start);
        let width = self.x(note.start + note.length) - x;
        Some(Bounds {
            origin: point(
                x,
                self.area.origin.y + self.row_height() * row as f32 + px(1.),
            ),
            size: size(width.max(px(2.)), (self.row_height() - px(2.)).max(px(2.))),
        })
    }
}

impl PianoRoll {
    pub(super) fn render_grid(&self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let Some(bars) = editor.roll_bars() else {
            return div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child("Select or create a MIDI clip in Arrangement")
                .child(button("arrangement", "Arrangement").on_click(
                    cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx)),
                ));
        };
        let bar_count = (bars.end() - bars.start() + 1) as usize;
        let bar = self.grid.bar.min(bar_count - 1);
        let number = *bars.start() + bar as u32;
        let signatures = editor.signatures();
        let bar_start = signatures.bar_start(number);
        let signature = signatures.signature_at(bar_start);
        let bar_length = signature.ticks_per_bar();
        let (grid_label, cell) = fixed_note_grid(self.grid.division).expect("mobile roll division");
        let drum = editor.is_drum();
        let octave = self.grid.octave;
        let rows = editor.octave_rows(octave);
        let (page, pages) = drum_page(editor.track(), self.lane_page, rows.len(), 12);
        let page_controls = if drum {
            (pages > 1).then(|| drum_page_controls(editor.track(), page, pages, cx))
        } else {
            Some(Self::octave_controls(octave, cx))
        };
        let rows: Vec<_> = rows.into_iter().skip(page * 12).take(12).collect();
        let key_width = px(if drum { 93. } else { 39. });
        let notes: Rc<[RollNote]> = editor.roll_notes().collect::<Vec<_>>().into();
        let selected = self
            .grid
            .selected
            .filter(|note| notes.get(note.index) == Some(note));
        let drag = self.grid.note_drag;
        let clip_length = editor.length();
        let clip_start = editor.clip_start();
        let local_start = bar_start - clip_start;
        let playhead = self.playhead.map(|position| position - clip_start);
        let pitches: Rc<[u8]> = rows.iter().map(|row| row.pitch).collect::<Vec<_>>().into();
        let row_count = rows.len();
        let dark: Vec<_> = rows.iter().map(|row| row.dark).collect();
        let hit_pitches = pitches.clone();
        let hit_notes = notes.clone();

        let keyboard = div()
            .w(key_width)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .children(rows.into_iter().map(|row| {
                div()
                    .flex_1()
                    .min_h_0()
                    .pl(px(4.))
                    .flex()
                    .items_center()
                    .bg(rgb(if row.dark { 0x20242c } else { 0xd0d8e5 }))
                    .text_color(rgb(if row.dark { 0xe0e8f5 } else { 0x20242c }))
                    .text_size(px(10.))
                    .child(div().min_w_0().truncate().child(row.label))
            }));

        let grid = div()
            .id("note-grid")
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        let grid = Grid {
                            area,
                            start: local_start,
                            length: bar_length,
                            cell,
                            pitches: &pitches,
                        };
                        paint_grid(window, grid, &dark, signature.ticks_per_beat(), playhead);
                        let mask = rgb(0x20242c).into();
                        region_tint(window, area, area.origin.x, grid.x(Ticks::ZERO), mask);
                        region_tint(
                            window,
                            area,
                            grid.x(clip_length),
                            area.origin.x + area.size.width,
                            mask,
                        );
                        let preview = drag.and_then(|drag| drag.note_edit(grid));
                        for &note in notes.iter() {
                            let chosen = selected == Some(note);
                            let drawn = preview
                                .filter(|(origin, _)| *origin == note)
                                .map_or(note, |(_, edit)| edit.preview(note, clip_length));
                            if drawn.start < clip_length {
                                let mut visible = drawn;
                                visible.length = visible.length.min(clip_length - visible.start);
                                paint_note(window, grid, visible, chosen);
                            }
                        }
                    },
                )
                .size_full(),
            );
        let grid = pointer_input(grid, cx, move |view, area, phase, position, cx| {
            let grid = Grid {
                area,
                start: local_start,
                length: bar_length,
                cell,
                pitches: &hit_pitches,
            };
            match phase {
                Pointer::Start => {
                    let Some(pitch) = grid.pitch(position.y) else {
                        return;
                    };
                    let tick = grid.tick(position.x);
                    if tick < Ticks::ZERO || tick >= clip_length {
                        return;
                    }
                    let held = hit_notes
                        .iter()
                        .rev()
                        .find(|note| {
                            note.pitch == pitch
                                && tick >= note.start
                                && tick < note.start + note.length
                        })
                        .copied();
                    view.grid.selected = held;
                    let action = held.map_or(DragAction::Create, |note| {
                        if view.grid.velocity {
                            DragAction::Velocity(note)
                        } else {
                            let end = grid.x((note.start + note.length).min(clip_length));
                            if position.x >= end - px(resize_grab(end - grid.x(note.start))) {
                                DragAction::Resize(note)
                            } else {
                                DragAction::Move(note)
                            }
                        }
                    });
                    view.grid.note_drag = Some(NoteDrag {
                        origin: position,
                        current: position,
                        action,
                    });
                }
                Pointer::Move => {
                    let Some(drag) = &mut view.grid.note_drag else {
                        return;
                    };
                    drag.current = position;
                }
                Pointer::End => {
                    let Some(mut drag) = view.grid.note_drag.take() else {
                        return;
                    };
                    drag.current = position;
                    if let Some((note, operation)) = drag.note_edit(grid) {
                        view.apply_roll_edit(note, operation, cx);
                    } else if matches!(drag.action, DragAction::Create)
                        && !drag.moved()
                        && !view.grid.velocity
                        && let Some(pitch) = grid.pitch(position.y)
                    {
                        let start = grid.cell_start(position.x);
                        view.edit(|editor| editor.toggle_roll_note(start, cell, pitch), cx);
                    }
                }
                Pointer::Cancel => {
                    if view.grid.note_drag.take().is_none() {
                        return;
                    }
                }
            }
            cx.notify();
        });

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(self.roll_actions(bar, &bars, selected, cx))
            .child(self.roll_tools(page_controls, grid_label, cell, selected, cx))
            .child(self.roll_ruler(bar_start, signature, key_width, editor.loop_region(), cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .max_h(px(30. * row_count as f32))
                    .child(keyboard)
                    .child(grid),
            )
    }

    fn octave_controls(octave: i8, cx: &Context<Self>) -> Div {
        let shift = |id, label, target| {
            let available = ROLL_OCTAVES.contains(&target);
            button(id, label)
                .when(!available, |view| view.opacity(0.45))
                .when(available, |view| {
                    view.on_click(cx.listener(move |view, _, _, cx| {
                        view.grid.octave = target;
                        view.grid.note_drag = None;
                        view.grid.selected = None;
                        cx.notify();
                    }))
                })
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .child(shift("octave-down", "−", octave - 1))
            .child(
                div()
                    .min_w(px(65.))
                    .text_center()
                    .child(format!("Octave {octave}")),
            )
            .child(shift("octave-up", "+", octave + 1))
    }

    fn roll_tools(
        &self,
        page_controls: Option<Div>,
        grid_label: &'static str,
        cell: Ticks,
        selected: Option<RollNote>,
        cx: &Context<Self>,
    ) -> Div {
        let toggle = |menu| {
            cx.listener(move |view, _, _, cx| {
                view.grid.menu = (view.grid.menu != Some(menu)).then_some(menu);
                cx.notify();
            })
        };
        let children = match self.grid.menu {
            Some(RollMenu::Grid) => Some(div().flex().flex_wrap().gap(px(6.)).children(
                MOBILE_GRIDS.into_iter().map(|division| {
                    let (label, _) = fixed_note_grid(division).expect("mobile roll division");
                    button(label, label)
                        .bg(rgb(if division == self.grid.division {
                            0x26635f
                        } else {
                            0x354760
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.grid.division = division;
                            view.grid.menu = None;
                            view.grid.note_drag = None;
                            cx.notify();
                        }))
                }),
            )),
            Some(RollMenu::Quantize) => Some(
                div().flex().flex_wrap().gap(px(6.)).children(
                    [
                        ("Starts", Quantize::Starts),
                        ("Lengths", Quantize::Lengths),
                        ("Both", Quantize::Both),
                    ]
                    .into_iter()
                    .map(|(label, mode)| {
                        button(label, label)
                            .when(selected.is_none(), |view| view.opacity(0.45))
                            .when_some(selected, |view, note| {
                                view.on_click(cx.listener(move |view, _, _, cx| {
                                    view.grid.menu = None;
                                    view.edit(
                                        |editor| editor.quantize_roll_note(note, cell, mode),
                                        cx,
                                    );
                                    view.refresh_selected_note(note.index);
                                }))
                            })
                    }),
                ),
            ),
            None => None,
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(page_controls)
                    .child(
                        button("grid-division", format!("Grid {grid_label}"))
                            .px(px(9.))
                            .on_click(toggle(RollMenu::Grid)),
                    )
                    .child(
                        button("quantize", "Quantize")
                            .px(px(9.))
                            .when(selected.is_none(), |view| view.opacity(0.45))
                            .when(
                                selected.is_some() || self.grid.menu == Some(RollMenu::Quantize),
                                |view| view.on_click(toggle(RollMenu::Quantize)),
                            ),
                    ),
            )
            .children(children)
    }

    fn apply_roll_edit(&mut self, note: RollNote, operation: RollEdit, cx: &mut Context<Self>) {
        self.edit(|editor| editor.edit_roll_note(note, operation), cx);
        if matches!(operation, RollEdit::Remove) {
            self.grid.selected = None;
        } else {
            self.refresh_selected_note(note.index);
        }
    }

    fn refresh_selected_note(&mut self, index: usize) {
        self.grid.selected = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| editor.roll_notes().nth(index));
    }

    fn roll_actions(
        &self,
        bar: usize,
        bars: &RangeInclusive<u32>,
        selected: Option<RollNote>,
        cx: &Context<Self>,
    ) -> Div {
        let step = |label, target| {
            button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                view.grid.bar = target;
                view.grid.selected = None;
                cx.notify();
            }))
        };
        let velocity_mode = self.grid.velocity;
        let bar_number = *bars.start() + bar as u32;
        let bar_count = (bars.end() - bars.start() + 1) as usize;
        let position = if *bars.start() == 1 {
            format!("Bar {bar_number} / {bar_count}")
        } else {
            format!("Bar {bar_number}")
        };
        let undo = button("roll-undo", "Undo").on_click(cx.listener(|view, _, _, cx| {
            view.edit(
                |editor| {
                    editor.undo();
                    Ok(())
                },
                cx,
            );
        }));
        let redo = button("roll-redo", "Redo").on_click(cx.listener(|view, _, _, cx| {
            view.edit(
                |editor| {
                    editor.redo();
                    Ok(())
                },
                cx,
            );
        }));
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(bar.checked_sub(1).map(|previous| step("Prev", previous)))
                    .child(position)
                    .children((bar + 1 < bar_count).then(|| step("Next", bar + 1)))
                    .child(button("add-bar", "+ Bar").on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(|editor| editor.extend_clip(), cx);
                            if view.message.is_none() {
                                view.grid.bar = bar_count;
                            }
                        },
                    )))
                    .child(button("arrangement", "Arrangement").on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button("velocity", "Velocity")
                            .bg(rgb(if velocity_mode { 0x26635f } else { 0x354760 }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.grid.velocity = !view.grid.velocity;
                                cx.notify();
                            })),
                    )
                    .child(undo)
                    .child(redo)
                    .children(selected.map(|note| {
                        button("delete-note", "Delete").on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.apply_roll_edit(note, RollEdit::Remove, cx);
                            },
                        ))
                    })),
            )
    }

    fn roll_ruler(
        &self,
        bar_start: Ticks,
        signature: TimeSignature,
        key_width: Pixels,
        region: Option<(Ticks, Ticks)>,
        cx: &Context<Self>,
    ) -> Div {
        let end_of_song = self
            .editor
            .as_ref()
            .map_or(Ticks::ZERO, |editor| editor.timeline_end());
        let beat_length = signature.ticks_per_beat();
        let beats = i64::from(signature.numerator);
        let span = move |a: i64, b: i64| {
            (
                bar_start + beat_length * a.min(b),
                (bar_start + beat_length * (a.max(b) + 1)).min(end_of_song),
            )
        };
        let shown = self.grid.loop_drag.map(|(a, b)| span(a, b)).or(region);
        let beat_at = move |area, x| {
            tick_in_bar(area, x, signature.ticks_per_bar())
                .raw()
                .div_euclid(beat_length.raw())
                .clamp(0, beats - 1)
        };
        let ruler = div()
            .id("loop-ruler")
            .relative()
            .flex_1()
            .h(px(30.))
            .flex()
            .children((0..beats).map(|beat| {
                let (start, end) = span(beat, beat);
                let active = start < end && shown.is_some_and(|(a, b)| a < end && b > start);
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(rgb(0x161922))
                    .pl(px(4.))
                    .text_size(px(12.))
                    .pt(px(6.))
                    .bg(rgb(if active { 0x26635f } else { 0x292e39 }))
                    .child((beat + 1).to_string())
            }));
        let ruler = pointer_input(ruler, cx, move |view, area, phase, position, cx| {
            let beat = beat_at(area, position.x);
            match phase {
                Pointer::Start => {
                    let (start, end) = span(beat, beat);
                    if start >= end {
                        return;
                    }
                    view.grid.loop_drag = Some((beat, beat));
                }
                Pointer::Move => {
                    let Some((_, end)) = &mut view.grid.loop_drag else {
                        return;
                    };
                    *end = beat;
                }
                Pointer::End => {
                    let Some((start, _)) = view.grid.loop_drag.take() else {
                        return;
                    };
                    let (start, end) = span(start, beat);
                    view.edit(|editor| editor.set_roll_loop(start, end), cx);
                }
                Pointer::Cancel => {
                    if view.grid.loop_drag.take().is_none() {
                        return;
                    }
                }
            }
            cx.notify();
        });
        div()
            .flex()
            .flex_shrink_0()
            .child(
                div()
                    .w(key_width)
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .pt(px(6.))
                    .child("Loop"),
            )
            .child(ruler)
    }
}

fn paint_grid(
    window: &mut Window,
    grid: Grid<'_>,
    dark: &[bool],
    beat: Ticks,
    playhead: Option<Ticks>,
) {
    for (row, black_key) in dark.iter().enumerate() {
        let y = grid.area.origin.y + grid.row_height() * row as f32;
        let area = Bounds {
            origin: point(grid.area.origin.x, y),
            size: size(
                grid.area.size.width,
                (grid.row_height() - px(1.)).max(px(0.)),
            ),
        };
        window.paint_quad(fill(
            area,
            rgb(if *black_key { 0x292e39 } else { 0x343b49 }),
        ));
    }
    let start = grid.start;
    let mut line = |position, width, color| {
        let area = Bounds {
            origin: point(grid.x(position), grid.area.origin.y),
            size: size(px(width), grid.area.size.height),
        };
        window.paint_quad(fill(area, rgb(color)));
    };
    // Editing and quantizing count subdivisions from the clip, while beat lines follow the song.
    let first = start.snap_floor(grid.cell);
    let end = start + grid.length;
    for at in (first.raw()..end.raw()).step_by(grid.cell.raw() as usize) {
        if Ticks(at) >= start {
            line(Ticks(at), 1., 0x1c2029);
        }
    }
    for offset in (0..grid.length.raw()).step_by(beat.raw() as usize) {
        line(start + Ticks(offset), 1., 0x75859c);
    }
    if let Some(position) =
        playhead.filter(|position| (start..start + grid.length).contains(position))
    {
        line(position, 2., 0xffbe63);
    }
}

fn paint_note(window: &mut Window, grid: Grid<'_>, note: RollNote, selected: bool) {
    if let Some(bounds) = grid.note_bounds(note)
        && bounds.origin.x < grid.area.origin.x + grid.area.size.width
        && bounds.origin.x + bounds.size.width > grid.area.origin.x
    {
        let color = Hsla {
            h: (0.62 + 0.41 * note.velocity.clamp(0., 1.)) % 1.0,
            s: 0.64,
            l: if selected { 0.72 } else { 0.54 },
            a: 1.0,
        };
        paint_note_body(window, bounds, color);
        paint_velocity_bar(window, bounds, note.velocity, rgb(0x171b24).into());
    }
}
