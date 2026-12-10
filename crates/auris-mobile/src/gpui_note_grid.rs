use std::{cell::Cell, rc::Rc};

use auris_session::prelude::Ticks;

use crate::{
    editor::{RollEdit, RollNote, STEP_TICKS},
    gpui::{
        Bounds, Context, Div, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        Pixels, Point, Window, canvas, div, fill, point, prelude::*, px, rgb, size,
    },
};

use super::{
    PianoRoll, button, drum_page, drum_page_controls,
    roll_note::{
        dragged_velocity, midi_velocity, paint_note_body, paint_velocity_bar, resize_grab,
    },
};

const STEPS: usize = 16;
const BAR: i64 = STEPS as i64 * STEP_TICKS;

#[derive(Default)]
pub(super) struct GridState {
    pub(super) bar: usize,
    velocity: bool,
    selected: Option<RollNote>,
    note_drag: Option<NoteDrag>,
    loop_drag: Option<(i64, i64)>,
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
        let steps = ((self.current.x - self.origin.x) / grid.step_width()).round() as i64;
        let delta = Ticks(steps * STEP_TICKS);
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
    bar: usize,
    pitches: &'a [u8],
}

impl Grid<'_> {
    fn step_width(self) -> Pixels {
        self.area.size.width.max(px(1.)) / STEPS as f32
    }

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
        let fraction = ((x - self.area.origin.x) / self.area.size.width.max(px(1.))).clamp(0., 1.);
        Ticks(self.bar as i64 * BAR + (fraction * BAR as f32).floor() as i64)
    }

    fn x(self, tick: Ticks) -> Pixels {
        let steps = (tick.raw() - self.bar as i64 * BAR) as f32 / STEP_TICKS as f32;
        self.area.origin.x + self.step_width() * steps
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

    fn beat(self, x: Pixels) -> i64 {
        let bar_start = self.bar as i64 * BAR;
        (self.tick(x).raw() - bar_start)
            .div_euclid(4 * STEP_TICKS)
            .clamp(0, 3)
    }
}

fn loop_span(bar: usize, a: i64, b: i64) -> (Ticks, Ticks) {
    let start = bar as i64 * BAR;
    let beat = 4 * STEP_TICKS;
    (
        Ticks(start + a.min(b) * beat),
        Ticks(start + (a.max(b) + 1) * beat),
    )
}

