//! Model-facing graph operations shared by saved-file and live-document transports.

use serde_json::{Value, json};

use super::{MixerEdgeKind, MixerGraph, MixerNode, MixerPort, destination};
use crate::{Edit, ParamTarget, Session, prelude::*};

#[cfg(test)]
mod tests;

/// One graph operation, using stable node IDs returned by mixer_graph read.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphAction {
    /// Replace all outputs atomically with unity post-fader outputs to these targets. Empty targets explicitly disconnects the source; levels and pre-fader outputs are not kept.
    SetOutputs {
        /// Stable source track node.
        source: String,
        /// Stable bus track nodes or track:master, at most 64.
        #[schemars(length(max = 64))]
        targets: Vec<String>,
    },
    /// Add one output with its level and tap in one Undo step, keeping every existing output. A track holds at most one output per target and tap; refused if this one exists (use set_output).
    AddOutput {
        /// Stable source track node.
        source: String,
        /// Stable destination bus node or track:master.
        target: String,
        /// Initial level, -60..0 dB.
        #[schemars(range(min = -60, max = 0))]
        gain_db: f32,
        /// True taps after inserts before the fader; false (the usual) after the fader.
        pre_fader: bool,
    },
    /// Replace or clear an effect's sidechain atomically. The key arrives from another track's strip; cycles are refused.
    SetSidechain {
        /// Effect ID (effect:N) from a track node's effects.
        effect: String,
        /// Stable source track node; omit it to clear the sidechain.
        source: Option<String>,
    },
    /// Set fader/pan/mute/solo on a stable track node. Supply at least one control; omitted controls stay unchanged. track:master accepts gain_db and pan. Static values may be overridden by automation. The edit is one undo step.
    SetStrip {
        /// Exact track node ID, including track:master.
        node: String,
        /// Static fader value, -60..12 decibels.
        #[schemars(range(min = -60, max = 12))]
        gain_db: Option<f32>,
        /// Stereo pan, -1..1.
        #[schemars(range(min = -1, max = 1))]
        pan: Option<f32>,
        /// Mute this track; omitted preserves it. Not available on master.
        mute: Option<bool>,
        /// Solo this track additively; omitted preserves it. Not available on master.
        solo: Option<bool>,
    },
    /// Read the mixer DAG: one node per track, bus and master, each with its controls and its insert effects in processing order (effect:N IDs), plus outgoing edges and available effects. Nodes are paged in processing order; follow next_offset. Effects are not nodes; parallel processing branches through buses.
    Read {
        /// Zero-based first node, default 0.
        #[serde(default)]
        offset: usize,
        /// Node page size, default 32, clamped to 1..64.
        limit: Option<usize>,
    },
    /// Add a unity post-fader output from a track node to a bus node or track:master. All cycles are refused, including mixed output/sidechain paths. An existing connection is unchanged. Undoable. Sidechains use set_sidechain.
    Connect {
        /// Exact source track node ID; never an effect, never the master.
        source: String,
        /// Exact bus node ID or track:master.
        target: String,
    },
    /// Remove one output. An empty output list remains disconnected. Supply pre_fader when a pre- and a post-fader output share the same source/target. A stale edge is refused. Sidechains are cleared with set_sidechain.
    Disconnect {
        /// Exact source track node ID, including for a pre-fader output.
        source: String,
        /// Exact destination bus node ID or track:master.
        target: String,
        /// Which output to remove by its tap.
        pre_fader: Option<bool>,
    },
    /// Append an effect to a strip's inserts, before its fader. input is the strip's track node ID; effect is an exact available_effects ID. Optional params sets initial native parameter values atomically on insert. Returns the new effect ID and its parameter keys, ranges, choices and descriptions. Use a bus for parallel effects.
    AddEffect {
        /// Input node ID, including track:master for the master strip.
        input: String,
        /// Exact available_effects ID returned by mixer_graph read.
        effect: String,
        /// Optional map of parameter key to native value applied immediately on insert.
        #[serde(default)]
        params: Option<std::collections::BTreeMap<String, f32>>,
    },
    /// Remove an effect and its automation. Other effect IDs stay valid.
    RemoveEffect {
        /// Exact effect ID (effect:N).
        node: String,
    },
    /// Move an effect within its strip's serial chain. Effect IDs remain stable after ordering changes.
    MoveEffect {
        /// Exact effect ID (effect:N).
        node: String,
        /// New 1-based chain position.
        #[schemars(range(min = 1))]
        position: usize,
    },
    /// Enable or bypass an effect without removing its sidechain or state.
    EnableEffect {
        /// Exact effect ID (effect:N).
        node: String,
        /// Whether the effect processes audio.
        enabled: bool,
    },
    /// Set an existing output's static level and/or move its tap. The output is named by source, target and pre_fader. At least one of gain_db and move_pre_fader is required. Automation can override the static level; inspect the returned state.
    SetOutput {
        /// Stable source track node.
        source: String,
        /// Stable destination bus node or track:master.
        target: String,
        /// Which output: true for the one taken before the fader. Default false.
        #[serde(default)]
        pre_fader: bool,
        /// Static level in decibels, -60..0.
        #[schemars(range(min = -60, max = 0))]
        gain_db: Option<f32>,
        /// Move the output: true takes it after inserts but before the fader, false after it.
        move_pre_fader: Option<bool>,
    },
    /// Read an effect's parameter keys, value_domain, units, ranges, steps, read_only flags, static values and automation flags. VST3 values are normalized 0..1, not display units such as Hz/dB. Follow next_offset for more parameters. Choice labels are previews of at most 16.
    Parameters {
        /// Exact effect ID (effect:N).
        node: String,
        /// Zero-based first parameter, default 0.
        #[serde(default)]
        offset: usize,
        /// Page size, default 32, clamped to 1..64.
        limit: Option<usize>,
    },
    /// Set one static parameter on an effect using a key and value_domain from mixer_graph parameters (VST3: normalized 0..1). Refuses read_only controls, non-finite or out-of-range values and invalid steps. Automation, if present, still overrides the static value.
    SetParameter {
        /// Exact effect ID (effect:N).
        node: String,
        /// Exact parameter key from mixer_graph parameters.
        param: String,
        /// Value in the parameter's native units.
        value: f32,
    },
    /// Set 1..32 static parameters on one effect atomically in a single Undo step. Validates every key, range and step before mutating.
    SetParameters {
        /// Exact effect ID (effect:N).
        node: String,
        /// Map of exact parameter key to value in native units.
        params: std::collections::BTreeMap<String, f32>,
    },
    /// Apply 1..64 mixer write operations (such as multiple set_strip, add_output, add_effect or set_parameters edits) atomically in one call and one Undo step. Each item uses the same action object shape as a top-level mixer_graph operation; nested batch and read-only operations are refused.
    Batch {
        /// Ordered mixer write operation objects to execute together (each tagged by action).
        #[schemars(length(min = 1, max = 64))]
        operations: Vec<Value>,
    },
}

