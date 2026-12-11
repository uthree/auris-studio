//! Android's touch panel for the shared mixer signal-flow graph.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use auris_i18n::{Key, Language};
use auris_session::mixer_graph::{MixerEdgeKind, MixerGraph, MixerNode, MixerPort};
use auris_session::prelude::{MixerGraphView, MixerNodePosition};
use gpui_flow::{EdgeFlow, FlowGraph, FlowNode, FlowState, Viewport};

use crate::gpui::{AnyElement, Context, Div, Entity, Stateful, Window, div, prelude::*, px, rgb};

use super::{
    Panel, PianoRoll, button, controls::history_controls_with, meter_widget::MeterReading,
    mixer::scaled_level_meter,
};

#[path = "../../auris-gpui/src/ui/mixer_graph_ui.rs"]
mod shared;

use shared::{
    Gesture, MAX_ZOOM, MIN_ZOOM, NODE_WIDTH, SIGNAL_FLOW_LENGTH, SIGNAL_FLOW_SPACING, edge_id,
    flow_edge, gesture, gesture_port, node_handles, node_id, positions, signal_flow_phase,
    strip_of, wire_activity, wire_lanes,
};

const LANGUAGE: Language = Language::English;
const FOREGROUND: u32 = 0xe2eaf4;
const ACCENT: u32 = 0x69c4bd;

fn graph_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label).px(px(8.)).h(px(32.)).text_size(px(13.))
}

pub(super) struct SignalFlow {
    state: Entity<FlowState>,
    graph: Entity<FlowGraph>,
    document: MixerGraph,
    layout: BTreeMap<String, MixerNodePosition>,
    viewport: Viewport,
    revision: Option<u64>,
    animation_started: Instant,
    animate: bool,
    selection: bool,
}

#[derive(Clone, Copy)]
enum CameraAction {
    Fit,
    ZoomIn,
    ZoomOut,
}

impl PianoRoll {
    pub(super) fn watch_signal_flow(&mut self, visible: bool) {
        if let Ok(editor) = &mut self.editor {
            editor.mixer_session().watch_mixer_signals(visible);
        }
    }

