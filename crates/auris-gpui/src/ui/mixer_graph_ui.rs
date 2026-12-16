//! The signal-flow projection used by both GPUI frontends.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use auris_i18n::{Key, Language};
use auris_session::mixer_graph::{MixerEdge, MixerEdgeKind, MixerGraph, MixerNode, MixerPort};
use auris_session::prelude::*;
use gpui_flow::NodeId as SharedString;
use gpui_flow::{Connection, EdgeStroke, FlowEdge, FlowPoint, HandleDef, HandlePosition};

/// A track the canvas menu can add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewMixerTrack {
    /// An instrument track playing the default instrument.
    Instrument,
    /// A drum track with the built-in kit.
    Drum,
    /// A singer track.
    Singer,
    /// An empty audio track.
    Audio,
    /// A summing bus.
    Bus,
}

impl NewMixerTrack {
    pub(super) const CHOICES: [Self; 5] = [
        Self::Instrument,
        Self::Drum,
        Self::Singer,
        Self::Audio,
        Self::Bus,
    ];

    pub(super) fn label(self) -> Key {
        match self {
            Self::Instrument => Key::MenuNewInstrumentTrack,
            Self::Drum => Key::MenuNewDrumTrack,
            Self::Singer => Key::MenuNewSingerTrack,
            Self::Audio => Key::MenuNewAudioTrack,
            Self::Bus => Key::MenuNewBusTrack,
        }
    }
}

pub(super) const NODE_WIDTH: f32 = 176.0;
/// The handle on a strip's top edge that a sidechain lands on.
pub(super) const KEY_HANDLE: &str = "key";
const COLUMN: f32 = 360.0;
const ROW: f32 = 280.0;
// Curve control points are separated enough to leave a label-height gap at their midpoints.
pub(super) const WIRE_LANE_SPACING: f32 = 48.0;
pub(super) const SIGNAL_FLOW_SPACING: f32 = 120.0;
pub(super) const SIGNAL_FLOW_LENGTH: f32 = 24.0;
const SIGNAL_FLOW_SPEED: f64 = 90.0;
pub(super) const MIN_ZOOM: f32 = 0.5;
pub(super) const MAX_ZOOM: f32 = 2.0;

/// The words on an output wire: what it is, its level once it is not unity, and its tap once it
/// is taken before the fader. A plain unity output says only that it is one.
pub(super) fn output_wire_label(output: &str, pre_mark: &str, gain_db: f32, tap: Tap) -> String {
    let mut label = output.to_string();
    if gain_db != 0.0 {
        label.push_str(&format!(" {gain_db:.1} dB"));
    }
    if tap == Tap::PreFader {
        label.push_str(&format!(" · {pre_mark}"));
    }
    label
}

