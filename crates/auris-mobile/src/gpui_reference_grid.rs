//! Detached agent scores use the song roll's geometry, painter and edit previews.
use super::*;
use crate::agent_midi::{Draft, PAGE};
use auris_session::prelude::midi_name;

fn preview(drag: NoteDrag, grid: Grid<'_>, index: usize) -> Option<RollNote> {
    if let Some((note, edit)) = drag.note_edit(grid) {
        return Some(edit.preview(note, Ticks(TICKS_PER_QUARTER * 1_000_000)));
    }
    if !matches!(drag.action, DragAction::Create) {
        return None;
    }
    let step = (grid.snap)(grid.start).grid;
    let cell = |x| {
        grid.start
            + (grid.tick(x) - grid.start)
                .min(grid.length - Ticks(1))
                .snap_floor(step)
    };
    let a = cell(drag.origin.x);
    let b = if drag.moved() {
        cell(drag.current.x)
    } else {
        a
    };
    Some(RollNote {
        // This id never enters a project. Each gesture addresses just one detached part.
        clip: ClipId(0),
        index,
        start: a.min(b),
        length: a.max(b) - a.min(b) + step,
        pitch: grid.pitch(drag.origin.y)?,
        velocity: 0.8,
    })
}

impl PianoRoll {
    pub(crate) fn reference_grid(&self, d: &Draft, cx: &Context<Self>) -> Div {
        let pitches: [u8; 12] = std::array::from_fn(|i| d.low + 11 - i as u8);
        let dark = pitches.map(|p| matches!(p % 12, 1 | 3 | 6 | 8 | 10));
        let start = Ticks(d.start);
        let length = Ticks(PAGE);
        let snap = NoteSnap {
            grid: Ticks(d.step),
            origin: Ticks::ZERO,
            relative: true,
        };
        let snap_at = move |_: Ticks| snap;
        let notes: Rc<[RollNote]> = d
            .notes()
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                n.start < start + length && n.end() > start && pitches.contains(&n.pitch)
            })
            .map(|(index, n)| RollNote {
                clip: ClipId(0),
                index,
                start: n.start,
                length: n.length,
                pitch: n.pitch,
                velocity: n.velocity,
            })
            .collect();
        let drawn = notes.clone();
        let count = d.notes().len();
        let selected = d.selected;
        let drag = d.drag;
        let beats = musical_beats(&d.score.signatures, start, start + length);
        let surface = div()
            .id("reference-roll")
            .flex_1()
            .min_w_0()
            .h(px(324.))
            .relative()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        let grid = Grid {
                            area,
                            start,
                            length,
                            snap: &snap_at,
                            snap_ends: true,
                            pitches: &pitches,
                        };
                        paint_grid(window, grid, &dark, &beats, Ticks::ZERO, None);
                        let pending = drag.and_then(|g| preview(g, grid, count));
                        for &note in drawn.iter() {
                            if pending.is_none_or(|p| p.index != note.index) {
                                paint_note(window, grid, note, Some(note.index) == selected, false);
                            }
                        }
                        if let Some(note) = pending {
                            paint_note(window, grid, note, true, false);
                        }
                    },
                )
                .size_full(),
            );
        let surface = pointer_input(surface, cx, move |view, area, phase, position, cx| {
            if matches!(phase, Pointer::Start) {
                view.stop_reference_audio();
            }
            let Some(d) = &mut view.agent.midi else {
                return;
            };
            let grid = Grid {
                area,
                start,
                length,
                snap: &snap_at,
                snap_ends: true,
                pitches: &pitches,
            };
            match phase {
                Pointer::Start => {
                    let held = notes
                        .iter()
                        .rev()
                        .find(|n| {
                            grid.note_bounds(**n)
                                .is_some_and(|bounds| bounds.contains(&position))
                        })
                        .copied();
                    d.selected = held.map(|n| n.index);
                    if held.is_none() && d.velocity {
                        d.drag = None;
                        cx.notify();
                        return;
                    }
                    let action = grid.note_action(
                        held,
                        position,
                        d.velocity,
                        false,
                        Ticks(TICKS_PER_QUARTER * 1_000_000),
                    );
                    d.drag = Some(NoteDrag {
                        origin: position,
                        current: position,
                        action,
                        scroll_origin: start,
                    });
                }
                Pointer::Move => {
                    if let Some(g) = &mut d.drag {
                        g.current = position;
                    }
                }
                Pointer::Cancel => d.drag = None,
                Pointer::End => {
                    if let Some(mut g) = d.drag.take() {
                        g.current = position;
                        if let Some(note) = preview(g, grid, count) {
                            d.commit_note(note);
                        }
                    }
                }
            }
            cx.notify();
        });
        let labels = div()
            .flex()
            .flex_col()
            .w(px(42.))
            .children(pitches.into_iter().map(|pitch| {
                div()
                    .flex()
                    .items_center()
                    .h(px(27.))
                    .text_sm()
                    .child(midi_name(pitch.into()))
            }));
        let divisions: Vec<_> = NOTE_GRIDS
            .iter()
            .filter(|(_, _, step)| step.0 <= TICKS_PER_QUARTER && PAGE % step.0 == 0)
            .map(|(_, label, step)| (*label, step.0))
            .collect();
        let current = divisions
            .iter()
            .position(|&(_, step)| step == d.step)
            .unwrap_or(0);
        let next = divisions[(current + 1) % divisions.len()].1;
        let lang = ui_language();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(
                        button(
                            "reference-division",
                            format!("{} {}", Key::Grid.get(lang), divisions[current].0),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(d) = &mut view.agent.midi {
                                d.drag = None;
                                d.step = next;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        button("reference-velocity", Key::ToolVelocity.get(lang))
                            .bg(rgb(if d.velocity { 0x26635f } else { 0x354760 }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(d) = &mut view.agent.midi {
                                    d.drag = None;
                                    d.velocity = !d.velocity;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(div().flex().h(px(324.)).child(labels).child(surface))
    }
}