impl GraphAction {
    /// Operation name within the single mixer_graph tool.
    pub fn operation_name(&self) -> &'static str {
        match self {
            Self::SetOutputs { .. } => "set_outputs",
            Self::AddOutput { .. } => "add_output",
            Self::SetSidechain { .. } => "set_sidechain",
            Self::Read { .. } => "read",
            Self::Connect { .. } => "connect",
            Self::Disconnect { .. } => "disconnect",
            Self::AddEffect { .. } => "add_effect",
            Self::RemoveEffect { .. } => "remove_effect",
            Self::MoveEffect { .. } => "move_effect",
            Self::EnableEffect { .. } => "enable_effect",
            Self::SetOutput { .. } => "set_output",
            Self::Parameters { .. } => "parameters",
            Self::SetParameter { .. } => "set_parameter",
            Self::SetParameters { .. } => "set_parameters",
            Self::SetStrip { .. } => "set_strip",
            Self::Batch { .. } => "batch",
        }
    }

    /// Whether the operation preserves the document.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read { .. } | Self::Parameters { .. })
    }

    /// Whether the ordinary live-agent policy asks before removing content or connections.
    pub fn requires_confirmation(&self) -> bool {
        match self {
            Self::Disconnect { .. }
            | Self::RemoveEffect { .. }
            | Self::SetOutputs { .. }
            | Self::SetSidechain { .. } => true,
            Self::Batch { operations } => operations.iter().any(|raw| {
                serde_json::from_value::<Self>(raw.clone())
                    .is_ok_and(|op| op.requires_confirmation())
            }),
            _ => false,
        }
    }
}

