//! Android's touch panel for the shared mixer signal-flow graph.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use auris_i18n::Key;
use auris_session::mixer_graph::{MixerEdgeKind, MixerGraph, MixerNode, MixerPort};
use auris_session::prelude::{MixerGraphView, MixerNodePosition};
use gpui_flow::{EdgeFlow, EdgeId, FlowGraph, FlowNode, FlowState, TouchMenu, Viewport};

use crate::gpui::{Context, Div, Entity, Stateful, Window, div, prelude::*, px, rgb};

use super::{Panel, PianoRoll, button, controls::history_controls_with};

#[path = "gpui_signal_conversion.rs"]
mod conversion;
#[path = "gpui_signal_menu.rs"]
mod menu;
#[path = "../../auris-gpui/src/ui/mixer_note_ui.rs"]
pub(super) mod mixer_note_ui;
#[path = "../../auris-gpui/src/ui/mixer_graph_ui.rs"]
mod shared;
#[path = "gpui_signal_strip.rs"]
mod strip;

use menu::GraphMenu;

use shared::{
    Gesture, MAX_ZOOM, MIN_ZOOM, NODE_WIDTH, SIGNAL_FLOW_LENGTH, SIGNAL_FLOW_SPACING, edge_id,
    flow_edge, gesture, gesture_port, node_handles, node_id, positions, signal_flow_phase,
    wire_activity, wire_details, wire_lanes,
};

fn graph_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label)
        .px(px(8.))
        .h(px(32.))
        .flex_shrink_0()
        .text_size(crate::gpui::rems(13. / 16.))
}

fn apply_graph_colors(graph: &mut FlowGraph) {
    let colors = palette();
    graph.set_colors(
        rgb(colors.background).into(),
        rgb(colors.grid_bar).into(),
        rgb(colors.accent).into(),
        rgb(colors.text).into(),
    );
}

pub(super) struct SignalFlow {
    state: Entity<FlowState>,
    graph: Entity<FlowGraph>,
    background: u32,
    document: MixerGraph,
    layout: BTreeMap<String, MixerNodePosition>,
    viewport: Viewport,
    revision: Option<u64>,
    animation_started: Instant,
    animate: bool,
    selection: Option<EdgeId>,
    return_panel: Option<Panel>,
    menu: Option<GraphMenu>,
    conversion: Option<Arc<conversion::Conversion>>,
}

impl SignalFlow {
    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub(super) fn close_menu(&mut self) {
        self.menu = None;
    }
}