pub(super) fn wire_activity(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    // A logarithmic scale makes quiet but audible routes visible without flashing on digital
    // noise. Directional highlights use the same measured strength as the stationary glow.
    ((20.0 * peak.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

pub(super) fn signal_flow_phase(elapsed: Duration) -> f32 {
    // Reduce in double precision before converting, so long-running sessions keep smooth motion.
    (elapsed.as_secs_f64() * SIGNAL_FLOW_SPEED / f64::from(SIGNAL_FLOW_SPACING)).rem_euclid(1.0)
        as f32
}

pub(super) fn wire_lanes(graph: &MixerGraph) -> HashMap<SharedString, f32> {
    let mut pairs: HashMap<_, Vec<_>> = HashMap::new();
    for edge in &graph.edges {
        pairs
            .entry((edge.source, edge.target))
            .or_default()
            .push(edge);
    }
    pairs
        .into_values()
        .flat_map(|mut edges| {
            edges.sort_by_key(|edge| match edge.kind {
                MixerEdgeKind::Output {
                    tap: Tap::PostFader,
                    ..
                } => (0, 0),
                MixerEdgeKind::Output {
                    tap: Tap::PreFader, ..
                } => (1, 0),
                MixerEdgeKind::Sidechain { slot } => (2, slot.0),
                MixerEdgeKind::Notes => (3, 0),
            });
            let center = (edges.len() - 1) as f32 / 2.0;
            edges.into_iter().enumerate().map(move |(index, edge)| {
                (edge_id(edge), (index as f32 - center) * WIRE_LANE_SPACING)
            })
        })
        .collect()
}

pub(super) fn node_id(node: MixerNode) -> SharedString {
    format!("mix-track-{}", node.0.map_or(0, |id| id.0)).into()
}

pub(super) fn edge_id(edge: &MixerEdge) -> SharedString {
    let source = edge.source.key();
    match edge.kind {
        MixerEdgeKind::Output { tap, .. } => format!(
            "mix-output-{source}-{}{}",
            edge.target.key(),
            if tap == Tap::PreFader { "-pre" } else { "" }
        ),
        MixerEdgeKind::Sidechain { slot } => {
            format!("mix-key-{source}-{}-{}", edge.target.key(), slot.0)
        }
        MixerEdgeKind::Notes => format!("mix-notes-{source}-{}", edge.target.key()),
    }
    .into()
}

/// What a finished drag asks for: a new output, or a key for one of the target's effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gesture {
    Output(TrackId, MixerNode),
    Key(TrackId, MixerNode),
}

pub(super) fn gesture(graph: &MixerGraph, connection: &Connection) -> Option<Gesture> {
    let source = graph.nodes.iter().find_map(|node| match node {
        MixerNode(Some(track)) if node_id(*node) == connection.source => Some(*track),
        _ => None,
    })?;
    let target = *graph
        .nodes
        .iter()
        .find(|node| node_id(**node) == connection.target)?;
    Some(
        if connection
            .target_handle
            .as_ref()
            .map(|handle| handle.as_ref())
            == Some(KEY_HANDLE)
        {
            Gesture::Key(source, target)
        } else {
            Gesture::Output(source, target)
        },
    )
}

/// A strip of the project: a track's or bus's, or the master's for `None`.
pub(super) fn strip_of(project: &Project, owner: Option<TrackId>) -> Option<&MixerStrip> {
    match owner {
        Some(id) => project.track(id).map(|track| &track.mixer),
        None => Some(&project.master),
    }
}

/// Longest-path columns make every dependency point forward, including sidechains. Rows leave
/// room for the inserts, output controls and comments within each card.
pub(super) fn positions(graph: &MixerGraph, project: &Project) -> HashMap<MixerNode, FlowPoint> {
    let indices: HashMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, i))
        .collect();
    let mut incoming = vec![0; graph.nodes.len()];
    let mut outgoing = vec![Vec::new(); graph.nodes.len()];
    for edge in &graph.edges {
        if let (Some(&from), Some(&to)) = (indices.get(&edge.source), indices.get(&edge.target)) {
            outgoing[from].push(to);
            incoming[to] += 1;
        }
    }
    let mut columns = vec![0; graph.nodes.len()];
    let mut ready: VecDeque<_> = incoming
        .iter()
        .enumerate()
        .filter_map(|(i, &n)| (n == 0).then_some(i))
        .collect();
    while let Some(from) = ready.pop_front() {
        for &to in &outgoing[from] {
            columns[to] = columns[to].max(columns[from] + 1);
            incoming[to] -= 1;
            if incoming[to] == 0 {
                ready.push_back(to);
            }
        }
    }
    let mut rows = HashMap::new();
    let mut y = 24.0;
    for node in &graph.nodes {
        {
            let owner = &node.0;
            rows.insert(*owner, y);
            let outputs: Vec<Output> = graph
                .edges
                .iter()
                .filter_map(|edge| match (edge.kind, edge.target) {
                    (
                        MixerEdgeKind::Output {
                            track,
                            gain_db,
                            tap,
                        },
                        MixerNode(target),
                    ) if Some(track) == *owner => Some(Output {
                        to: auris_session::mixer_graph::destination(target),
                        gain_db,
                        tap,
                    }),
                    _ => None,
                })
                .collect();
            let rows = if output_levels_shown(&outputs) {
                outputs.len()
            } else {
                0
            };
            let strip_rows = strip_of(project, *owner).map_or(0.0, |strip| {
                strip.effects.len() as f32 * 40.0 + strip.comments.len() as f32 * 88.0
            });
            y += ROW + rows as f32 * 64.0 + strip_rows;
        }
    }
    graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            (
                *node,
                FlowPoint::new(24.0 + columns[i] as f32 * COLUMN, rows[&node.0]),
            )
        })
        .collect()
}

/// The port a drag lands on. A key goes to the first effect on the strip that will take it
/// from this source; the effect's own menu chooses another.
pub(super) fn gesture_port(
    session: &mut Session,
    gesture: Gesture,
) -> Option<(TrackId, MixerPort)> {
    match gesture {
        Gesture::Output(from, to) => Some((from, MixerPort::Input(to))),
        Gesture::Key(from, to) => {
            let slots: Vec<_> = strip_of(session.project(), to.0)?
                .effects
                .iter()
                .map(|effect| effect.id)
                .collect();
            slots
                .into_iter()
                .map(|slot| MixerPort::Key(to, slot))
                .find(|port| session.can_connect_mixer(from, *port))
                .map(|port| (from, port))
        }
    }
}