impl PianoRoll {
    pub(super) fn render_grid(&self, height: f32, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let bar = self.grid.bar.min(editor.bars().saturating_sub(1));
        let rows = editor.rows();
        let (page, pages) = drum_page(editor.track(), self.lane_page, rows.len(), 12);
        let page_controls =
            (pages > 1).then(|| drum_page_controls(editor.track(), page, pages, cx));
        let rows: Vec<_> = rows.into_iter().skip(page * 12).take(12).collect();
        let row_height = ((height - if pages > 1 { 168. } else { 126. })
            / rows.len().max(1) as f32)
            .clamp(16., 30.);
        let key_width = px(if editor.is_drum() { 93. } else { 39. });
        let notes: Rc<[RollNote]> = editor.roll_notes().collect::<Vec<_>>().into();
        let selected = self
            .grid
            .selected
            .filter(|note| notes.get(note.index) == Some(note));
        let drag = self.grid.note_drag;
        let clip_length = editor.length();
        let play_step = self.playhead;
        let pitches: Rc<[u8]> = rows.iter().map(|row| row.pitch).collect::<Vec<_>>().into();
        let row_count = rows.len();
        let dark: Vec<_> = rows.iter().map(|row| row.dark).collect();
        let hit_pitches = pitches.clone();
        let hit_notes = notes.clone();

        let keyboard = div()
            .w(key_width)
            .flex_shrink_0()
            .children(rows.into_iter().map(|row| {
                div()
                    .h(px(row_height))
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
                            bar,
                            pitches: &pitches,
                        };
                        paint_grid(window, grid, &dark, play_step);
                        let preview = drag.and_then(|drag| drag.note_edit(grid));
                        for &note in notes.iter() {
                            let chosen = selected == Some(note);
                            let drawn = preview
                                .filter(|(origin, _)| *origin == note)
                                .map_or(note, |(_, edit)| edit.preview(note, clip_length));
                            paint_note(window, grid, drawn, chosen);
                        }
                    },
                )
                .size_full(),
            );
        let grid = pointer_input(grid, cx, move |view, area, phase, position, cx| {
            let grid = Grid {
                area,
                bar,
                pitches: &hit_pitches,
            };
            match phase {
                Pointer::Start => {
                    let Some(pitch) = grid.pitch(position.y) else {
                        return;
                    };
                    let tick = grid.tick(position.x);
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
                            let end = grid.x(note.start + note.length);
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
                        let step = (grid.tick(position.x).raw() / STEP_TICKS)
                            .min((bar as i64 + 1) * STEPS as i64 - 1);
                        view.edit(|editor| editor.toggle(step as i32, i32::from(pitch)), cx);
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
            .gap(px(4.))
            .child(self.roll_actions(bar, editor.bars(), selected, cx))
            .children(page_controls)
            .child(self.roll_ruler(bar, key_width, editor.loop_region(), cx))
            .child(
                div()
                    .flex()
                    .h(px(row_height * row_count as f32))
                    .child(keyboard)
                    .child(grid),
            )
    }

    fn apply_roll_edit(&mut self, note: RollNote, operation: RollEdit, cx: &mut Context<Self>) {
        self.edit(|editor| editor.edit_roll_note(note, operation), cx);
        self.grid.selected = if matches!(operation, RollEdit::Remove) {
            None
        } else {
            self.editor
                .as_ref()
                .ok()
                .and_then(|editor| editor.roll_notes().nth(note.index))
        };
    }

    fn roll_actions(
        &self,
        bar: usize,
        bars: usize,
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
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(bar.checked_sub(1).map(|previous| step("Prev", previous)))
                    .child(format!("Bar {} / {bars}", bar + 1))
                    .children((bar + 1 < bars).then(|| step("Next", bar + 1)))
                    .child(button("add-bar", "+ Bar").on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(|editor| editor.add_bar(), cx);
                            if view.message.is_none() {
                                view.grid.bar = bars;
                            }
                        },
                    ))),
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
        bar: usize,
        key_width: Pixels,
        region: Option<(Ticks, Ticks)>,
        cx: &Context<Self>,
    ) -> Div {
        let shown = self
            .grid
            .loop_drag
            .map(|(a, b)| loop_span(bar, a, b))
            .or(region);
        let beat_at = move |area, x| {
            Grid {
                area,
                bar,
                pitches: &[],
            }
            .beat(x)
        };
        let ruler = div()
            .id("loop-ruler")
            .relative()
            .flex_1()
            .h(px(30.))
            .flex()
            .children((0..4).map(|beat| {
                let (start, end) = loop_span(bar, beat, beat);
                let active = shown.is_some_and(|(a, b)| a < end && b > start);
                div()
                    .flex_1()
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
                Pointer::Start => view.grid.loop_drag = Some((beat, beat)),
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
                    let (start, end) = loop_span(bar, start, beat);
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

/// GPUI synthesizes mouse presses for taps, but gives touch drags their own
/// event stream. Keep the gesture state machine independent of that transport.
#[derive(Clone, Copy)]
enum Pointer {
    Start,
    Move,
    End,
    Cancel,
}

fn pointer_input(
    surface: crate::gpui::Stateful<Div>,
    cx: &Context<PianoRoll>,
    pointer: impl Fn(&mut PianoRoll, Bounds<Pixels>, Pointer, Point<Pixels>, &mut Context<PianoRoll>)
    + 'static,
) -> crate::gpui::Stateful<Div> {
    let bounds = Rc::new(Cell::new(None));
    let layout = bounds.clone();
    let deliver = Rc::new(cx.listener(move |view, &(area, phase, position), _, cx| {
        pointer(view, area, phase, position, cx);
    }));
    #[cfg(target_os = "android")]
    let dispatch_touch = deliver.clone();
    let mouse_input = move |phase| {
        let bounds = bounds.clone();
        let deliver = deliver.clone();
        move |position, window: &mut Window, cx: &mut crate::gpui::App| {
            if let Some(area) = bounds.get() {
                deliver(&(area, phase, position), window, cx);
            }
        }
    };
    let press = mouse_input(Pointer::Start);
    let motion = mouse_input(Pointer::Move);
    let release = mouse_input(Pointer::End);
    let cancel = mouse_input(Pointer::Cancel);
    surface
        .child(
            canvas(
                move |area, _, _| layout.set(Some(area)),
                move |_area, (), _window, _| {
                    #[cfg(target_os = "android")]
                    {
                        use crate::gpui::{DispatchPhase, TouchDragEvent, TouchPhase};
                        let dispatch = dispatch_touch.clone();
                        _window.on_mouse_event(
                            move |event: &TouchDragEvent, dispatch_phase, window, cx| {
                                if dispatch_phase != DispatchPhase::Bubble
                                    || !_area.contains(&event.start_position)
                                {
                                    return;
                                }
                                let phase = match event.phase {
                                    TouchPhase::Started => Pointer::Start,
                                    TouchPhase::Moved => Pointer::Move,
                                    TouchPhase::Ended => Pointer::End,
                                    TouchPhase::Cancelled => Pointer::Cancel,
                                };
                                window.prevent_default();
                                cx.stop_propagation();
                                dispatch(&(_area, phase, event.position), window, cx);
                            },
                        );
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| press(event.position, window, cx),
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| motion(event.position, window, cx))
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| release(event.position, window, cx),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| cancel(event.position, window, cx),
        )
}

fn paint_grid(window: &mut Window, grid: Grid<'_>, dark: &[bool], play_step: Option<i64>) {
    for (row, black_key) in dark.iter().enumerate() {
        let y = grid.area.origin.y + grid.row_height() * row as f32;
        let area = Bounds {
            origin: point(grid.area.origin.x, y),
            size: size(grid.area.size.width, grid.row_height() - px(1.)),
        };
        window.paint_quad(fill(
            area,
            rgb(if *black_key { 0x292e39 } else { 0x343b49 }),
        ));
    }
    for step in 0..STEPS {
        let playing = play_step == Some((grid.bar * STEPS + step) as i64);
        let area = Bounds {
            origin: point(
                grid.area.origin.x + grid.step_width() * step as f32,
                grid.area.origin.y,
            ),
            size: size(px(if playing { 2. } else { 1. }), grid.area.size.height),
        };
        let color = if playing {
            0xffbe63
        } else if step % 4 == 0 {
            0x75859c
        } else {
            0x1c2029
        };
        window.paint_quad(fill(area, rgb(color)));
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
