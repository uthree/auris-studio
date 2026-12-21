use std::{cell::Cell, rc::Rc};

use crate::gpui::{
    App, Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Stateful, Window, canvas, prelude::*,
};

use super::PianoRoll;

/// GPUI synthesizes mouse presses for taps, but gives touch drags their own
/// event stream. Keep the gesture state machine independent of that transport.
#[derive(Clone, Copy)]
pub(crate) enum Pointer {
    Start,
    Move,
    End,
    Cancel,
}

pub(crate) fn pointer_input(
    surface: Stateful<Div>,
    cx: &Context<PianoRoll>,
    pointer: impl Fn(&mut PianoRoll, Bounds<Pixels>, Pointer, Point<Pixels>, &mut Context<PianoRoll>)
    + 'static,
) -> Stateful<Div> {
    pointer_input_with_kind(surface, cx, move |view, area, phase, position, _, cx| {
        pointer(view, area, phase, position, cx);
    })
}

pub(super) fn pointer_input_with_kind(
    surface: Stateful<Div>,
    cx: &Context<PianoRoll>,
    pointer: impl Fn(
        &mut PianoRoll,
        Bounds<Pixels>,
        Pointer,
        Point<Pixels>,
        bool,
        &mut Context<PianoRoll>,
    ) + 'static,
) -> Stateful<Div> {
    surface_input(surface, cx, false, None, pointer)
}

/// Keep a scrolling surface in control when it moves past the original contact.
pub(super) fn scrolling_input(
    surface: Stateful<Div>,
    cx: &Context<PianoRoll>,
    origin: Option<Point<Pixels>>,
    pointer: impl Fn(&mut PianoRoll, Bounds<Pixels>, Pointer, Point<Pixels>, &mut Context<PianoRoll>)
    + 'static,
) -> Stateful<Div> {
    surface_input(
        surface,
        cx,
        true,
        origin,
        move |view, area, phase, position, _, cx| {
            pointer(view, area, phase, position, cx);
        },
    )
}

fn surface_input(
    surface: Stateful<Div>,
    cx: &Context<PianoRoll>,
    _scrolling: bool,
    _origin: Option<Point<Pixels>>,
    pointer: impl Fn(
        &mut PianoRoll,
        Bounds<Pixels>,
        Pointer,
        Point<Pixels>,
        bool,
        &mut Context<PianoRoll>,
    ) + 'static,
) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(None));
    let layout = bounds.clone();
    let deliver = Rc::new(
        cx.listener(move |view, &(area, phase, position, touch), _, cx| {
            pointer(view, area, phase, position, touch, cx);
        }),
    );
    #[cfg(target_os = "android")]
    let dispatch_touch = deliver.clone();
    let mouse_input = move |phase| {
        let bounds = bounds.clone();
        let deliver = deliver.clone();
        move |position, window: &mut Window, cx: &mut App| {
            if let Some(area) = bounds.get() {
                deliver(&(area, phase, position, false), window, cx);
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
                        // Scrollable parents can leave a surface laid out under a toolbar.
                        // Only start gestures within the visible part of the surface.
                        let visible = _area.intersect(&_window.content_mask().bounds);
                        _window.on_mouse_event(
                            move |event: &TouchDragEvent, dispatch_phase, window, cx| {
                                let captured = !matches!(event.phase, TouchPhase::Started)
                                    && _origin == Some(event.start_position);
                                if captured {
                                    if dispatch_phase != DispatchPhase::Capture {
                                        return;
                                    }
                                } else if dispatch_phase != DispatchPhase::Bubble
                                    || !visible.contains(&event.start_position)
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
                                // GPUI recognizes a drag after the finger has already moved.
                                let position = if _scrolling && matches!(phase, Pointer::Start) {
                                    event.start_position
                                } else {
                                    event.position
                                };
                                dispatch(&(_area, phase, position, true), window, cx);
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
