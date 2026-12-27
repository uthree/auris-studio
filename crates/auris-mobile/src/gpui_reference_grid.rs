//! Detached agent scores use the song roll's geometry, painter and edit previews.
use super::*;
use crate::agent_midi::{Draft, PAGE};
use crate::gpui_roll::palette;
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
        grid.tick(x)
            .min(grid.start + grid.length - Ticks(1))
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

fn reference_pan(
    surface: crate::gpui::Stateful<Div>,
    vertical: bool,
    cx: &Context<PianoRoll>,
) -> crate::gpui::Stateful<Div> {
    pointer_input(surface, cx, move |view, area, phase, pos, cx| {
        let Some(d) = &mut view.agent.midi else {
            return;
        };
        let coordinate = f32::from(if vertical { pos.y } else { pos.x });
        match phase {
            Pointer::Start => {
                d.drag = None;
                d.pan = Some((coordinate, d.start, d.low));
            }
            Pointer::Move | Pointer::End => {
                let Some((origin, left, low)) = d.pan else {
                    return;
                };
                if vertical {
                    d.low = (low as i32 + ((coordinate - origin) / 27.).round() as i32)
                        .clamp(0, 116) as u8;
                } else {
                    let delta = (origin - coordinate) / f32::from(area.size.width).max(1.);
                    d.viewport(left + (delta * d.span as f32).round() as i64, d.span);
                }
                if matches!(phase, Pointer::End) {
                    d.pan = None;
                }
            }
            Pointer::Cancel => d.pan = None,
        }
        cx.notify();
    })
}