    pub(super) fn render_signal_flow(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let title = editor.document().file_stem().map_or_else(
            || Key::MixerGraph.get(LANGUAGE).into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let saved = editor
            .session()
            .project()
            .mixer_graph_view
            .clone()
            .sanitized();
        if self.signal_flow.is_none() {
            let viewport = Viewport {
                x: saved.pan_x,
                y: saved.pan_y,
                zoom: saved.zoom,
            };
            let state = cx.new(|_| {
                let mut state = FlowState::new(Vec::new(), Vec::new());
                state.externally_managed = true;
                state.connection_radius = 20.0;
                state.min_zoom = MIN_ZOOM.min(saved.zoom);
                state.max_zoom = MAX_ZOOM;
                state.set_viewport(viewport);
                state.edge_selection_color = Some(ACCENT);
                state
            });
            cx.observe(&state, |view, state, cx| view.apply_signal_flow(&state, cx))
                .detach();
            let owner = cx.entity().downgrade();
            let graph = cx.new(|cx| {
                let mut graph = FlowGraph::new(state.clone(), cx)
                    .no_node_chrome()
                    .default_renderer(move |node, _, cx| {
                        owner
                            .update(cx, |view, cx| view.signal_flow_strip(node, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    });
                graph.set_colors(
                    rgb(0x202733).into(),
                    rgb(0x354760).into(),
                    rgb(ACCENT).into(),
                    rgb(FOREGROUND).into(),
                );
                graph
            });
            let observed_state = state.clone();
            cx.observe(&graph, move |view, _, cx| {
                view.apply_signal_flow(&observed_state, cx)
            })
            .detach();
            self.signal_flow = Some(SignalFlow {
                graph,
                state: state.clone(),
                document: editor.session().mixer_graph(),
                layout: BTreeMap::new(),
                viewport,
                revision: None,
                animation_started: Instant::now(),
                animate: true,
                selection: false,
            });
            if saved.zoom == 1.0 && saved.pan_x == 0.0 && saved.pan_y == 0.0 {
                cx.on_next_frame(window, move |_, window, cx| {
                    cx.on_next_frame(window, move |view, _, cx| {
                        if view.panel == Panel::SignalFlow
                            && view.signal_flow.as_ref().is_some_and(|flow| {
                                flow.state == state && flow.viewport == viewport
                            })
                        {
                            view.signal_flow_camera(CameraAction::Fit, false, cx);
                        }
                    });
                });
            }
        }

        let flow = self.signal_flow.as_mut().expect("initialized above");
        let session = self
            .editor
            .as_mut()
            .expect("validated above")
            .mixer_session();
        let revision = session.revision();
        if flow.revision != Some(revision) && flow.state.read(cx).drag_state.is_none() {
            let document = session.mixer_graph();
            let project = session.project();
            let automatic = positions(&document, project);
            let saved = &project.mixer_graph_view.nodes;
            let layout: BTreeMap<_, _> = document
                .nodes
                .iter()
                .map(|identity| {
                    let key = identity.key();
                    let position = saved.get(&key).copied().unwrap_or_else(|| {
                        let point = automatic[identity];
                        MixerNodePosition {
                            x: point.x,
                            y: point.y,
                        }
                    });
                    (key, position)
                })
                .collect();
            let names: Vec<_> = document
                .nodes
                .iter()
                .map(|node| {
                    node.0.and_then(|id| project.track(id)).map_or_else(
                        || Key::Master.get(LANGUAGE).to_owned(),
                        |track| track.name.clone(),
                    )
                })
                .collect();
            let handles: Vec<_> = document
                .nodes
                .iter()
                .map(|node| node_handles(session, *node))
                .collect();
            let mut allowed = HashSet::new();
            for node in &document.nodes {
                let Some(source) = node.0 else {
                    continue;
                };
                for target in &document.nodes {
                    if session.can_connect_mixer(source, MixerPort::Input(*target))
                        || gesture_port(session, Gesture::Key(source, *target)).is_some()
                    {
                        allowed.insert((node_id(*node), node_id(*target)));
                    }
                }
            }
            let lanes = wire_lanes(&document);
            flow.state.update(cx, |state, _| {
                let nodes = document
                    .nodes
                    .iter()
                    .zip(names)
                    .zip(handles)
                    .map(|((identity, name), handles)| {
                        let id = node_id(*identity);
                        let pos = layout[&identity.key()];
                        let mut node = FlowNode::new(id, pos.x, pos.y)
                            .label(name)
                            .size(NODE_WIDTH, 136.0)
                            .handles(handles);
                        node.deletable = false;
                        if let Some(old) = state.get_node(&node.id) {
                            node.selected = old.selected;
                            node.z_index = old.z_index;
                            node.measured_width = old.measured_width;
                            node.measured_height = old.measured_height;
                        }
                        node
                    })
                    .collect();
                let edges = document
                    .edges
                    .iter()
                    .map(|edge| {
                        let id = edge_id(edge);
                        let color = match edge.kind {
                            MixerEdgeKind::Output {
                                tap: auris_session::prelude::Tap::PostFader,
                                ..
                            } => 0x63a8e3,
                            MixerEdgeKind::Output { .. } => 0xd4aa6e,
                            MixerEdgeKind::Sidechain { .. } => 0xdf95be,
                            MixerEdgeKind::Notes => 0xa299df,
                        };
                        let mut wire = flow_edge(edge, color, lanes[&id], LANGUAGE);
                        wire.selected = state.edges.iter().any(|old| old.id == id && old.selected);
                        wire
                    })
                    .collect();
                state.set_nodes(nodes);
                state.set_edges(edges);
                state.allowed_connections = Some(allowed);
            });
            flow.document = document;
            flow.layout = layout;
            flow.revision = Some(revision);
        }
        let zoom = flow.state.update(cx, |state, _| {
            state.edge_flow = flow.animate.then_some(EdgeFlow {
                phase: signal_flow_phase(flow.animation_started.elapsed()),
                spacing: SIGNAL_FLOW_SPACING,
                length: SIGNAL_FLOW_LENGTH,
                color: FOREGROUND,
            });
            for (wire, edge) in state.edges.iter_mut().zip(&flow.document.edges) {
                wire.activity = wire_activity(session.mixer_edge_peak(edge));
                wire.animated = flow.animate;
            }
            state.viewport.zoom
        });
        let graph = flow.graph.clone();
        graph.update(cx, |_, cx| cx.notify());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pb(px(5.))
                    .child(
                        graph_button("flow-console", Key::MixerConsole.get(LANGUAGE)).on_click(
                            cx.listener(|view, _, _, cx| view.show_panel(Panel::Mixer, cx)),
                        ),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(
                        graph_button(
                            "flow-play",
                            if self.audio.playing { "Stop" } else { "Play" },
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.toggle_playback(cx))),
                    )
                    .child(
                        graph_button("flow-save", "Save")
                            .on_click(cx.listener(|view, _, _, cx| view.save_current_project(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .pb(px(5.))
                    .child(
                        graph_button("flow-arrange", Key::MixerLayout.get(LANGUAGE))
                            .on_click(cx.listener(|view, _, _, cx| view.arrange_signal_flow(cx))),
                    )
                    .children(
                        [
                            (
                                "flow-fit",
                                Key::MixerFitView.get(LANGUAGE),
                                CameraAction::Fit,
                            ),
                            ("flow-zoom-out", "−", CameraAction::ZoomOut),
                            ("flow-zoom-in", "+", CameraAction::ZoomIn),
                        ]
                        .map(|(id, label, action)| {
                            graph_button(id, label).on_click(cx.listener(move |view, _, _, cx| {
                                view.signal_flow_camera(action, true, cx)
                            }))
                        }),
                    )
                    .child(format!("{:.0}%", zoom * 100.0))
                    .child(
                        graph_button("flow-animate", Key::MixerAnimateSignals.get(LANGUAGE))
                            .bg(rgb(if flow.animate { 0x26635f } else { 0x354760 }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(flow) = view.signal_flow.as_mut() {
                                    flow.animate = !flow.animate;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        graph_button("flow-delete", Key::MenuDelete.get(LANGUAGE))
                            .opacity(if flow.selection { 1.0 } else { 0.55 })
                            .on_click(
                                cx.listener(|view, _, _, cx| view.delete_signal_flow_edges(cx)),
                            ),
                    )
                    .child(history_controls_with(cx, |label| {
                        graph_button(label, label)
                    })),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(graph),
            )
    }

    fn signal_flow_strip(&mut self, node: &FlowNode, cx: &mut Context<Self>) -> AnyElement {
        let Some(identity) = self
            .signal_flow
            .as_ref()
            .and_then(|flow| {
                flow.document
                    .nodes
                    .iter()
                    .find(|identity| node_id(**identity) == node.id)
            })
            .copied()
        else {
            return div().into_any_element();
        };
        let Ok(editor) = &self.editor else {
            return div().into_any_element();
        };
        let Some(strip) = strip_of(editor.session().project(), identity.0) else {
            return div().into_any_element();
        };
        let (peaks, stereo, clipped) = editor.mixer_meter(identity.0);
        let color = identity
            .0
            .and_then(|id| editor.track_rows().find(|row| row.id == id))
            .map_or(ACCENT, |row| row.color & 0xffffff);
        let scale = self
            .signal_flow
            .as_ref()
            .expect("strip belongs to flow")
            .state
            .read(cx)
            .viewport
            .zoom;
        let inserts = strip.effects.iter().map(|effect| {
            div()
                .truncate()
                .px(px(4. * scale))
                .rounded(px(3. * scale))
                .bg(rgb(0x303c50))
                .child(editor.insert_name(effect))
        });
        div()
            .w(px(NODE_WIDTH * scale))
            .p(px(7. * scale))
            .gap(px(4. * scale))
            .flex()
            .flex_col()
            .border_1()
            .rounded(px(5. * scale))
            .border_color(rgb(if node.selected { ACCENT } else { color }))
            .bg(rgb(0x252f40))
            .text_color(rgb(FOREGROUND))
            .text_size(px(12. * scale))
            .child(div().truncate().child(node.label.clone()))
            .children(inserts)
            .child(scaled_level_meter(
                "Level",
                MeterReading { peaks, stereo },
                clipped,
                scale,
            ))
            .child(
                button(
                    ("flow-strip", identity.0.map_or(0, |id| id.0)),
                    Key::Mixer.get(LANGUAGE),
                )
                .px(px(8. * scale))
                .h(px(26. * scale))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.open_signal_flow_strip(identity, cx);
                })),
            )
            .into_any_element()
    }

    fn open_signal_flow_strip(&mut self, identity: MixerNode, cx: &mut Context<Self>) {
        self.edit(
            |editor| {
                if let Some(id) = identity.0 {
                    let index = editor
                        .track_rows()
                        .position(|track| track.id == id)
                        .ok_or("No such track")?;
                    editor.select(index as i32)?;
                }
                Ok(())
            },
            cx,
        );
        self.master_mixer = identity.0.is_none();
        self.show_panel(Panel::Mixer, cx);
    }

    fn signal_flow_camera(&mut self, action: CameraAction, persist: bool, cx: &mut Context<Self>) {
        let Some(flow) = self.signal_flow.as_mut() else {
            return;
        };
        flow.state.update(cx, |state, _| {
            let Some(bounds) = state.canvas_bounds else {
                return;
            };
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            match action {
                CameraAction::Fit => state.fit_view(10.0, width, height),
                CameraAction::ZoomIn => state.zoom_in(width, height),
                CameraAction::ZoomOut => state.zoom_out(width, height),
            }
            if !persist {
                flow.viewport = state.viewport;
            }
        });
        let state = flow.state.clone();
        self.apply_signal_flow(&state, cx);
        cx.notify();
    }

    fn arrange_signal_flow(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &self.signal_flow else {
            return;
        };
        let baseline = flow.layout.clone();
        self.edit(
            |editor| {
                let session = editor.mixer_session();
                let document = session.mixer_graph();
                let layout = positions(&document, session.project())
                    .into_iter()
                    .map(|(node, pos)| (node.key(), MixerNodePosition { x: pos.x, y: pos.y }))
                    .collect();
                if layout != baseline {
                    session.seed_mixer_node_positions(&baseline);
                    session.arrange_mixer_nodes(layout);
                }
                Ok(())
            },
            cx,
        );
    }

    fn delete_signal_flow_edges(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &self.signal_flow else {
            return;
        };
        let selected: HashSet<_> = flow
            .state
            .read(cx)
            .edges
            .iter()
            .filter(|wire| wire.selected && wire.deletable)
            .map(|wire| wire.id.clone())
            .collect();
        if selected.is_empty() {
            return;
        }
        let layout = flow.layout.clone();
        self.edit(
            |editor| {
                let session = editor.mixer_session();
                let edges: Vec<_> = session
                    .mixer_graph()
                    .edges
                    .into_iter()
                    .filter(|edge| selected.contains(&edge_id(edge)))
                    .collect();
                session.seed_mixer_node_positions(&layout);
                session.disconnect_mixer_edges(&edges)?;
                Ok(())
            },
            cx,
        );
    }

    fn apply_signal_flow(&mut self, state: &Entity<FlowState>, cx: &mut Context<Self>) {
        let Some(flow) = self
            .signal_flow
            .as_mut()
            .filter(|flow| flow.state == *state)
        else {
            return;
        };
        let Ok(editor) = &mut self.editor else {
            return;
        };
        let session = editor.mixer_session();
        if self.panel != Panel::SignalFlow || self.project_browser.open {
            return;
        }
        let (pending, activated) = state.update(cx, |state, _| {
            (
                std::mem::take(&mut state.pending_connections),
                state.pending_node_activation.take(),
            )
        });
        let activated = activated.and_then(|node| {
            flow.document
                .nodes
                .iter()
                .find(|identity| node_id(**identity) == node)
                .copied()
        });
        let visual = state.read(cx);
        let selected = visual
            .edges
            .iter()
            .any(|wire| wire.selected && wire.deletable);
        let mut repaint = std::mem::replace(&mut flow.selection, selected) != selected;
        // A preference change or an undo can advance the document while a notification is queued.
        if flow.revision == Some(session.revision()) && visual.drag_state.is_none() {
            let moves: BTreeMap<_, _> = flow
                .document
                .nodes
                .iter()
                .filter_map(|identity| {
                    let node = visual.get_node(&node_id(*identity))?;
                    let position = MixerNodePosition {
                        x: node.position.x,
                        y: node.position.y,
                    };
                    let key = identity.key();
                    (flow.layout.get(&key) != Some(&position)).then_some((key, position))
                })
                .collect();
            if !moves.is_empty() {
                session.seed_mixer_node_positions(&flow.layout);
                repaint |= session.move_mixer_nodes(moves);
            }
        }
        if !visual.touch_camera_active() && visual.viewport != flow.viewport {
            flow.viewport = visual.viewport;
            let mut stored: MixerGraphView = session.project().mixer_graph_view.clone();
            stored.zoom = flow.viewport.zoom;
            stored.pan_x = flow.viewport.x;
            stored.pan_y = flow.viewport.y;
            session.set_mixer_graph_view(stored);
            repaint = true;
        }
        for connection in pending {
            let document = session.mixer_graph();
            let port =
                gesture(&document, &connection).and_then(|gesture| gesture_port(session, gesture));
            let result = port.map(|(source, port)| {
                session.seed_mixer_node_positions(&flow.layout);
                session.connect_mixer(source, port)
            });
            self.message = match result {
                Some(Ok(true)) => None,
                Some(Err(error)) => Some(error.to_string().into()),
                _ => Some(Key::MixerConnectionRejected.get(LANGUAGE).into()),
            };
            repaint = true;
        }
        if let Some(node) = activated {
            self.open_signal_flow_strip(node, cx);
        } else if repaint {
            cx.notify();
        }
    }
}
