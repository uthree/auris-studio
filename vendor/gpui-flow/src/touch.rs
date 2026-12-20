//! Native Android gestures for the flow canvas.

use std::time::{Duration, Instant};

use gpui::{
    Bounds, DispatchPhase, Entity, EntityId, PinchEvent, Pixels, Point, TouchDragEvent, TouchPhase,
    Window,
};

use crate::{FlowState, types::*};

/// The graph object under a stationary touch when it is released.
pub enum TouchMenu {
    /// A card under the finger.
    Node(NodeId),
    /// Empty space, in flow coordinates.
    Canvas(FlowPoint),
}

const LONG_PRESS: Duration = Duration::from_millis(500);

pub(crate) struct Pinch {
    previous: Point<Pixels>,
    initial: Viewport,
}

pub(crate) fn register(
    bounds: Bounds<Pixels>,
    state: Entity<FlowState>,
    graph: EntityId,
    window: &mut Window,
) {
    let drag = state.clone();
    window.on_mouse_event(move |event: &TouchDragEvent, dispatch, window, cx| {
        if dispatch != DispatchPhase::Bubble || !bounds.contains(&event.start_position) {
            return;
        }
        let state = drag.read(cx);
        if state.pinch.is_some()
            || (event.phase != TouchPhase::Started && state.touch_started_at.is_none())
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        let start = (
            event.start_position.x.as_f32(),
            event.start_position.y.as_f32(),
        );
        let position = (event.position.x.as_f32(), event.position.y.as_f32());
        drag.update(cx, |state, cx| match event.phase {
            TouchPhase::Started => {
                state.touch_started_at = Some(Instant::now());
                state.touch_moved = false;
            }
            TouchPhase::Moved | TouchPhase::Ended => {
                if !state.touch_moved && (position.0 - start.0).hypot(position.1 - start.1) >= 6.0 {
                    state.start_touch(start);
                    state.touch_moved = true;
                }
                if state.touch_moved {
                    state.move_pointer(position);
                }
                if event.phase == TouchPhase::Ended {
                    let held = state
                        .touch_started_at
                        .take()
                        .is_some_and(|started| started.elapsed() >= LONG_PRESS);
                    if state.touch_moved {
                        state.finish_pointer();
                    } else if held && state.touch_menus {
                        state.hold_touch(position);
                    } else {
                        state.tap_touch(position);
                    }
                    state.touch_moved = false;
                    cx.notify();
                }
            }
            TouchPhase::Cancelled => {
                state.cancel_touch();
                cx.notify();
            }
        });
        cx.notify(graph);
    });

    window.on_mouse_event(move |event: &PinchEvent, dispatch, window, cx| {
        if dispatch != DispatchPhase::Bubble {
            return;
        }
        let belongs = match event.phase {
            TouchPhase::Started => bounds.contains(&event.position),
            _ => state.read(cx).pinch.is_some(),
        };
        if !belongs {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        state.update(cx, |state, cx| match event.phase {
            TouchPhase::Started => {
                state.cancel_touch();
                state.pinch = Some(Pinch {
                    previous: event.position,
                    initial: state.viewport,
                });
            }
            TouchPhase::Moved => {
                let pinch = state.pinch.as_mut().expect("checked above");
                let previous = pinch.previous;
                pinch.previous = event.position;
                let anchor = previous - bounds.origin;
                state.zoom_at(
                    state.viewport.zoom * (1.0 + event.delta).max(0.01),
                    anchor.x.as_f32(),
                    anchor.y.as_f32(),
                );
                let offset = event.position - previous;
                state.viewport.x += offset.x.as_f32();
                state.viewport.y += offset.y.as_f32();
            }
            TouchPhase::Ended => {
                state.pinch = None;
                cx.notify();
            }
            TouchPhase::Cancelled => {
                if let Some(pinch) = state.pinch.take() {
                    state.viewport = pinch.initial;
                }
                cx.notify();
            }
        });
        cx.notify(graph);
    });
}

impl FlowState {
    /// Whether a pan or pinch is active and its camera should still be treated as a preview.
    pub fn touch_camera_active(&self) -> bool {
        self.pan_drag.is_some() || self.pinch.is_some()
    }

    fn start_touch(&mut self, start: (f32, f32)) {
        let hit = self
            .nodes
            .iter()
            .filter(|node| !node.hidden && node.connectable)
            .flat_map(|node| node.handles.iter().map(move |handle| (node, handle)))
            .filter(|(_, handle)| handle.is_connectable)
            .filter_map(|(node, handle)| {
                let center = self.find_handle_center(&node.id, &handle.id, handle.position)?;
                let distance = (center.0 - start.0).hypot(center.1 - start.1);
                (distance <= 15.0).then_some((distance, node, handle, center))
            })
            .min_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| b.1.z_index.cmp(&a.1.z_index))
            });
        if let Some((_, node, handle, center)) = hit {
            self.connecting = Some(ConnectionDraft {
                from_node: node.id.clone(),
                from_handle: handle.id.clone(),
                from_type: handle.handle_type,
                from_position: handle.position,
                from_point: center,
                to_point: start,
                snap_target: None,
            });
            return;
        }

        if let Some(node) = self.node_at(start) {
            self.begin_node_drag(&node, start, false);
        } else {
            self.pan_drag = Some(PanDragState {
                start_mouse: start,
                start_viewport: (self.viewport.x, self.viewport.y),
            });
        }
    }

    fn node_at(&self, start: (f32, f32)) -> Option<NodeId> {
        self.nodes
            .iter()
            .filter(|node| !node.hidden)
            .filter(|node| {
                let (x, y) = self.viewport.flow_to_screen(node.position);
                let x = x + self.origin.0;
                let y = y + self.origin.1;
                let w = node.measured_width.map_or(150.0, Pixels::as_f32);
                let h = node.measured_height.map_or(40.0, Pixels::as_f32);
                start.0 >= x && start.0 < x + w && start.1 >= y && start.1 < y + h
            })
            .max_by_key(|node| node.z_index)
            .map(|node| node.id.clone())
    }

    fn tap_touch(&mut self, (x, y): (f32, f32)) {
        if let Some(id) = crate::edges::hit_test_hover_edges(self, x, y, 11.0) {
            self.select_edge(&id, false);
        } else if let Some(node) = self.node_at((x, y)) {
            self.pending_node_activation = Some(node);
        } else {
            for node in &mut self.nodes {
                node.selected = false;
            }
            for wire in &mut self.edges {
                wire.selected = false;
            }
        }
    }

    fn hold_touch(&mut self, (x, y): (f32, f32)) {
        if let Some(node) = self.node_at((x, y)) {
            self.pending_touch_menu = Some(TouchMenu::Node(node));
        } else if let Some(wire) = crate::edges::hit_test_hover_edges(self, x, y, 11.0) {
            self.select_edge(&wire, false);
        } else {
            let point = self
                .viewport
                .screen_to_flow(x - self.origin.0, y - self.origin.1);
            self.pending_touch_menu = Some(TouchMenu::Canvas(point));
        }
    }

    fn cancel_touch(&mut self) {
        self.touch_started_at = None;
        self.touch_moved = false;
        self.connecting = None;
        if let Some(drag) = self.drag_state.take() {
            for (id, position) in drag.node_origins {
                if let Some(node) = self.get_node_mut(&id) {
                    node.position = position;
                    node.dragging = false;
                }
            }
        }
        if let Some(pan) = self.pan_drag.take() {
            (self.viewport.x, self.viewport.y) = pan.start_viewport;
        }
    }
}