/// Whether a strip shows a level row for each of its outputs.
///
/// Every track has at least one output, and nearly every track has exactly one: to the master or
/// a bus, at unity after the fader. A level row for that one would repeat the fader beside it on
/// every strip, so it is drawn only once there is something it could say — a second output, a
/// level that is not unity, or a copy taken before the fader.
pub(crate) fn output_levels_shown(outputs: &[Output]) -> bool {
    match outputs {
        [] => false,
        [only] => only.gain_db != 0.0 || only.tap == Tap::PreFader,
        _ => true,
    }
}

/// Project one document connection onto the shared graph renderer.
pub(super) fn flow_edge(edge: &MixerEdge, color: u32, lane: f32, language: Language) -> FlowEdge {
    let mut flow =
        FlowEdge::new(edge_id(edge), node_id(edge.source), node_id(edge.target)).color(color);
    flow.lane_offset = lane;
    let flow = flow.label(wire_kind_label(edge.kind, language));
    match edge.kind {
        MixerEdgeKind::Output {
            tap: Tap::PostFader,
            ..
        } => flow,
        MixerEdgeKind::Output {
            tap: Tap::PreFader, ..
        }
        | MixerEdgeKind::Notes => FlowEdge {
            stroke: EdgeStroke::Dashed,
            ..flow
        },
        MixerEdgeKind::Sidechain { .. } => FlowEdge {
            stroke: EdgeStroke::Dotted,
            ..flow
        }
        .target_handle(KEY_HANDLE),
    }
}

fn wire_kind_label(kind: MixerEdgeKind, language: Language) -> String {
    match kind {
        MixerEdgeKind::Output { gain_db, tap, .. } => output_wire_label(
            Key::OutputShort.get(language),
            Key::OutputPreFaderMark.get(language),
            gain_db,
            tap,
        ),
        MixerEdgeKind::Sidechain { .. } => Key::MenuSidechain.get(language).to_owned(),
        MixerEdgeKind::Notes => Key::MixerNotesWire.get(language).to_owned(),
    }
}

/// The source, sum input and key ports actually offered by a strip.
pub(super) fn node_handles(session: &mut Session, node: MixerNode) -> Vec<HandleDef> {
    let owner = node.0;
    let mut handles = Vec::new();
    if owner.is_some() {
        handles.push(HandleDef::source(HandlePosition::Right));
    }
    if owner.is_none_or(|id| {
        session
            .project()
            .track(id)
            .is_some_and(|track| track.kind.is_bus())
    }) {
        handles.push(HandleDef::target(HandlePosition::Left));
    }
    let slots: Vec<_> = strip_of(session.project(), owner)
        .into_iter()
        .flat_map(|strip| strip.effects.iter().map(|effect| effect.id))
        .collect();
    if slots
        .into_iter()
        .any(|slot| session.effect_wants_sidechain(owner, slot))
    {
        handles.push(HandleDef::target(HandlePosition::Top).id(KEY_HANDLE));
    }
    handles
}

/// The two stock faders on every strip, with their role labels.
pub(super) fn strip_targets(node: MixerNode) -> [(ParamTarget, Key); 2] {
    [
        (
            node.0
                .map_or(ParamTarget::MasterGain, ParamTarget::TrackGain),
            Key::Volume,
        ),
        (
            node.0.map_or(ParamTarget::MasterPan, ParamTarget::TrackPan),
            Key::Pan,
        ),
    ]
}

pub(super) fn dbfs(peak: f32) -> String {
    if !peak.is_finite() || peak <= 0.0 {
        return "−∞ dBFS".to_owned();
    }
    let db = 20.0 * peak.log10();
    if db.abs() < 0.05 {
        "0.0 dBFS".to_owned()
    } else {
        format!("{db:+.1} dBFS")
    }
}

/// The fields presented on a selected or hovered connection.
pub(super) struct WireDetails {
    pub(super) kind: String,
    pub(super) source: String,
    pub(super) target: String,
    pub(super) level: String,
}

pub(super) fn wire_details(
    project: &Project,
    edge: &MixerEdge,
    peak: f32,
    language: Language,
    effect_label: impl FnOnce(&EffectSlot) -> String,
) -> Option<WireDetails> {
    let node_name = |node: MixerNode| {
        if let Some(id) = node.0 {
            let track = project.track(id)?;
            Some(format!("{} #{}", track.name, track.id.0))
        } else {
            Some(Key::Master.get(language).to_owned())
        }
    };
    let mut target = node_name(edge.target)?;
    if let MixerEdgeKind::Sidechain { slot } = edge.kind {
        let effect = strip_of(project, edge.target.0)?
            .effects
            .iter()
            .find(|effect| effect.id == slot)?;
        target.push_str(&format!(" / {} #{}", effect_label(effect), slot.0));
    }
    Some(WireDetails {
        kind: wire_kind_label(edge.kind, language),
        source: node_name(edge.source)?,
        target,
        level: dbfs(peak),
    })
}