impl PianoRoll {
    pub(crate) fn reference_grid(&self, d: &Draft, cx: &Context<Self>) -> Div {
        let pitches: [u8; 12] = std::array::from_fn(|i| d.low + 11 - i as u8);
        // A reference is standalone MIDI, independent of the open project's tuning.
        let tuning = auris_session::prelude::Tuning::standard();
        let shading = pitches.map(|p| {
            let face = crate::editor::key_face::key_face(&tuning, p);
            (face.black, face.period_start)
        });
        let start = Ticks(d.start);
        let length = Ticks(d.span);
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
        let group = d.group.clone();
        let group_notes = d.group_notes();
        let drag = d.drag;
        let beats = musical_beats(&d.score.signatures, start, start + length);
        let ruler = beat_ruler(
            "reference-ruler",
            (start, start + length),
            &beats,
            &d.score.signatures,
            None,
            None,
            TempoRow::default(),
        );
        let ruler = reference_pan(ruler, false, cx);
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
                    move |area, (), window, cx| {
                        let grid = Grid {
                            area,
                            start,
                            length,
                            snap: &snap_at,
                            snap_ends: true,
                            pitches: &pitches,
                        };
                        paint_grid(window, grid, &shading, &beats, Ticks::ZERO, None);
                        if let Some(g) = drag
                            && matches!(g.action, DragAction::Band)
                            && g.moved()
                        {
                            let tint = Hsla {
                                a: 0.24,
                                ..rgb(palette().accent).into()
                            };
                            window.paint_quad(fill(band_bounds(g.origin, g.current), tint));
                        }
                        let movement =
                            drag.and_then(|g| g.note_edit(grid))
                                .and_then(|(note, edit)| {
                                    if let RollEdit::Move { delta, pitch } = edit
                                        && group.contains(&note.index)
                                    {
                                        Some(roll_translation(
                                            &group_notes,
                                            Ticks(TICKS_PER_QUARTER * 1_000_000),
                                            delta,
                                            i32::from(pitch) - i32::from(note.pitch),
                                        ))
                                    } else {
                                        None
                                    }
                                });
                        let pending = drag
                            .filter(|_| movement.is_none())
                            .and_then(|g| preview(g, grid, count));
                        for &note in drawn.iter() {
                            if pending.is_none_or(|p| p.index != note.index) {
                                let mut note = note;
                                let member = group.contains(&note.index);
                                if member && let Some((shift, pitch)) = movement {
                                    note.start += shift;
                                    note.pitch = (i32::from(note.pitch) + pitch) as u8;
                                }
                                paint_note(
                                    window,
                                    cx,
                                    grid,
                                    note,
                                    member || Some(note.index) == selected,
                                    false,
                                    None,
                                );
                            }
                        }
                        if let Some(note) = pending {
                            paint_note(window, cx, grid, note, true, false, None);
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
                    if d.pasting || d.selecting {
                        d.drag = Some(NoteDrag {
                            origin: position,
                            current: position,
                            action: if d.pasting {
                                DragAction::Paste
                            } else {
                                DragAction::Band
                            },
                            scroll_origin: start,
                        });
                        cx.notify();
                        return;
                    }
                    if !held.is_some_and(|n| d.group.contains(&n.index)) {
                        d.select(held.map(|n| n.index));
                    }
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
                        if matches!(g.action, DragAction::Paste) {
                            if !g.moved() {
                                let tick = grid
                                    .cell_start(position.x, Ticks(TICKS_PER_QUARTER * 1_000_000));
                                view.agent.status = d.paste(tick).err();
                            }
                        } else if matches!(g.action, DragAction::Band) {
                            if g.moved() {
                                let band = grid.notes_in_band(&notes, false, g.origin, g.current);
                                d.select(band.iter().map(|n| n.index));
                            } else if let Some(n) = notes.iter().rev().find(|n| {
                                grid.note_bounds(**n).is_some_and(|b| b.contains(&position))
                            }) {
                                let mut indices = d.indices();
                                if indices.contains(&n.index) {
                                    indices.retain(|i| *i != n.index);
                                } else {
                                    indices.push(n.index);
                                }
                                d.select(indices);
                            } else {
                                d.select([]);
                            }
                        } else if let Some((note, RollEdit::Move { delta, pitch })) =
                            g.note_edit(grid)
                            && d.group.contains(&note.index)
                        {
                            d.transform(delta, i32::from(pitch) - i32::from(note.pitch), 0);
                        } else if let Some(note) = preview(g, grid, count) {
                            d.commit_note(note);
                        }
                    }
                }
            }
            cx.notify();
        });
        let surface = pinch_surface(surface, cx, |view, area, event, cx| {
            use crate::gpui::TouchPhase;
            let Some(d) = &mut view.agent.midi else {
                return;
            };
            match event.phase {
                TouchPhase::Started if area.contains(&event.position) => {
                    d.drag = None;
                    d.pan = None;
                    d.pinch = Some(f32::from(event.position.x));
                }
                TouchPhase::Moved => {
                    let Some(previous) = d.pinch else { return };
                    d.pinch = Some(f32::from(event.position.x));
                    let width = area.size.width.max(px(1.));
                    let mut timeline = TimelineView {
                        pixels_per_beat: f32::from(width) * TICKS_PER_QUARTER as f32
                            / d.span as f32,
                        scroll_ticks: Ticks(d.start),
                    };
                    let previous = px(previous);
                    timeline.zoom_by((1. + event.delta).max(0.01), previous - area.origin.x);
                    timeline.scroll_by(previous - event.position.x);
                    d.viewport(timeline.scroll_ticks.0, timeline.width_to_duration(width).0);
                }
                TouchPhase::Ended | TouchPhase::Cancelled => d.pinch = None,
                _ => return,
            }
            cx.notify();
        });
        let labels = div()
            .id("reference-pitches")
            .relative()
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
        let labels = reference_pan(labels, true, cx);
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
                    .children([(false, "−"), (true, "+")].into_iter().enumerate().map(
                        |(i, (closer, label))| {
                            button(("reference-zoom", i), label).on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(d) = &mut view.agent.midi {
                                        d.apply(crate::agent_midi::Action::Zoom(closer));
                                    }
                                    cx.notify();
                                },
                            ))
                        },
                    ))
                    .child(
                        button("reference-velocity", Key::ToolVelocity.get(lang))
                            .bg(rgb(if d.velocity {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(d) = &mut view.agent.midi {
                                    d.drag = None;
                                    d.velocity = !d.velocity;
                                    d.selecting = false;
                                    d.pasting = false;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .h(px(30.))
                    .child(div().w(px(42.)).child("↔"))
                    .child(ruler),
            )
            .child(div().flex().h(px(324.)).child(labels).child(surface))
    }
}