impl Drop for SignalFlow {
    fn drop(&mut self) {
        if let Some(work) = &self.conversion {
            work.cancel();
        }
    }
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
            || Key::MixerGraph.get(ui_language()).into(),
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
                state.touch_menus = true;
                state.connection_radius = 20.0;
                state.min_zoom = MIN_ZOOM.min(saved.zoom);
                state.max_zoom = MAX_ZOOM;
                state.set_viewport(viewport);
                state.edge_selection_color = Some(palette().accent);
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
                apply_graph_colors(&mut graph);
                graph
            });
            let observed_state = state.clone();
            cx.observe(&graph, move |view, _, cx| {
                view.apply_signal_flow(&observed_state, cx)
            })
            .detach();
            self.signal_flow = Some(SignalFlow {
                graph,
                background: palette().background,
                state: state.clone(),
                document: editor.session().mixer_graph(),
                layout: BTreeMap::new(),
                viewport,
                revision: None,
                animation_started: Instant::now(),
                animate: true,
                selection: None,
                return_panel: None,
                menu: None,
                conversion: None,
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
        if flow.background != palette().background {
            flow.background = palette().background;
            flow.graph.update(cx, |graph, cx| {
                apply_graph_colors(graph);
                cx.notify();
            });
            flow.state.update(cx, |state, _| {
                state.edge_selection_color = Some(palette().accent)
            });
            flow.revision = None;
        }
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
                        || Key::Master.get(ui_language()).to_owned(),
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
                            MixerEdgeKind::Output { .. } => palette().warning,
                            MixerEdgeKind::Sidechain { .. } => 0xdf95be,
                            MixerEdgeKind::Notes => 0xa299df,
                        };
                        let mut wire = flow_edge(edge, color, lanes[&id], ui_language());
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
                color: palette().text,
            });
            for (wire, edge) in state.edges.iter_mut().zip(&flow.document.edges) {
                wire.activity = wire_activity(session.mixer_edge_peak(edge));
                wire.animated = flow.animate;
            }
            state.viewport.zoom
        });
        let editor = self.editor.as_ref().expect("validated above");
        let selected = flow
            .state
            .read(cx)
            .edges
            .iter()
            .find(|edge| edge.selected)
            .and_then(|wire| {
                flow.document
                    .edges
                    .iter()
                    .find(|edge| edge_id(edge) == wire.id)
            });
        let details = selected.and_then(|edge| {
            wire_details(
                editor.project(),
                edge,
                editor.session().mixer_edge_peak(edge),
                ui_language(),
                |effect| editor.insert_name(effect, crate::gpui_roll::ui_language()),
            )
        });
        let graph = flow.graph.clone();
        let menu = flow.menu;
        if menu.is_none() {
            graph.update(cx, |_, cx| cx.notify());
        }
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
                    .id("signal-transport")
                    .flex_shrink_0()
                    .overflow_x_scroll()
                    .pb(px(5.))
                    .child(
                        graph_button("flow-console", Key::MixerConsole.get(ui_language()))
                            .on_click(
                                cx.listener(|view, _, _, cx| view.show_panel(Panel::Mixer, cx)),
                            ),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(
                        graph_button(
                            "flow-play",
                            if self.audio.playing {
                                auris_i18n::Key::WorkshopStop.get(ui_language())
                            } else {
                                auris_i18n::Key::MobilePlay.get(ui_language())
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.toggle_playback(cx))),
                    )
                    .child(
                        graph_button("flow-save", auris_i18n::Key::CmdSave.get(ui_language()))
                            .on_click(cx.listener(|view, _, _, cx| view.save_current_project(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .id("signal-tools")
                    .min_h_0()
                    .max_h(crate::gpui::relative(0.32))
                    .overflow_y_scroll()
                    .gap(px(4.))
                    .pb(px(5.))
                    .child(
                        graph_button("flow-new-track", Key::MenuNewTrack.get(ui_language()))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.open_signal_menu(GraphMenu::Canvas(None), cx);
                            })),
                    )
                    .child(
                        graph_button("flow-arrange", Key::MixerLayout.get(ui_language()))
                            .on_click(cx.listener(|view, _, _, cx| view.arrange_signal_flow(cx))),
                    )
                    .children(
                        [
                            (
                                "flow-fit",
                                Key::MixerFitView.get(ui_language()),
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
                        graph_button("flow-animate", Key::MixerAnimateSignals.get(ui_language()))
                            .bg(rgb(if flow.animate {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(flow) = view.signal_flow.as_mut() {
                                    flow.animate = !flow.animate;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        graph_button("flow-delete", Key::MenuDelete.get(ui_language()))
                            .opacity(if flow.selection.is_some() { 1.0 } else { 0.55 })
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
                    .child(if let Some(menu) = menu {
                        self.render_signal_menu(menu, cx).into_any_element()
                    } else {
                        graph.into_any_element()
                    }),
            )
            .children(self.render_signal_conversion(cx))
            .children(details.map(|details| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .p(px(5.))
                    .id("signal-details")
                    .min_h_0()
                    .max_h(crate::gpui::relative(0.22))
                    .overflow_y_scroll()
                    .text_size(crate::gpui::rems(12. / 16.))
                    .child(details.kind)
                    .children(
                        [
                            (Key::MixerConnectionFrom, details.source),
                            (Key::MixerConnectionTo, details.target),
                            (Key::MixerSignalLevel, details.level),
                        ]
                        .map(|(label, value)| {
                            div()
                                .flex()
                                .gap(px(4.))
                                .max_w_full()
                                .flex_wrap()
                                .child(
                                    div()
                                        .text_color(rgb(palette().muted))
                                        .child(label.get(ui_language())),
                                )
                                .child(value)
                        }),
                    )
            }))
    }

    fn open_signal_flow_strip(
        &mut self,
        identity: MixerNode,
        panel: Panel,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = identity.0 {
            let Some(index) = self
                .editor
                .as_ref()
                .ok()
                .and_then(|editor| editor.project().track_index(id))
            else {
                return;
            };
            self.edit(|editor| editor.select(index as i32), cx);
        }
        if let Some(flow) = &mut self.signal_flow {
            flow.return_panel = Some(panel);
        }
        self.master_mixer = identity.0.is_none();
        self.show_panel(panel, cx);
    }

    pub(super) fn graph_mixer_back(&self, default: Panel) -> Panel {
        if self.signal_flow.as_ref().and_then(|flow| flow.return_panel) == Some(self.panel) {
            Panel::SignalFlow
        } else {
            default
        }
    }

    pub(super) fn leave_graph_mixer_subpanel(&mut self, to: Panel) {
        if !matches!(
            to,
            Panel::Routing
                | Panel::Effects
                | Panel::EffectCatalog
                | Panel::EffectParameters
                | Panel::EffectSidechain
                | Panel::TrackColor
                | Panel::Recording
                | Panel::Arrangement
                | Panel::Analysis
        ) && let Some(flow) = &mut self.signal_flow
        {
            flow.return_panel = None;
            flow.menu = None;
        }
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
        let (pending, activated, context) = state.update(cx, |state, _| {
            (
                std::mem::take(&mut state.pending_connections),
                state.pending_node_activation.take(),
                state.pending_touch_menu.take(),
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
            .find(|wire| wire.selected && wire.deletable)
            .map(|wire| wire.id.clone());
        let mut repaint = flow.selection != selected;
        flow.selection = selected;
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
                _ => Some(Key::MixerConnectionRejected.get(ui_language()).into()),
            };
            repaint = true;
        }
        let context = match context {
            Some(TouchMenu::Node(id)) => flow
                .document
                .nodes
                .iter()
                .copied()
                .find(|node| node_id(*node) == id)
                .map(GraphMenu::Node),
            Some(TouchMenu::Canvas(position)) => Some(GraphMenu::Canvas(Some(position))),
            None => None,
        };
        if let Some(menu) = context {
            self.open_signal_menu(menu, cx);
        } else if let Some(node) = activated {
            self.open_signal_flow_strip(node, Panel::Mixer, cx);
        } else if repaint {
            cx.notify();
        }
    }
}