impl MixerNode {
    /// Stable model-facing identity, independent of names and effect positions.
    pub fn key(self) -> String {
        format!(
            "track:{}",
            self.0
                .map_or_else(|| "master".into(), |id| id.0.to_string())
        )
    }
}

/// Stable model-facing identity of an effect, independent of its position in the chain.
pub fn effect_key(slot: EffectSlotId) -> String {
    format!("effect:{}", slot.0)
}

impl Session {
    pub(crate) fn graph_node(&self, key: &str) -> Result<MixerNode, String> {
        if key.starts_with("effect:") {
            return Err(format!(
                "'{key}' is an effect inside a track, not a graph node; use its track's node ID"
            ));
        }
        self.mixer_graph()
            .nodes
            .into_iter()
            .find(|node| node.key() == key)
            .ok_or_else(|| format!("Unknown mixer node '{key}'; mixer_graph read again"))
    }

    pub(crate) fn graph_effect(
        &self,
        key: &str,
    ) -> Result<(Option<TrackId>, EffectSlotId), String> {
        let slot = key
            .strip_prefix("effect:")
            .and_then(|id| id.parse().ok())
            .map(EffectSlotId)
            .ok_or_else(|| format!("Expected an effect ID (effect:N), not '{key}'"))?;
        let owner = self
            .effect_owner(slot)
            .ok_or_else(|| format!("Unknown effect '{key}'; mixer_graph read again"))?;
        Ok((owner.0, slot))
    }

    fn graph_chain(&self, owner: Option<TrackId>) -> &[EffectSlot] {
        owner
            .and_then(|id| self.project().track(id))
            .map_or(&self.project().master, |track| &track.mixer)
            .effects
            .as_slice()
    }

    fn graph_parameter_targets(
        &mut self,
        node: &str,
    ) -> Result<Vec<(ParamTarget, ParamDescriptor)>, String> {
        let (owner, slot) = self.graph_effect(node)?;
        Ok(self
            .effect_descriptors(slot)
            .iter()
            .map(|descriptor| {
                (
                    ParamTarget::Effect {
                        track: owner,
                        slot,
                        param: descriptor.id,
                    },
                    descriptor.clone(),
                )
            })
            .collect())
    }

    /// Read or edit the mixer through stable graph identities. Validates before recording history.
    /// The caller owns persistence; live edits remain unsaved and saved-file tools checkpoint once.
    pub fn apply_mixer_graph(&mut self, operation: &GraphAction) -> Result<Value, String> {
        self.apply_mixer_graph_inner(operation, false)
    }

