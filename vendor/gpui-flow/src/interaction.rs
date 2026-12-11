//! Pointer operations shared by the mouse and touch transports.

#[cfg(not(target_os = "android"))]
use crate::PixelsExt;
use crate::{store::FlowState, types::*};

impl FlowState {
    pub(crate) fn begin_node_drag(
        &mut self,
        node_id: &NodeId,
        mouse: (f32, f32),
        multi: bool,
    ) -> bool {
        // Don't start node drag if we're connecting
        if self.connecting.is_some() {
            return false;
        }

        // Preserve a selected group when dragging any of its nodes.
        let selected = self.get_node(node_id).is_some_and(|n| n.selected);
        if !multi && !selected {
            for n in &mut self.nodes {
                n.selected = false;
            }
        }
        // Z-index elevation
        let max_z = self.nodes.iter().map(|n| n.z_index).max().unwrap_or(0);
        if let Some(n) = self.get_node_mut(node_id) {
            n.selected = !n.selected || !multi;
            if n.selected {
                n.z_index = max_z + 1;
            }
        }

        // Start drag — collect all selected nodes
        let mut node_origins = Vec::new();
        if let Some(n) = self.get_node(node_id) {
            if n.selected && n.draggable {
                for n in &self.nodes {
                    if n.selected && n.draggable {
                        node_origins.push((n.id.clone(), n.position));
                    }
                }
            }
        }

        if !node_origins.is_empty() {
            self.push_undo();
            self.drag_state = Some(DragState {
                origin_mouse: mouse,
                node_origins,
            });
            for n in &mut self.nodes {
                if n.selected && n.draggable {
                    n.dragging = true;
                }
            }
            // Hosts group the following position updates into one document edit.
            return true;
        }
        false
    }

    pub(crate) fn move_pointer(&mut self, (mx, my): (f32, f32)) -> bool {
        // Box selection
        if let Some(ref mut sel) = self.selection_box {
            sel.current = (mx, my);
            // Select nodes whose screen bounds intersect the box
            let (sx, sy, ex, ey) = (
                sel.start.0.min(sel.current.0),
                sel.start.1.min(sel.current.1),
                sel.start.0.max(sel.current.0),
                sel.start.1.max(sel.current.1),
            );
            let mut viewport = self.viewport;
            viewport.x += self.origin.0;
            viewport.y += self.origin.1;
            for node in &mut self.nodes {
                if node.hidden {
                    continue;
                }
                let (nx, ny) = viewport.flow_to_screen(node.position);
                let nw = node.measured_width.map(|p| p.as_f32()).unwrap_or(150.0);
                let nh = node.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);
                // AABB intersection
                let intersects = nx < ex && nx + nw > sx && ny < ey && ny + nh > sy;
                node.selected = intersects;
            }
            return true;
        }
        // Connection dragging with snap-to-handle
        else if let Some(mut draft) = self.connecting.take() {
            let snap = self.find_snap_target(&draft, mx, my);
            if let Some(ref target) = snap {
                draft.to_point = target.point;
            } else {
                draft.to_point = (mx, my);
            }
            draft.snap_target = snap;
            self.connecting = Some(draft);
            return true;
        }
        // Node dragging
        else if let Some(ref drag) = self.drag_state {
            let dx = (mx - drag.origin_mouse.0) / self.viewport.zoom;
            let dy = (my - drag.origin_mouse.1) / self.viewport.zoom;

            let origins = drag.node_origins.clone();
            let snap = self.snap_to_grid;
            let snap_grid = self.snap_grid;
            for (node_id, origin) in &origins {
                let mut new_x = origin.x + dx;
                let mut new_y = origin.y + dy;

                if snap {
                    let (gx, gy) = snap_grid;
                    new_x = (new_x / gx).round() * gx;
                    new_y = (new_y / gy).round() * gy;
                }

                if let Some(node) = self.get_node_mut(node_id) {
                    node.position = FlowPoint::new(new_x, new_y);
                }
            }
            return true;
        }
        // Canvas panning
        else if let Some(pan) = self.pan_drag {
            self.viewport.x = pan.start_viewport.0 + (mx - pan.start_mouse.0);
            self.viewport.y = pan.start_viewport.1 + (my - pan.start_mouse.1);
            return true;
        }
        false
    }

    pub(crate) fn finish_pointer(&mut self) -> bool {
        let mut changed = self.selection_box.take().is_some();
        changed |= self.pan_drag.take().is_some();

        if let Some(draft) = self.connecting.take() {
            if let Some(snap) = draft.snap_target {
                // Complete the connection
                let (source, target, source_handle, target_handle) =
                    if draft.from_type == HandleType::Source {
                        (
                            draft.from_node.clone(),
                            snap.node_id.clone(),
                            draft.from_handle.clone(),
                            snap.handle_id.clone(),
                        )
                    } else {
                        (
                            snap.node_id.clone(),
                            draft.from_node.clone(),
                            snap.handle_id.clone(),
                            draft.from_handle.clone(),
                        )
                    };

                let connection = Connection {
                    source,
                    target,
                    source_handle,
                    target_handle,
                };

                self.complete_connection(connection);
            }
            // else: connection cancelled (no snap target)
            changed = true;
        }
        if self.drag_state.take().is_some() {
            for n in &mut self.nodes {
                n.dragging = false;
            }
            changed = true;
        }

        changed
    }
}