    fn apply_mixer_graph_inner(
        &mut self,
        operation: &GraphAction,
        in_transaction: bool,
    ) -> Result<Value, String> {
        let error = |error: crate::SessionError| error.to_string();
        let mut changed = false;
        let mut result = Value::Null;
        // The node whose routing or effect chain the operation reshaped. Its row comes back
        // instead of the whole graph, which every write used to repeat: kilobytes per call,
        // fifteen hundred calls in the workshop logs. A control change (set_strip,
        // set_parameter) answers in `result` alone.
        let mut reshaped: Option<MixerNode> = None;
        match operation {
            GraphAction::SetOutputs { source, targets } => {
                if targets.len() > 64 {
                    return Err("At most 64 output destinations".into());
                }
                let track = self.graph_source(source)?;
                let outputs = targets
                    .iter()
                    .map(|target| {
                        self.graph_output_target(source, target)
                            .map(|(_, to)| Output::new(to))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let revision = self.revision();
                self.set_track_outputs(track, &outputs).map_err(error)?;
                changed = self.revision() != revision;
                reshaped = Some(MixerNode(Some(track)));
            }
            GraphAction::AddOutput {
                source,
                target,
                gain_db,
                pre_fader,
            } => {
                if !(-60.0..=0.0).contains(gain_db) {
                    return Err("gain_db must be finite and within -60..0".into());
                }
                let (track, to) = self.graph_output_target(source, target)?;
                let tap = tap_of(*pre_fader);
                let mut outputs = self
                    .project()
                    .track(track)
                    .ok_or("Unknown source track")?
                    .outputs
                    .clone();
                if outputs.iter().any(|output| output.key() == (to, tap)) {
                    return Err(
                        "This output already exists; use set_output to change its level".into(),
                    );
                }
                outputs.push(Output {
                    to,
                    gain_db: *gain_db,
                    tap,
                });
                self.set_track_outputs(track, &outputs).map_err(error)?;
                changed = true;
                reshaped = Some(MixerNode(Some(track)));
                result = json!({"source":source,"target":target,"gain_db":gain_db,"pre_fader":pre_fader});
            }
            GraphAction::SetSidechain { effect, source } => {
                let (owner, slot) = self.graph_effect(effect)?;
                let source = source
                    .as_ref()
                    .map(|source| self.graph_source(source))
                    .transpose()?;
                changed = self.effect_sidechain(owner, slot) != source;
                if changed {
                    if let Some(from) = source
                        && !self.can_connect_mixer(from, MixerPort::Key(MixerNode(owner), slot))
                    {
                        return Err("Sidechain refused: the effect has no key input, or it would close a cycle".into());
                    }
                    self.set_effect_sidechain(owner, slot, source)
                        .map_err(error)?;
                }
                reshaped = Some(MixerNode(owner));
                result =
                    json!({"effect":effect,"source":source.map(|id| MixerNode(Some(id)).key())});
            }
            GraphAction::SetStrip {
                node,
                gain_db,
                pan,
                mute,
                solo,
            } => {
                let MixerNode(owner) = self.graph_node(node)?;
                if gain_db.is_none() && pan.is_none() && mute.is_none() && solo.is_none() {
                    return Err("Supply at least one track control".into());
                }
                if gain_db.is_some_and(|gain| !(-60.0..=12.0).contains(&gain))
                    || pan.is_some_and(|pan| !(-1.0..=1.0).contains(&pan))
                {
                    return Err(
                        "gain_db must be finite and within -60..12; pan within -1..1".into(),
                    );
                }
                if owner.is_none() && (mute.is_some() || solo.is_some()) {
                    return Err("Master accepts gain_db and pan; mute/solo require a track".into());
                }
                let strip = owner
                    .and_then(|id| self.project().track(id))
                    .map_or(&self.project().master, |track| &track.mixer);
                changed = gain_db.is_some_and(|value| value != strip.gain_db)
                    || pan.is_some_and(|value| value != strip.pan)
                    || mute.is_some_and(|value| value != strip.mute)
                    || solo.is_some_and(|value| value != strip.solo);
                if changed {
                    if !in_transaction {
                        self.begin_transaction(Edit::ExternalChanges);
                    }
                    if let Some(gain) = gain_db {
                        self.set_param(
                            owner.map_or(ParamTarget::MasterGain, ParamTarget::TrackGain),
                            *gain,
                        );
                    }
                    if let Some(pan) = pan {
                        self.set_param(
                            owner.map_or(ParamTarget::MasterPan, ParamTarget::TrackPan),
                            *pan,
                        );
                    }
                    let update = if let Some(track) = owner {
                        mute.map_or(Ok(()), |value| self.set_track_mute(track, value))
                            .and_then(|()| {
                                solo.map_or(Ok(()), |value| self.set_track_solo(track, value))
                            })
                    } else {
                        Ok(())
                    };
                    if !in_transaction {
                        self.end_transaction();
                    }
                    update.map_err(error)?;
                }
                let strip = owner
                    .and_then(|id| self.project().track(id))
                    .map_or(&self.project().master, |track| &track.mixer);
                result = json!({"node":node,"gain_db":strip.gain_db,"pan":strip.pan,"mute":strip.mute,"solo":strip.solo});
            }
            GraphAction::Read { offset, limit } => return self.mixer_graph_report(*offset, *limit),
            GraphAction::Parameters {
                node,
                offset,
                limit,
            } => {
                let parameters = self.graph_parameter_targets(node)?;
                if *offset > parameters.len() {
                    return Err("offset exceeds parameter count".into());
                }
                let page: Vec<_> = parameters
                    .iter()
                    .skip(*offset)
                    .take(limit.unwrap_or(32).clamp(1, 64))
                    .map(|(target, descriptor)| self.agent_parameter_report(*target, descriptor))
                    .collect();
                let next = offset + page.len();
                return Ok(
                    json!({"node":node,"parameters":page,"total":parameters.len(),"next_offset":(next < parameters.len()).then_some(next)}),
                );
            }
            GraphAction::Connect { source, target } => {
                let (from, to) = self.graph_output_target(source, target)?;
                let exists = self.project().track(from).is_some_and(|track| {
                    track
                        .outputs
                        .iter()
                        .any(|output| output.key() == (to, Tap::PostFader))
                });
                if !exists {
                    let port = MixerPort::Input(MixerNode(to.bus()));
                    if !self.can_connect_mixer(from, port) {
                        return Err(
                            "Connection refused: it would close a cycle through outputs or sidechains"
                                .into(),
                        );
                    }
                    changed = self.connect_mixer(from, port).map_err(error)?;
                }
                reshaped = Some(MixerNode(Some(from)));
            }
            GraphAction::Disconnect {
                source,
                target,
                pre_fader,
            } => {
                let (from, to) = self.graph_output_target(source, target)?;
                let matching: Vec<Tap> = self
                    .project()
                    .track(from)
                    .into_iter()
                    .flat_map(|track| &track.outputs)
                    .filter(|output| {
                        output.to == to && pre_fader.is_none_or(|pre| output.tap == tap_of(pre))
                    })
                    .map(|output| output.tap)
                    .collect();
                match matching.as_slice() {
                    [] => {
                        return Err(
                            "This output edge no longer exists; mixer_graph read again".into()
                        );
                    }
                    [tap] => {
                        self.remove_track_output(from, to, *tap).map_err(error)?;
                        changed = true;
                        reshaped = Some(MixerNode(Some(from)));
                    }
                    _ => {
                        return Err("A pre- and a post-fader output share this source and target; supply pre_fader".into());
                    }
                }
            }
            GraphAction::AddEffect {
                input,
                effect,
                params,
            } => {
                let MixerNode(owner) = self.graph_node(input)?;
                let own_tx = !in_transaction && params.as_ref().is_some_and(|p| !p.is_empty());
                if own_tx {
                    self.begin_transaction(Edit::ExternalChanges);
                }
                let slot = match self.add_effect(owner, effect) {
                    Ok(slot) => slot,
                    Err(err) => {
                        if own_tx {
                            self.revert_transaction();
                        }
                        return Err(error(err));
                    }
                };
                let key = effect_key(slot);
                if let Some(params) = params
                    && !params.is_empty()
                    && let Err(err) = self.apply_effect_parameters(&key, params)
                {
                    if own_tx {
                        self.revert_transaction();
                    }
                    return Err(err);
                }
                if own_tx {
                    self.end_transaction();
                }
                let param_summary = self.compact_effect_parameters(&key)?;
                result = json!({"effect":key,"node":input,"parameters":param_summary});
                changed = true;
                reshaped = Some(MixerNode(owner));
            }
            GraphAction::RemoveEffect { node } => {
                let (owner, slot) = self.graph_effect(node)?;
                self.remove_effect(slot);
                changed = true;
                reshaped = Some(MixerNode(owner));
                result = json!({"removed_node":node});
            }
            GraphAction::MoveEffect { node, position } => {
                let (owner, slot) = self.graph_effect(node)?;
                let chain = self.graph_chain(owner);
                if !(1..=chain.len()).contains(position) {
                    return Err("position must be inside the effect chain (1-based)".into());
                }
                let index = chain
                    .iter()
                    .position(|effect| effect.id == slot)
                    .ok_or("Unknown effect")?;
                let delta = *position as isize - 1 - index as isize;
                changed = delta != 0;
                if changed {
                    self.move_effect(owner, slot, delta);
                }
                reshaped = Some(MixerNode(owner));
                result = json!({"node":node,"position":position});
            }
            GraphAction::EnableEffect { node, enabled } => {
                let (owner, slot) = self.graph_effect(node)?;
                changed = self.effect_enabled(owner, slot) != Some(*enabled);
                if changed {
                    self.set_effect_enabled(owner, slot, *enabled);
                }
                result = json!({"node":node,"enabled":enabled});
            }
            GraphAction::SetOutput {
                source,
                target,
                pre_fader,
                gain_db,
                move_pre_fader,
            } => {
                if gain_db.is_none() && move_pre_fader.is_none() {
                    return Err("Supply gain_db and/or move_pre_fader".into());
                }
                if gain_db.is_some_and(|gain| !(-60.0..=0.0).contains(&gain)) {
                    return Err("gain_db must be finite and within -60..0".into());
                }
                let (track, to) = self.graph_output_target(source, target)?;
                let tap = tap_of(*pre_fader);
                let output = self
                    .project()
                    .track(track)
                    .and_then(|entry| {
                        entry
                            .outputs
                            .iter()
                            .find(|output| output.key() == (to, tap))
                    })
                    .copied()
                    .ok_or("This output does not exist; mixer_graph read again")?;
                let moved = move_pre_fader.map_or(tap, tap_of);
                changed = gain_db.is_some_and(|value| value != output.gain_db) || moved != tap;
                if changed {
                    if !in_transaction {
                        self.begin_transaction(Edit::ExternalChanges);
                    }
                    let applied = gain_db
                        .map_or(Ok(()), |gain| self.set_output_gain(track, to, tap, gain))
                        .and_then(|()| self.set_output_tap(track, to, tap, moved));
                    // Closed either way: an open transaction disables Undo and autosave.
                    match applied {
                        Ok(()) => {
                            if !in_transaction {
                                self.end_transaction();
                            }
                        }
                        Err(failure) => {
                            if !in_transaction {
                                self.revert_transaction();
                            }
                            return Err(error(failure));
                        }
                    }
                }
                reshaped = Some(MixerNode(Some(track)));
                result = json!({"source":source,"target":target,"gain_db":gain_db.unwrap_or(output.gain_db),"pre_fader":moved == Tap::PreFader,"automated":self.is_automated(ParamTarget::Output {track, to, tap: moved})});
            }
            GraphAction::SetParameter { node, param, value } => {
                let mut one = std::collections::BTreeMap::new();
                one.insert(param.clone(), *value);
                let (did_change, applied) = self.apply_effect_parameters(node, &one)?;
                changed = did_change;
                result = applied.into_iter().next().unwrap_or(Value::Null);
            }
            GraphAction::SetParameters { node, params } => {
                if params.is_empty() || params.len() > 32 {
                    return Err("Supply 1..32 parameters".into());
                }
                if !in_transaction {
                    self.begin_transaction(Edit::ExternalChanges);
                }
                match self.apply_effect_parameters(node, params) {
                    Ok((did_change, applied)) => {
                        if !in_transaction {
                            self.end_transaction();
                        }
                        changed = did_change;
                        result = json!({"node":node,"updated":applied});
                    }
                    Err(err) => {
                        if !in_transaction {
                            self.revert_transaction();
                        }
                        return Err(err);
                    }
                }
            }
            GraphAction::Batch { operations } => {
                if operations.is_empty() || operations.len() > 64 {
                    return Err("Supply 1..64 operations in a batch".into());
                }
                let mut parsed = Vec::with_capacity(operations.len());
                for (index, raw) in operations.iter().enumerate() {
                    let op: GraphAction = serde_json::from_value(raw.clone())
                        .map_err(|err| format!("batch[{index}]: invalid operation: {err}"))?;
                    if op.is_read_only() || matches!(op, GraphAction::Batch { .. }) {
                        return Err(
                            "Batch accepts only non-nested write operations (no read, parameters or nested batch)".into(),
                        );
                    }
                    parsed.push(op);
                }
                self.begin_transaction(Edit::ExternalChanges);
                let mut results = Vec::with_capacity(parsed.len());
                for (index, op) in parsed.iter().enumerate() {
                    match self.apply_mixer_graph_inner(op, true) {
                        Ok(reply) => {
                            if reply["changed"] == true {
                                changed = true;
                            }
                            results.push(json!({"action":op.operation_name(),"changed":reply["changed"],"result":reply["result"]}));
                        }
                        Err(err) => {
                            self.revert_transaction();
                            return Err(format!("batch[{index}] ({}): {err}", op.operation_name()));
                        }
                    }
                }
                self.end_transaction();
                result = json!({"operations":results});
            }
        }
        let mut answer = json!({"changed":changed,"result":result});
        if let Some(node) = reshaped {
            answer["node"] = self.graph_node_report(node);
        }
        Ok(answer)
    }

    /// Validates and applies a map of effect parameters, returning whether any value changed and
    /// the resulting parameter readback entries.
    fn apply_effect_parameters(
        &mut self,
        node: &str,
        params: &std::collections::BTreeMap<String, f32>,
    ) -> Result<(bool, Vec<Value>), String> {
        let targets = self.graph_parameter_targets(node)?;
        let mut validated = Vec::with_capacity(params.len());
        for (param, value) in params {
            let (target, descriptor) = targets
                .iter()
                .find(|(_, descriptor)| descriptor.key.as_ref() == param)
                .ok_or_else(|| {
                    format!("Unknown parameter key '{param}'; use mixer_graph parameters")
                })?;
            if descriptor.read_only {
                return Err(format!("parameter '{param}' is read-only"));
            }
            if !value.is_finite() || !(descriptor.min..=descriptor.max).contains(value) {
                return Err(format!(
                    "parameter '{param}' value {value} must be finite and within {}..{}",
                    descriptor.min, descriptor.max
                ));
            }
            if (descriptor.clamp(*value) - *value).abs() > 1e-5 {
                return Err(format!(
                    "parameter '{param}' value {value} must match a native discrete choice or parameter step"
                ));
            }
            validated.push((*target, descriptor.clone(), param.clone(), *value));
        }
        let mut changed = false;
        let mut entries = Vec::with_capacity(validated.len());
        for (target, descriptor, param, value) in validated {
            if self.param_value(target, &descriptor) != value {
                self.set_param(target, value);
                changed = true;
            }
            entries.push(json!({
                "node": node,
                "param": param,
                "value": self.param_value(target, &descriptor),
                "automated": self.is_automated(target),
            }));
        }
        Ok((changed, entries))
    }

    /// Compact parameter summary (up to 24 writable controls) attached to `add_effect` so models
    /// can configure every built-in effect (including 6-band EQ) without an extra `parameters`
    /// round-trip.
    fn compact_effect_parameters(&mut self, node: &str) -> Result<Vec<Value>, String> {
        let targets = self.graph_parameter_targets(node)?;
        Ok(targets
            .into_iter()
            .filter(|(_, d)| !d.read_only)
            .take(24)
            .map(|(target, d)| {
                let value = self.param_value(target, &d);
                let mut entry = json!({"key":d.key,"min":d.min,"max":d.max,"value":value});
                if !d.choices.is_empty() {
                    entry["choices"] = json!(d.choices);
                }
                if !d.description.is_empty() {
                    entry["description"] = json!(d.description);
                }
                entry
            })
            .collect())
    }

    /// The track a model names as the source of a connection.
    fn graph_source(&self, source: &str) -> Result<TrackId, String> {
        match self.graph_node(source)? {
            MixerNode(Some(track)) => Ok(track),
            MixerNode(None) => Err("The master is a sink; it has no outputs".into()),
        }
    }

    /// The source track and destination of an output named by graph node IDs.
    fn graph_output_target(
        &self,
        source: &str,
        target: &str,
    ) -> Result<(TrackId, Destination), String> {
        let from = self.graph_source(source)?;
        let MixerNode(owner) = self.graph_node(target)?;
        if owner.is_some_and(|id| {
            self.project()
                .track(id)
                .is_none_or(|track| !track.kind.is_bus())
        }) {
            return Err("Only bus and master inputs accept routing connections".into());
        }
        Ok((from, destination(owner)))
    }

    /// A bounded JSON graph page, in processing order, with each page node's outgoing edges.
    pub fn mixer_graph_report(
        &mut self,
        offset: usize,
        limit: Option<usize>,
    ) -> Result<Value, String> {
        let graph = self.mixer_graph();
        let owners = self
            .project()
            .routing_order()
            .into_iter()
            .map(|index| Some(self.project().tracks[index].id))
            .chain(std::iter::once(None));
        let ordered: Vec<_> = owners
            .map(MixerNode)
            .filter(|node| graph.nodes.contains(node))
            .collect();
        if offset > ordered.len() {
            return Err("offset exceeds mixer node count".into());
        }
        let page: Vec<_> = ordered
            .iter()
            .copied()
            .skip(offset)
            .take(limit.unwrap_or(32).clamp(1, 64))
            .collect();
        let (nodes, edges) = self.graph_rows(&graph, &page);
        let effects: Vec<_> = self
            .registry()
            .effects()
            .map(|effect| json!({"id":effect.id,"name":effect.name,"description":effect.description}))
            .collect();
        let next = offset + page.len();
        Ok(
            json!({"acyclic":true,"order":"processing","nodes":nodes,"edges":edges,"total_nodes":ordered.len(),"next_offset":(next < ordered.len()).then_some(next),"available_effects":effects}),
        )
    }

    /// One node of the graph and its outgoing edges, as `read` lists them.
    fn graph_node_report(&mut self, node: MixerNode) -> Value {
        let graph = self.mixer_graph();
        let (mut nodes, edges) = self.graph_rows(&graph, &[node]);
        let mut row = nodes.pop().unwrap_or(Value::Null);
        if row.is_object() {
            row["edges"] = edges.into();
        }
        row
    }

    /// `read`'s rows for `page`: each node, then every edge leaving one of them.
    fn graph_rows(&mut self, graph: &MixerGraph, page: &[MixerNode]) -> (Vec<Value>, Vec<Value>) {
        let mut nodes = Vec::new();
        for node in page {
            let owner = node.0;
            // Asked first: whether an effect has a key input can mean building it.
            let keyed: Vec<bool> = self
                .graph_chain(owner)
                .iter()
                .map(|effect| effect.id)
                .collect::<Vec<_>>()
                .into_iter()
                .map(|slot| self.effect_wants_sidechain(owner, slot))
                .collect();
            let track = owner.and_then(|id| self.project().track(id));
            let strip = track.map_or(&self.project().master, |track| &track.mixer);
            let mut row = json!({"id":node.key(),"track_id":owner.map(|id| id.0),"name":track.map_or("master",|track| track.name.as_str())});
            row["accepts_routing"] =
                (owner.is_none() || track.is_some_and(|track| track.kind.is_bus())).into();
            row["controls"] = json!({"gain_db":strip.gain_db,"pan":strip.pan,"mute":strip.mute,"solo":strip.solo});
            row["gain_automated"] = self
                .is_automated(owner.map_or(ParamTarget::MasterGain, ParamTarget::TrackGain))
                .into();
            row["pan_automated"] = self
                .is_automated(owner.map_or(ParamTarget::MasterPan, ParamTarget::TrackPan))
                .into();
            row["effects"] = strip
                .effects
                .iter()
                .enumerate()
                .map(|(index, effect)| {
                    json!({
                        "id": effect_key(effect.id),
                        "effect_id": effect.effect_id,
                        "position": index + 1,
                        "enabled": effect.enabled,
                        "accepts_sidechain": keyed[index],
                        "sidechain": effect.sidechain.map(|source| MixerNode(Some(source)).key()),
                    })
                })
                .collect::<Vec<_>>()
                .into();
            // People's notes about this node; edit_comments with mixer_node changes them.
            let comments = self.comments(crate::session::CommentHost::Mixer(*node));
            if !comments.is_empty() {
                row["comments"] = comments
                    .iter()
                    .map(|comment| json!({"comment":comment.id.0,"text":comment.text}))
                    .collect::<Vec<_>>()
                    .into();
            }
            nodes.push(row);
        }
        let edges: Vec<_> = graph
            .edges
            .iter()
            .filter(|edge| page.contains(&edge.source))
            .map(|edge| {
                let mut row = json!({"source":edge.source.key(),"target":edge.target.key()});
                match edge.kind {
                    MixerEdgeKind::Sidechain { slot } => {
                        row["kind"] = "sidechain".into();
                        row["effect"] = effect_key(slot).into();
                    }
                    MixerEdgeKind::Notes => row["kind"] = "notes".into(),
                    MixerEdgeKind::Output {
                        track,
                        gain_db,
                        tap,
                    } => {
                        row["kind"] = "output".into();
                        row["gain_db"] = gain_db.into();
                        row["pre_fader"] = (tap == Tap::PreFader).into();
                        row["control_source"] = MixerNode(Some(track)).key().into();
                        let to = destination(edge.target.0);
                        row["automated"] = self
                            .is_automated(ParamTarget::Output { track, to, tap })
                            .into();
                    }
                }
                row
            })
            .collect();
        (nodes, edges)
    }
}

/// The tap a model-facing `pre_fader` flag names.
fn tap_of(pre_fader: bool) -> Tap {
    if pre_fader {
        Tap::PreFader
    } else {
        Tap::PostFader
    }
}
