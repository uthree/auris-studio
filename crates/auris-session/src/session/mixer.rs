//! The strip: its effect chain, its parameters, and the lanes that drive them.
//!
//! Three groups that are really one subject, because they all address the same thing through the
//! same name. A [`ParamTarget`] is a fader, a pan, a send level, an instrument parameter or an
//! effect parameter, and everything below resolves one: an effect command finds the chain it sits
//! in, [`Session::set_param`] finds the plugin that owns it, and an automation command finds the
//! descriptor that says what values it may take.
//!
//! Automation is a parameter's value over the timeline, beside the value it is set to. The two do
//! not compete: a target with no lane keeps its static value and only an existing lane takes over,
//! which is what lets a mix be automated one control at a time.
//!
//! Unlike the tempo and the meter, none of these snap. A tempo change is aimed at a place in
//! the song; an automation point is aimed at a moment in the sound, and a filter sweep that
//! could only begin on a sixteenth is a filter sweep with a stutter in it. The frontend is
//! where a grid is offered, through the modifier every other drag already answers to.

use std::{collections::BTreeMap, sync::Arc};

use auris_core::automation::{Automation, AutomationCurve, AutomationPoint};
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit};
use auris_core::plugin::PluginState;
use auris_core::project::{MixerGraphView, MixerNodePosition};
use auris_core::time::Ticks;
use auris_core::{EffectSlotId, TrackId};
use auris_engine::EngineCommand;

use crate::error::SessionError;
use crate::history::Edit;
use crate::param::ParamTarget;
use crate::session::PluginWindow;

use super::Session;

impl Session {
    /// Seeds automatically computed coordinates without marking the project as edited.
    /// Existing authored positions in any snapshot remain intact, including the redo branch.
    pub fn seed_mixer_node_positions(&mut self, nodes: &BTreeMap<String, MixerNodePosition>) {
        let seed = |project: &mut auris_core::Project| {
            seed_positions(&mut project.mixer_graph_view, nodes);
        };
        seed(&mut self.project);
        seed(&mut self.saved_project);
        seed(&mut self.saved_edit_project);
        self.history.for_each_project_mut(seed);
        if let Some(transaction) = &mut self.transaction {
            seed(&mut transaction.before);
        }
    }

    /// Moves the given existing mixer nodes as one undoable edit, or part of an open gesture.
    /// Invalid identities or coordinates reject the whole request. Audio is not rebuilt.
    pub fn move_mixer_nodes(&mut self, nodes: BTreeMap<String, MixerNodePosition>) -> bool {
        self.edit_mixer_layout(nodes, Edit::MoveMixerNodes)
    }

    /// Records an automatic arrangement as one undo step without changing audio or the camera.
    pub fn arrange_mixer_nodes(&mut self, nodes: BTreeMap<String, MixerNodePosition>) -> bool {
        self.edit_mixer_layout(nodes, Edit::ArrangeMixerNodes)
    }

    fn edit_mixer_layout(
        &mut self,
        nodes: BTreeMap<String, MixerNodePosition>,
        edit: Edit,
    ) -> bool {
        let identities: std::collections::HashSet<_> = self
            .mixer_graph()
            .nodes
            .into_iter()
            .map(|node| node.key())
            .collect();
        if nodes.iter().any(|(key, position)| {
            !position.x.is_finite() || !position.y.is_finite() || !identities.contains(key)
        }) || nodes
            .iter()
            .all(|(key, position)| self.project.mixer_graph_view.nodes.get(key) == Some(position))
        {
            return false;
        }
        self.record(edit);
        self.project.mixer_graph_view.nodes.extend(nodes);
        true
    }

    /// Stores camera changes and passive layout synchronization without recording an undo step.
    /// Camera changes follow undo/redo; historical authored node positions remain intact.
    pub fn set_mixer_graph_view(&mut self, view: MixerGraphView) {
        let view = view.sanitized();
        if self.project.mixer_graph_view == view {
            return;
        }
        let synchronize = |project: &mut auris_core::Project| {
            let stored = &mut project.mixer_graph_view;
            stored.zoom = view.zoom;
            stored.pan_x = view.pan_x;
            stored.pan_y = view.pan_y;
            seed_positions(stored, &view.nodes);
        };
        self.history.for_each_project_mut(synchronize);
        if let Some(transaction) = &mut self.transaction {
            synchronize(&mut transaction.before);
            transaction.dirty_before = true;
        }
        self.project.mixer_graph_view = view;
        self.dirty = true;
        // A staged save must not overwrite navigation that happened after it was captured.
        self.revision = self.revision.wrapping_add(1);
    }

    /// Measures individual mixer connections while a graph reader is visible.
    /// This is transient observation and never creates a document edit or an undo step.
    pub fn watch_mixer_signals(&mut self, watched: bool) {
        self.mixer_signals_watched = watched;
        self.signal_meters.watch(watched);
    }

    /// Held linear peak actually carried by this connection, including its output gain and delay.
    /// Keys read the enabled effect's key input; notes carry no audio and read silence.
    /// Missing connections and an unavailable audio device read silence.
    pub fn mixer_edge_peak(&self, edge: &crate::mixer_graph::MixerEdge) -> f32 {
        use crate::mixer_graph::MixerEdgeKind;
        use auris_engine::SignalRoute;

        if !self.engine.is_running() {
            return 0.0;
        }
        let route = match edge.kind {
            MixerEdgeKind::Output { track, tap, .. } => Some(SignalRoute::Output(
                track,
                crate::mixer_graph::destination(edge.target.0),
                tap,
            )),
            MixerEdgeKind::Sidechain { slot } => Some(SignalRoute::Sidechain(edge.target.0, slot)),
            MixerEdgeKind::Notes => None,
        };
        route.map_or(0.0, |route| self.signal_meters.peak(route))
    }

    /// Writes a validated automation batch in one undo step, optionally replacing its lane.
    ///
    /// Invalid targets, out-of-range values, negative ticks and duplicate positions leave the
    /// document untouched. Discrete parameters retain hold interpolation.
    pub fn write_automation_points(
        &mut self,
        target: ParamTarget,
        points: &[AutomationPoint],
        replace: bool,
        curve: Option<AutomationCurve>,
    ) -> Result<bool, SessionError> {
        let invalid = |message: &str| SessionError::InvalidAutomation(message.into());
        let descriptor = self
            .automatable(target)
            .ok_or_else(|| invalid("target cannot be automated"))?;
        if points.is_empty() {
            return Err(invalid("at least one point is required"));
        }
        let mut ticks = std::collections::BTreeSet::new();
        for point in points {
            if point.tick.raw() < 0
                || !point.value.is_finite()
                || !(descriptor.min..=descriptor.max).contains(&point.value)
            {
                return Err(invalid(
                    "points require nonnegative ticks and finite values within the parameter range",
                ));
            }
            if !ticks.insert(point.tick) {
                return Err(invalid("duplicate point position"));
            }
        }
        if curve == Some(AutomationCurve::Linear) && curve_for(&descriptor) == AutomationCurve::Hold
        {
            return Err(invalid("discrete parameters require hold interpolation"));
        }
        let curve = curve.or_else(|| self.automation().lane(target).map(|lane| lane.curve));
        self.begin_transaction(Edit::WriteAutomation(target));
        if replace {
            self.clear_automation(target);
        }
        for point in points {
            self.set_automation_point(target, point.tick, point.value);
        }
        if let Some(curve) = curve {
            self.set_automation_curve(target, curve);
        }
        Ok(self.end_transaction())
    }
    /// Adds an effect to a track's chain, or to the master bus when `track` is `None`.
    pub fn add_effect(
        &mut self,
        track: Option<TrackId>,
        effect_id: &str,
    ) -> Result<EffectSlotId, SessionError> {
        if !self.registry.has_effect(effect_id) {
            return Err(SessionError::UnknownPlugin(effect_id.to_string()));
        }
        if let Some(id) = track {
            self.require_track(id)?;
        }
        self.record(Edit::AddEffect);
        let slot = self
            .project
            .add_effect(track, effect_id)
            .ok_or_else(|| SessionError::UnknownTrack(track.map_or(0, |t| t.0)))?;
        self.invalidate_graph();
        Ok(slot)
    }

    /// Removes an effect from wherever it is.
    pub fn remove_effect(&mut self, slot: EffectSlotId) {
        // Look before recording: a slot that is already gone — a double-click, a stale menu —
        // must not cost a redo stack and a snapshot of nothing.
        let exists = std::iter::once(&self.project.master)
            .chain(self.project.tracks.iter().map(|track| &track.mixer))
            .any(|strip| strip.effects.iter().any(|s| s.id == slot));
        if !exists {
            return;
        }
        self.record(Edit::RemoveEffect);
        self.project.remove_effect(slot);
        self.invalidate_graph();
    }

    /// Whether an effect slot is enabled, or `None` when the slot does not exist.
    pub fn effect_enabled(&self, track: Option<TrackId>, slot: EffectSlotId) -> Option<bool> {
        self.strip(track)?
            .effects
            .iter()
            .find(|s| s.id == slot)
            .map(|s| s.enabled)
    }

    /// Bypasses or re-enables an effect.
    pub fn set_effect_enabled(
        &mut self,
        track: Option<TrackId>,
        slot: EffectSlotId,
        enabled: bool,
    ) {
        if self.effect_enabled(track, slot).is_none() {
            return;
        }
        self.record(Edit::BypassEffect);
        if let Some(strip) = self.strip_mut(track)
            && let Some(effect) = strip.effects.iter_mut().find(|s| s.id == slot)
        {
            effect.enabled = enabled;
        }
        self.invalidate_graph();
    }

    /// Moves an effect along its chain by `delta` positions.
    pub fn move_effect(&mut self, track: Option<TrackId>, slot: EffectSlotId, delta: isize) {
        let found = self
            .strip(track)
            .and_then(|strip| strip.effects.iter().position(|s| s.id == slot));
        let Some(index) = found else {
            return;
        };
        let len = self.strip(track).map_or(0, |strip| strip.effects.len());
        let target = (index as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        if target == index {
            return;
        }
        self.record(Edit::ReorderEffects);
        if let Some(strip) = self.strip_mut(track)
            && let Some(index) = strip.effects.iter().position(|s| s.id == slot)
        {
            let effect = strip.effects.remove(index);
            strip.effects.insert(target, effect);
        }
        self.invalidate_graph();
    }

    /// Which track keys an effect slot, or `None` when nothing does.
    pub fn effect_sidechain(&self, track: Option<TrackId>, slot: EffectSlotId) -> Option<TrackId> {
        self.strip(track)?
            .effects
            .iter()
            .find(|s| s.id == slot)?
            .sidechain
    }

    /// Points an effect slot at a track to key from, or clears it with `None`.
    ///
    /// Refused when the source is not a track, or when keying from it would leave a strip waiting
    /// for itself — checked before anything is recorded, for the reason
    /// [`Self::set_track_output`] gives.
    pub fn set_effect_sidechain(
        &mut self,
        track: Option<TrackId>,
        slot: EffectSlotId,
        source: Option<TrackId>,
    ) -> Result<(), SessionError> {
        if self.effect_enabled(track, slot).is_none() {
            return Ok(());
        }
        if let Some(source) = source {
            self.require_track(source)?;
            if self.project.sidechain_would_cycle(track, source) {
                return Err(SessionError::RoutingLoop {
                    from: source.0,
                    to: track.map_or(0, |id| id.0),
                });
            }
        }
        if self.effect_sidechain(track, slot) == source {
            return Ok(());
        }
        self.record(Edit::SetEffectSidechain);
        if let Some(strip) = self.strip_mut(track)
            && let Some(effect) = strip.effects.iter_mut().find(|s| s.id == slot)
        {
            effect.sidechain = source;
        }
        // A structural change, not a parameter: which track feeds which chain decides the order
        // the graph is rendered in and which taps it carries.
        self.invalidate_graph();
        Ok(())
    }

    /// Every track an effect on this strip could key from, in project order.
    ///
    /// What a frontend puts in front of somebody choosing one. A track that would close a loop is
    /// left out rather than offered and refused — the strip's own track among them, which is the
    /// one most likely to be tried.
    pub fn sidechain_sources(&self, track: Option<TrackId>) -> Vec<TrackId> {
        self.project
            .tracks
            .iter()
            .map(|entry| entry.id)
            .filter(|source| !self.project.sidechain_would_cycle(track, *source))
            .collect()
    }

    /// Whether the effect in a slot listens to a key, so a frontend knows to offer a source.
    ///
    /// The only way to find out is to ask an instance of the plugin, so a hosted slot is asked
    /// about by slot — its plugin is already built — and a built-in by id, once, because the
    /// answer cannot change and the question is asked on every frame that draws the chain.
    pub fn effect_wants_sidechain(&mut self, track: Option<TrackId>, slot: EffectSlotId) -> bool {
        if self.hosted.wants_sidechain(slot) || self.vst3.wants_sidechain(slot) {
            return true;
        }
        let Some(effect_id) = self
            .strip(track)
            .and_then(|strip| strip.effects.iter().find(|s| s.id == slot))
            .filter(|entry| !entry.is_hosted())
            .map(|entry| entry.effect_id.clone())
        else {
            return false;
        };
        if let Some(known) = self.keyed_cache.get(&effect_id) {
            return *known;
        }
        let wants = self
            .registry
            .create_effect(&effect_id)
            .is_ok_and(|effect| effect.wants_sidechain());
        self.keyed_cache.insert(effect_id, wants);
        wants
    }

    pub(super) fn strip_mut(
        &mut self,
        track: Option<TrackId>,
    ) -> Option<&mut auris_core::MixerStrip> {
        match track {
            Some(id) => self.project.track_mut(id).map(|t| &mut t.mixer),
            None => Some(&mut self.project.master),
        }
    }

    /// Parameter descriptors for a plugin, built once by instantiating it.
    pub fn param_descriptors(&mut self, plugin_id: &str) -> Arc<Vec<ParamDescriptor>> {
        if let Some(cached) = self.param_cache.get(plugin_id) {
            return Arc::clone(cached);
        }
        let descriptors = self
            .registry
            .create_instrument(plugin_id)
            .map(|plugin| plugin.parameters().to_vec())
            .or_else(|_| {
                self.registry
                    .create_effect(plugin_id)
                    .map(|plugin| plugin.parameters().to_vec())
            })
            .unwrap_or_default();
        let descriptors = Arc::new(descriptors);
        // A registry miss may be a hosted plugin that has not finished loading yet. Never make
        // that transient empty answer permanent; a later query can then see the live instance.
        if !descriptors.is_empty() {
            self.param_cache
                .insert(plugin_id.to_string(), Arc::clone(&descriptors));
        }
        descriptors
    }

    /// The descriptor describing a target, including the mixer's own controls.
    ///
    /// Gain and pan are not plugin parameters, but giving them descriptors lets a frontend
    /// render and edit them with exactly the same code as everything else.
    pub fn descriptor_for(&mut self, target: ParamTarget) -> Option<ParamDescriptor> {
        if let Some(builtin) = Self::mixer_descriptor(target) {
            return Some(builtin);
        }
        // A hosted plugin is not in the registry and never will be, so its parameters can only be
        // had from the instance itself — which is why they are looked up by *slot* rather than by
        // plugin id: two slots may hold the same plugin from two different files.
        if let ParamTarget::Effect { slot, param, .. } = target {
            let hosted = self.hosted_parameters(slot);
            if !hosted.is_empty() {
                return hosted.get(param.index()).cloned();
            }
        }
        if let ParamTarget::Instrument { track, param } = target {
            let hosted = self.hosted_instrument_parameters(track);
            if !hosted.is_empty() {
                return hosted.get(param.index()).cloned();
            }
        }
        let plugin_id = self.plugin_id_for(target)?;
        let id = match target {
            ParamTarget::Instrument { param, .. } | ParamTarget::Effect { param, .. } => param,
            _ => return None,
        };
        // Built-ins can omit controls while keeping stable IDs (e.g. drum key tracking).
        let descriptors = self.param_descriptors(&plugin_id);
        descriptors
            .get(id.index())
            .filter(|d| d.id == id)
            .or_else(|| descriptors.iter().find(|d| d.id == id))
            .cloned()
    }

    /// The synthesised descriptor for a mixer control, or `None` for a plugin parameter.
    ///
    /// Separate from [`Self::descriptor_for`] because these need no parameter cache, so a
    /// caller holding the session immutably — a render pass building a fader — can still get one.
    pub fn mixer_descriptor(target: ParamTarget) -> Option<ParamDescriptor> {
        match target {
            ParamTarget::TrackPan(_) | ParamTarget::MasterPan => Some(
                ParamDescriptor::new(0u32, "pan", "Pan", -1.0, 1.0, 0.0).with_unit(ParamUnit::Pan),
            ),
            ParamTarget::TrackGain(_) | ParamTarget::MasterGain => Some(ParamDescriptor::decibels(
                0u32, "gain", "Volume", -60.0, 12.0, 0.0,
            )),
            // An output has no headroom above unity: it is how much of a track goes somewhere,
            // and more of it than there is would be a gain stage wearing an output's name.
            ParamTarget::Output { .. } => Some(ParamDescriptor::decibels(
                0u32, "output", "Output", -60.0, 0.0, 0.0,
            )),
            _ => None,
        }
    }

    /// Current value of a parameter, falling back to its default.
    ///
    /// For a plugin the application built, the document is the whole story: nothing else can move
    /// a parameter. A hosted plugin is not like that — a preset loaded inside it, a knob turned in
    /// its own window, or its own MIDI mapping all move parameters the session never hears about.
    /// So the document is asked first and the plugin second, which is the same order
    /// `auris_session::session::hosted` restores state in and for the same reason: what the user
    /// automated must win over what the patch says, and what the patch says must beat a default
    /// nobody chose.
    ///
    /// The second half only answers for a plugin whose panel is being drawn; see
    /// [`Self::effect_descriptors`]. Everywhere else this reads exactly as it always did.
    pub fn param_value(&self, target: ParamTarget, descriptor: &ParamDescriptor) -> f32 {
        let from_state = |state: &PluginState, window: PluginWindow, param: ParamId| {
            state
                .params
                .get(descriptor.key.as_ref())
                .copied()
                .or_else(|| self.hosted.value(window, param))
                .or_else(|| match window {
                    PluginWindow::Effect(slot) => self.vst3.value_effect(slot, param),
                    PluginWindow::Instrument(track) => self.vst3.value_instrument(track, param),
                })
                .unwrap_or(descriptor.default)
        };
        match target {
            ParamTarget::TrackGain(id) => self.project.track(id).map_or(0.0, |t| t.mixer.gain_db),
            ParamTarget::TrackPan(id) => self.project.track(id).map_or(0.0, |t| t.mixer.pan),
            ParamTarget::MasterGain => self.project.master.gain_db,
            ParamTarget::MasterPan => self.project.master.pan,
            ParamTarget::Output { track, to, tap } => self
                .project
                .track(track)
                .and_then(|track| {
                    track
                        .outputs
                        .iter()
                        .find(|existing| existing.key() == (to, tap))
                })
                .map_or(descriptor.default, |output| output.gain_db),
            ParamTarget::Instrument { track, param } => self
                .project
                .track(track)
                .and_then(|t| t.kind.as_instrument())
                .map_or(descriptor.default, |inner| {
                    from_state(
                        &inner.instrument_state,
                        PluginWindow::Instrument(track),
                        param,
                    )
                }),
            ParamTarget::Effect { track, slot, param } => self
                .strip(track)
                .and_then(|strip| strip.effects.iter().find(|s| s.id == slot))
                .map_or(descriptor.default, |s| {
                    from_state(&s.state, PluginWindow::Effect(slot), param)
                }),
        }
    }

    /// Writes a parameter to the document and forwards it to the audio thread.
    ///
    /// Recorded like any other edit. Dragging a knob opens a transaction first, so a sweep is
    /// still one step; every other way of reaching a parameter — a menu choice, a toggle, the
    /// wheel — has no gesture around it and was going unrecorded, which made Undo take back the
    /// edit *before* the parameter change instead.
    pub fn set_param(&mut self, target: ParamTarget, value: f32) {
        // A value that is not a number is not stored: NaN slips every clamp downstream, and
        // `serde_json` writes a non-finite float as `null` — a saved project that can never be
        // opened again. The shipped frontends already sanitise their inputs; this layer is the
        // one that owns the promise, for whichever caller comes next.
        if !value.is_finite() {
            return;
        }
        // Each arm looks its target up before recording, so a stale id costs nothing — and the
        // record carries the target, because coalescing compares edits: two wheel notches on
        // *different* controls within the window must not fold into one step.
        match target {
            ParamTarget::TrackGain(id) => {
                let Ok(index) = self.require_track(id) else {
                    return;
                };
                self.record_repeating(Edit::AdjustParameter(target));
                self.project.tracks[index].mixer.gain_db = value;
                self.send(EngineCommand::SetTrackGain {
                    index,
                    gain_db: value,
                });
            }
            ParamTarget::TrackPan(id) => {
                let Ok(index) = self.require_track(id) else {
                    return;
                };
                self.record_repeating(Edit::AdjustParameter(target));
                self.project.tracks[index].mixer.pan = value;
                self.send(EngineCommand::SetTrackPan { index, pan: value });
            }
            ParamTarget::MasterGain => {
                self.record_repeating(Edit::AdjustParameter(target));
                self.project.master.gain_db = value;
                self.send(EngineCommand::SetMasterGain(value));
            }
            ParamTarget::MasterPan => {
                self.record_repeating(Edit::AdjustParameter(target));
                self.project.master.pan = value;
                self.send(EngineCommand::SetMasterPan(value));
            }
            // Through the typed command rather than repeating its body: an output that has gone
            // is an error there and a silent no-op here, and only one of the two knows how to
            // write the value.
            ParamTarget::Output { track, to, tap } => {
                let _ = self.set_output_gain(track, to, tap, value);
            }
            ParamTarget::Instrument { track, param } => {
                if self.needs_rebuild {
                    self.rebuild_graph();
                }
                let Ok(index) = self.require_track(track) else {
                    return;
                };
                let Some(key) = self.param_key(target) else {
                    return;
                };
                if self.project.tracks[index].kind.as_instrument().is_none() {
                    return;
                }
                self.record_repeating(Edit::AdjustParameter(target));
                if let Some(inner) = self.project.tracks[index].kind.as_instrument_mut() {
                    inner.instrument_state.params.insert(key, value);
                }
                if let Err(error) = self.vst3.set_instrument_param(track, param, value) {
                    log::warn!("could not update VST3 instrument parameter: {error}");
                }
                self.send(EngineCommand::SetInstrumentParam {
                    track: index,
                    param,
                    value,
                });
            }
            ParamTarget::Effect { track, slot, param } => {
                if self.needs_rebuild {
                    self.rebuild_graph();
                }
                let Some(key) = self.param_key(target) else {
                    return;
                };
                let track_index = match track {
                    Some(id) => match self.require_track(id) {
                        Ok(index) => Some(index),
                        Err(_) => return,
                    },
                    None => None,
                };
                let Some(slot_index) = self
                    .strip(track)
                    .and_then(|strip| strip.effects.iter().position(|s| s.id == slot))
                else {
                    return;
                };
                self.record_repeating(Edit::AdjustParameter(target));
                if let Some(strip) = self.strip_mut(track) {
                    strip.effects[slot_index].state.params.insert(key, value);
                }
                if let Err(error) = self.vst3.set_effect_param(slot, param, value) {
                    log::warn!("could not update VST3 effect parameter: {error}");
                }
                self.send(EngineCommand::SetEffectParam {
                    track: track_index,
                    slot: slot_index,
                    param,
                    value,
                });
            }
        }
    }

    /// Reads the structured extra state stored alongside a track instrument's parameters.
    pub fn instrument_extra(&self, track: TrackId) -> Option<&serde_json::Value> {
        self.project
            .track(track)
            .and_then(|track| track.kind.as_instrument())
            .map(|inner| &inner.instrument_state.extra)
    }

    /// Replaces the structured extra state (`PluginState::extra`) of a built-in instrument track.
    ///
    /// When the instrument supports lock-free runtime patch snapshots
    /// (`Instrument::build_runtime_patch`), the update is pushed directly to the audio thread via
    /// [`EngineCommand::UpdateInstrumentPatch`] without rebuilding the render graph or interrupting
    /// playback. Returns `Ok(true)` when the stored state changed.
    pub fn set_instrument_extra(
        &mut self,
        track: TrackId,
        extra: serde_json::Value,
    ) -> Result<bool, SessionError> {
        self.replace_instrument_extra(track, extra, Self::record_repeating)
    }

    /// Record an individual button press separately from continuous patch adjustments.
    pub(crate) fn set_discrete_instrument_extra(
        &mut self,
        track: TrackId,
        extra: serde_json::Value,
    ) -> Result<bool, SessionError> {
        self.replace_instrument_extra(track, extra, Self::record)
    }

    fn replace_instrument_extra(
        &mut self,
        track: TrackId,
        extra: serde_json::Value,
        record: fn(&mut Self, Edit),
    ) -> Result<bool, SessionError> {
        let index = self.require_track(track)?;
        let (instrument_id, unchanged) = {
            let Some(inner) = self.project.tracks[index].kind.as_instrument() else {
                return Err(SessionError::WrongTrackKind {
                    id: track.0,
                    expected: "instrument",
                    actual: self.project.tracks[index].kind.label(),
                });
            };
            (
                inner.instrument_id.clone(),
                inner.instrument_state.extra == extra,
            )
        };
        if unchanged {
            return Ok(false);
        }
        record(self, Edit::SetPluginState);
        if let Some(inner) = self.project.tracks[index].kind.as_instrument_mut() {
            inner.instrument_state.extra = extra.clone();
        }
        if !self.needs_rebuild
            && let Some(patch) = self
                .registry
                .create_instrument(&instrument_id)
                .ok()
                .and_then(|instrument| instrument.build_runtime_patch(&extra))
        {
            self.send(EngineCommand::UpdateInstrumentPatch {
                track: index,
                patch,
            });
        } else {
            self.rebuild_graph();
        }
        Ok(true)
    }

    /// Every automated parameter in the document.
    pub fn automation(&self) -> &Automation {
        &self.project.automation
    }

    /// Whether `target` is driven by a lane rather than by its stored value.
    ///
    /// A frontend asks before letting a fader be dragged: moving one that automation is about to
    /// overwrite looks like a control that does not work.
    pub fn is_automated(&self, target: ParamTarget) -> bool {
        self.project.automation.lane(target).is_some()
    }

    /// The value driving `target` at `at`, or `None` when it is not automated.
    pub fn automated_value(&self, target: ParamTarget, at: Ticks) -> Option<f32> {
        self.project.automation.value_at(target, at.max_zero())
    }

    /// Writes a point on `target`'s lane, starting the lane if it had none.
    ///
    /// The value is clamped by the parameter's own descriptor, which is also what snaps a
    /// discrete one onto a step: a lane is written in the parameter's units, so a point outside
    /// its range is a point the plugin would refuse anyway.
    ///
    /// Returns whether anything changed, which is `false` for a target this document does not
    /// have and for a point identical to the one already there.
    pub fn set_automation_point(&mut self, target: ParamTarget, at: Ticks, value: f32) -> bool {
        let Some(descriptor) = self.automatable(target) else {
            return false;
        };
        let value = descriptor.clamp(value);
        let curve = curve_for(&descriptor);
        let at = at.max_zero();
        // Only read when the lane is being created, and the same key the parameter's static value
        // is stored under — a lane and a stored value that disagreed about which parameter they
        // were about would be worse than either being wrong alone.
        let key = (!target.is_builtin()).then(|| descriptor.key.to_string());
        let mut probe = self.project.automation.clone();
        if !probe.set_point(target, key, curve, at, value) || probe == self.project.automation {
            return false;
        }
        self.record(Edit::WriteAutomation(target));
        self.project.automation = probe;
        self.invalidate_graph();
        true
    }

    /// Holds `target` at `value` across `from..to`, leaving the rest of its lane alone.
    ///
    /// The section-sized gesture: "this stretch, two decibels quieter". Four points say it —
    /// the held value at `from` and again just before `to`, and the surrounding value just
    /// before `from` and at `to` — with a short ramp at each edge (a thirty-second note),
    /// because a fader that steps within one sample is a click. Points already inside the
    /// stretch are removed: they were the previous answer to the same question.
    ///
    /// What "surrounding" means is read before anything is written: the lane where one exists,
    /// the stored static value where none does — so the first hold on an unautomated fader
    /// pins the fader's own position everywhere outside the stretch, and a second hold on a
    /// different stretch composes with the first instead of erasing it.
    ///
    /// One undo step. Returns whether anything changed, which is `false` for a target the
    /// document does not have, an empty stretch, and a hold identical to what was already
    /// there.
    pub fn hold_automation(
        &mut self,
        target: ParamTarget,
        from: Ticks,
        to: Ticks,
        value: f32,
    ) -> bool {
        let Some(descriptor) = self.automatable(target) else {
            return false;
        };
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        let (from, to) = (from.max_zero(), to.max_zero());
        if from == to {
            return false;
        }
        let value = descriptor.clamp(value);

        // The edges, sized down for a stretch too short to fit two of them.
        let ramp = Ticks((Ticks::QUARTER.0 / 8).min((to - from).0 / 4).max(1));
        let lead = (from - ramp).max_zero();
        let tail = to - ramp;

        // Read before any write moves the answer.
        let outside = |at: Ticks| {
            self.automated_value(target, at)
                .unwrap_or_else(|| self.param_value(target, &descriptor))
        };
        let before = outside(lead);
        let after = outside(to);
        let stale: Vec<Ticks> = self
            .project
            .automation
            .lane(target)
            .map(|lane| {
                lane.points()
                    .iter()
                    .map(|point| point.tick)
                    .filter(|tick| *tick > lead && *tick < to)
                    .collect()
            })
            .unwrap_or_default();

        self.begin_transaction(Edit::WriteAutomation(target));
        for tick in stale {
            self.remove_automation_point(target, tick);
        }
        if lead < from {
            self.set_automation_point(target, lead, before);
        }
        self.set_automation_point(target, from, value);
        if tail > from {
            self.set_automation_point(target, tail, value);
        }
        self.set_automation_point(target, to, after);
        self.end_transaction()
    }

    /// Offsets a gain envelope in a range, preserving its shape and all values outside it.
    ///
    /// Short linear ramps inside the range blend the offset in and out. Returns false for
    /// an invalid target, range, nonfinite delta, or values outside the gain limits. Validation
    /// finishes before any edit; a successful operation is one undo step.
    pub fn offset_gain_range(
        &mut self,
        target: ParamTarget,
        from: Ticks,
        to: Ticks,
        delta: f32,
    ) -> bool {
        if !matches!(target, ParamTarget::TrackGain(_) | ParamTarget::MasterGain)
            || !delta.is_finite()
            || from < Ticks::ZERO
            || to - from < Ticks(4)
        {
            return false;
        }
        let Some(descriptor) = self.automatable(target) else {
            return false;
        };
        let ramp = Ticks((Ticks::QUARTER.0 / 8).min((to - from).0 / 4).max(1));
        let first = from + ramp;
        let last = to - ramp;
        let mut ticks = vec![from, first, last, to];
        if let Some(lane) = self.project.automation.lane(target) {
            ticks.extend(
                lane.points()
                    .iter()
                    .map(|point| point.tick)
                    .filter(|tick| *tick > from && *tick < to),
            );
        } else if from > Ticks::ZERO {
            ticks.push(Ticks::ZERO);
        }
        ticks.sort();
        ticks.dedup();
        let mut points = Vec::new();
        for tick in ticks {
            let original = self
                .automated_value(target, tick)
                .unwrap_or_else(|| self.param_value(target, &descriptor));
            let weight = if tick <= from || tick >= to {
                0.0
            } else if tick < first {
                (tick - from).0 as f32 / ramp.0 as f32
            } else if tick > last {
                (to - tick).0 as f32 / ramp.0 as f32
            } else {
                1.0
            };
            let value = original + delta * weight;
            if !value.is_finite() || value < descriptor.min || value > descriptor.max {
                return false;
            }
            points.push((tick, value));
        }
        self.begin_transaction(Edit::WriteAutomation(target));
        for (tick, value) in points {
            self.set_automation_point(target, tick, value);
        }
        self.end_transaction();
        true
    }

    /// Moves a point along its lane, taking a new value with it.
    ///
    /// Returns where it landed, which is not always where it was asked to go: dropped onto
    /// another point it replaces that one, since one instant cannot hold two values. A drag wants
    /// [`Self::begin_transaction`] around the whole gesture, the way every other drag does.
    pub fn move_automation_point(
        &mut self,
        target: ParamTarget,
        from: Ticks,
        to: Ticks,
        value: f32,
    ) -> Option<Ticks> {
        let descriptor = self.automatable(target)?;
        let value = descriptor.clamp(value);
        let mut probe = self.project.automation.clone();
        let landed = probe.move_point(target, from, to.max_zero(), value)?;
        if probe == self.project.automation {
            return Some(landed);
        }
        self.record(Edit::WriteAutomation(target));
        self.project.automation = probe;
        self.invalidate_graph();
        Some(landed)
    }

    /// Removes one point, and the lane with it when that was the last one.
    ///
    /// A lane holding nothing is not an empty lane, it is no lane: the parameter goes back to
    /// the value stored on its strip or in its plugin state.
    pub fn remove_automation_point(&mut self, target: ParamTarget, at: Ticks) -> bool {
        let mut probe = self.project.automation.clone();
        if !probe.remove_point(target, at) {
            return false;
        }
        self.record(Edit::EraseAutomation);
        self.project.automation = probe;
        self.invalidate_graph();
        true
    }

    /// Removes a whole lane, giving the parameter its stored value back.
    pub fn clear_automation(&mut self, target: ParamTarget) -> bool {
        let mut probe = self.project.automation.clone();
        if !probe.remove_lane(target) {
            return false;
        }
        self.record(Edit::ClearAutomation);
        self.project.automation = probe;
        self.invalidate_graph();
        true
    }

    /// Changes how an existing lane gets between its points.
    pub fn set_automation_curve(&mut self, target: ParamTarget, curve: AutomationCurve) -> bool {
        let mut probe = self.project.automation.clone();
        if !probe.set_curve(target, curve) || probe == self.project.automation {
            return false;
        }
        self.record(Edit::WriteAutomation(target));
        self.project.automation = probe;
        self.invalidate_graph();
        true
    }

    /// Re-points every automated plugin parameter at the key its lane was saved under.
    ///
    /// A lane addresses a plugin parameter by position, and a plugin is free to move one: a hosted
    /// CLAP plugin renumbers its whole list the moment its author inserts a parameter, and a
    /// built-in one does the same on any in-house edit to its `parameters()`. So a document that
    /// has been away is asked, once, where each key sits now — and a lane whose parameter no longer
    /// exists is dropped rather than left driving whatever took its place. When the plugin itself
    /// is unavailable, its lanes stay in the document for the next machine that can load it.
    ///
    /// Called from [`Session::open`](Session::open) after the graph is built, because a hosted
    /// plugin cannot be asked for its parameter list until it has been placed. Returns whether the
    /// document was changed, which leaves the project dirty for the same reason a relocated audio
    /// file does: the answer is worth keeping, and only a save keeps it.
    pub(super) fn realign_automation(&mut self) -> bool {
        let asking: Vec<(ParamTarget, String)> = self
            .project
            .automation
            .lanes()
            .iter()
            .filter_map(|lane| Some((lane.target, lane.key()?.to_string())))
            .collect();
        if asking.is_empty() {
            return false;
        }

        // One list per *plugin*, not per lane: reading a hosted plugin's parameters is a call into
        // somebody else's binary per parameter, and a strip with thirty automated knobs is one
        // plugin, asked once.
        let mut lists = Vec::new();
        for (target, _) in &asking {
            let plugin = target.with_param(ParamId(0));
            if lists.iter().any(|(seen, _)| *seen == plugin) {
                continue;
            }
            lists.push((plugin, self.automation_plugin_descriptors(plugin)));
        }

        let mut automation = std::mem::take(&mut self.project.automation);
        let changed = automation.realign_by_key(|target, key| {
            let plugin = target.with_param(ParamId(0));
            match &lists.iter().find(|(seen, _)| *seen == plugin)?.1 {
                Some(list) => list
                    .iter()
                    .find(|descriptor| descriptor.key == key)
                    .map(|descriptor| descriptor.id),
                None => target.param(),
            }
        });
        self.project.automation = automation;
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// `None` means the saved plugin cannot be queried. An empty list is authoritative.
    fn automation_plugin_descriptors(
        &mut self,
        target: ParamTarget,
    ) -> Option<Arc<Vec<ParamDescriptor>>> {
        match target {
            ParamTarget::Instrument { track, .. } => {
                let unavailable = self
                    .project
                    .track(track)
                    .and_then(|track| track.kind.as_instrument())
                    .is_some_and(|instrument| {
                        if instrument.is_hosted() {
                            self.hosted_instrument_name(track).is_none()
                        } else {
                            !self.registry.has_instrument(&instrument.instrument_id)
                        }
                    });
                (!unavailable).then(|| self.instrument_descriptors(track))
            }
            ParamTarget::Effect { track, slot, .. } => {
                let unavailable = self
                    .strip(track)
                    .and_then(|strip| strip.effects.iter().find(|effect| effect.id == slot))
                    .is_some_and(|effect| {
                        if effect.is_hosted() {
                            self.hosted_name(slot).is_none()
                        } else {
                            !self.registry.has_effect(&effect.effect_id)
                        }
                    });
                (!unavailable).then(|| self.effect_descriptors(slot))
            }
            _ => Some(Arc::default()),
        }
    }

    /// The descriptor for a target this document can actually automate.
    ///
    /// `None` for one it does not have. [`Self::descriptor_for`] answers for a track id nobody
    /// ever created, because a fader's descriptor is synthesised rather than looked up — so the
    /// existence check has to be made here, or a lane could be written into thin air and then
    /// dropped again by the graph builder without anyone being told.
    pub fn automatable(&mut self, target: ParamTarget) -> Option<ParamDescriptor> {
        let present = match target {
            ParamTarget::MasterGain | ParamTarget::MasterPan => true,
            ParamTarget::TrackGain(id) | ParamTarget::TrackPan(id) => {
                self.project.track(id).is_some()
            }
            ParamTarget::Output { track, to, tap } => {
                self.project.track(track).is_some_and(|track| {
                    track
                        .outputs
                        .iter()
                        .any(|existing| existing.key() == (to, tap))
                })
            }
            ParamTarget::Instrument { track, .. } => self.project.track(track).is_some(),
            ParamTarget::Effect { track, slot, .. } => self
                .strip(track)
                .is_some_and(|strip| strip.effects.iter().any(|effect| effect.id == slot)),
        };
        present
            .then(|| self.descriptor_for(target))
            .flatten()
            .filter(|descriptor| !descriptor.read_only)
    }

    pub(super) fn strip(&self, track: Option<TrackId>) -> Option<&auris_core::MixerStrip> {
        match track {
            Some(id) => self.project.track(id).map(|t| &t.mixer),
            None => Some(&self.project.master),
        }
    }

    fn plugin_id_for(&self, target: ParamTarget) -> Option<String> {
        match target {
            ParamTarget::Instrument { track, .. } => Some(
                self.project
                    .track(track)?
                    .kind
                    .as_instrument()?
                    .instrument_id
                    .clone(),
            ),
            ParamTarget::Effect { track, slot, .. } => Some(
                self.strip(track)?
                    .effects
                    .iter()
                    .find(|s| s.id == slot)?
                    .effect_id
                    .clone(),
            ),
            _ => None,
        }
    }

    /// The key a target's parameter is stored under in the document.
    ///
    /// Through [`Self::descriptor_for`], which is the one place that knows a hosted plugin can
    /// only be asked by slot. It used to go to the registry itself, and the registry answering
    /// "no such plugin" for a CLAP effect meant there was no key to write under — so every drag
    /// on one of its sliders was computed, clamped and then thrown away, which looks exactly like
    /// a control that does not work.
    fn param_key(&mut self, target: ParamTarget) -> Option<String> {
        self.descriptor_for(target)
            .filter(|descriptor| !descriptor.read_only)
            .map(|descriptor| descriptor.key.to_string())
    }
}

fn seed_positions(view: &mut MixerGraphView, nodes: &BTreeMap<String, MixerNodePosition>) {
    for (key, position) in nodes {
        if position.x.is_finite() && position.y.is_finite() {
            view.nodes.entry(key.clone()).or_insert(*position);
        }
    }
}

/// How a new lane over a parameter should get between its points.
///
/// A parameter with discrete positions holds; everything else runs in a straight line.
/// Interpolating a chooser would sweep through every option between two settings and sound all of
/// them on the way — a filter opening is a gesture, a waveform changing is not.
///
/// Only consulted when a lane is created. Changing an existing one is
/// [`Session::set_automation_curve`], so writing a point cannot restyle a curve somebody shaped.
fn curve_for(descriptor: &ParamDescriptor) -> AutomationCurve {
    match descriptor.steps {
        Some(_) => AutomationCurve::Hold,
        None => AutomationCurve::Linear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{Scratch, session, undo_depth};
    use auris_core::param::ParamId;

    /// The compressor's registry id, which is the one built-in that listens to a key.
    const COMPRESSOR: &str = "auris.fx.compressor";

    #[test]
    fn mixer_layout_gestures_and_arrangement_undo_without_rebuilding_audio_or_rewinding_camera() {
        let mut session = session();
        let track = session.add_bus_track("Layout");
        let key = crate::mixer_graph::MixerNode(Some(track)).key();
        let baseline: BTreeMap<_, _> = [
            (key.clone(), MixerNodePosition { x: 24., y: 80. }),
            ("track:master".into(), MixerNodePosition { x: 400., y: 50. }),
        ]
        .into();
        session.forget_history();
        let revision = session.revision();
        session.seed_mixer_node_positions(&baseline);
        assert!(!session.is_dirty());
        assert_eq!(session.revision(), revision);
        let meters = Arc::clone(&session.signal_meters);
        session.begin_transaction(Edit::MoveMixerNodes);
        for x in [40., 60., 95.] {
            assert!(
                session.move_mixer_nodes([(key.clone(), MixerNodePosition { x, y: 110. })].into())
            );
            assert!(!session.can_undo());
        }
        assert!(session.end_transaction());
        let moved = session.project().mixer_graph_view.nodes.clone();
        let mut view = session.project().mixer_graph_view.clone();
        view.zoom = 0.25;
        view.pan_x = -130.;
        view.pan_y = 55.;
        session.set_mixer_graph_view(view.clone());
        assert_eq!(session.undo(), Some(Edit::MoveMixerNodes));
        assert_eq!(session.project().mixer_graph_view.nodes, baseline);
        assert!(!session.can_undo(), "one drag creates one step");
        assert_eq!(session.project().mixer_graph_view.zoom, view.zoom);
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));
        assert_eq!(session.redo(), Some(Edit::MoveMixerNodes));
        assert_eq!(session.project().mixer_graph_view, view);

        assert!(session.arrange_mixer_nodes(baseline.clone()));
        assert!(!session.arrange_mixer_nodes(baseline.clone()));
        assert_eq!(session.undo(), Some(Edit::ArrangeMixerNodes));
        assert_eq!(session.project().mixer_graph_view.nodes, moved);
        assert_eq!(session.redo(), Some(Edit::ArrangeMixerNodes));
        assert_eq!(session.project().mixer_graph_view.nodes, baseline);
        assert_eq!(
            (
                session.project().mixer_graph_view.pan_x,
                session.project().mixer_graph_view.pan_y
            ),
            (view.pan_x, view.pan_y)
        );
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));

        session.forget_history();
        session.begin_transaction(Edit::MoveMixerNodes);
        session.move_mixer_nodes([(key, MixerNodePosition { x: 1000., y: 900. })].into());
        assert!(session.revert_transaction());
        assert_eq!(session.project().mixer_graph_view.nodes, baseline);
        assert!(!session.is_dirty());
        assert!(!session.can_undo());
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));
    }

    #[test]
    fn invalid_and_unchanged_mixer_layouts_keep_the_redo_branch_and_saved_state() {
        let mut session = session();
        let baseline: BTreeMap<_, _> =
            [("track:master".into(), MixerNodePosition { x: 24., y: 80. })].into();
        session.seed_mixer_node_positions(&baseline);
        session.forget_history();
        session.move_mixer_nodes(
            [("track:master".into(), MixerNodePosition { x: 90., y: 80. })].into(),
        );
        session.undo().unwrap();
        let before = session.project().clone();
        for nodes in [
            BTreeMap::new(),
            baseline,
            [(
                "track:master".into(),
                MixerNodePosition {
                    x: f32::NAN,
                    y: 80.,
                },
            )]
            .into(),
            [
                ("track:master".into(), MixerNodePosition { x: 42., y: 80. }),
                ("track:999".into(), MixerNodePosition::default()),
            ]
            .into(),
        ] {
            assert!(!session.move_mixer_nodes(nodes));
            assert_eq!(session.project(), &before);
            assert!(session.can_redo());
            assert!(!session.is_dirty());
        }
        assert!(session.redo().is_some());
    }

    #[test]
    fn mixer_layout_transactions_restore_other_edits_when_a_caller_includes_them() {
        let mut session = session();
        let baseline = [("track:master".into(), MixerNodePosition::default())].into();
        session.seed_mixer_node_positions(&baseline);
        session.forget_history();
        session.begin_transaction(Edit::MoveMixerNodes);
        let track = session.add_bus_track("Included edit");
        session.move_mixer_nodes(
            [("track:master".into(), MixerNodePosition { x: 55., y: 55. })].into(),
        );
        session.end_transaction();
        assert_eq!(session.undo(), Some(Edit::ExternalChanges));
        assert!(session.project().track(track).is_none());
        assert_eq!(session.project().mixer_graph_view.nodes, baseline);
        session.redo().unwrap();
        assert!(session.project().track(track).is_some());
        session.begin_transaction(Edit::MoveMixerNodes);
        let cancelled = session.add_bus_track("Cancelled batch");
        session.move_mixer_nodes(
            [("track:master".into(), MixerNodePosition { x: 80., y: 90. })].into(),
        );
        session.revert_transaction();
        assert!(session.project().track(cancelled).is_none());
    }

    #[test]
    fn mixer_layout_undo_after_save_keeps_save_metadata_and_the_live_audio_graph() {
        let mut session = session();
        let baseline = [("track:master".into(), MixerNodePosition::default())].into();
        session.seed_mixer_node_positions(&baseline);
        session.forget_history();
        session.move_mixer_nodes(
            [("track:master".into(), MixerNodePosition { x: 120., y: 70. })].into(),
        );
        let moved = session.project().mixer_graph_view.nodes.clone();
        let scratch = Scratch::new("mixer-layout-save-undo");
        session.save_as(&scratch.join("Layout.auris")).unwrap();
        let saved_by = session.project().saved_by.clone();
        assert!(!saved_by.is_empty());
        let meters = Arc::clone(&session.signal_meters);
        session.undo().unwrap();
        assert_eq!(session.project().mixer_graph_view.nodes, baseline);
        assert_eq!(session.project().saved_by, saved_by);
        assert!(session.is_dirty());
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));
        session.redo().unwrap();
        assert_eq!(session.project().mixer_graph_view.nodes, moved);
        assert_eq!(session.project().saved_by, saved_by);
        assert!(!session.is_dirty());
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));
    }

    #[test]
    fn mixer_view_is_saved_without_audio_rebuild_or_musical_history_changes() {
        use auris_core::project::{MixerGraphView, MixerNodePosition};
        let mut session = session();
        session.forget_history();
        let meters = Arc::clone(&session.signal_meters);
        let view = MixerGraphView {
            nodes: [(
                "track:master".into(),
                MixerNodePosition { x: -72.0, y: 800.0 },
            )]
            .into(),
            zoom: 0.125,
            pan_x: 31.0,
            pan_y: -700.0,
        };
        session.set_mixer_graph_view(view.clone());
        assert!(session.is_dirty());
        assert!(!session.can_undo());
        assert!(Arc::ptr_eq(&meters, &session.signal_meters));
        let revision = session.revision();
        session.set_mixer_graph_view(view.clone());
        assert_eq!(session.revision(), revision);

        session.add_bus_track("Undoable");
        session.undo().unwrap();
        let mut moved = view.clone();
        moved.pan_x = 500.0;
        session.set_mixer_graph_view(moved.clone());
        assert!(session.can_redo());
        session.redo().unwrap();
        assert_eq!(session.project().mixer_graph_view, moved);
        session.undo().unwrap();
        assert_eq!(session.project().mixer_graph_view, moved);

        session.begin_transaction(Edit::ExternalChanges);
        session.set_mixer_graph_view(view.clone());
        assert!(!session.end_transaction());
        assert!(!session.can_undo());
        assert!(session.is_dirty());

        let scratch = Scratch::new("mixer-view");
        let report = session.save_as(&scratch.join("View.auris")).unwrap();
        assert!(!session.is_dirty());
        session.new_project();
        assert_eq!(
            session.project().mixer_graph_view,
            MixerGraphView::default()
        );
        session.open(&report.document).unwrap();
        assert_eq!(session.project().mixer_graph_view, view);
        assert!(!session.is_dirty());

        let job = session.begin_save_in_place().unwrap();
        let result = job
            .run(&std::sync::atomic::AtomicBool::new(false))
            .unwrap()
            .unwrap();
        session.set_mixer_graph_view(moved.clone());
        assert!(session.continue_save(result).is_none());
        assert_eq!(session.project().mixer_graph_view, moved);
        assert!(session.is_dirty());
    }

    #[test]
    fn signal_observation_is_transient_and_follows_graph_rebuilds_and_undo() {
        let mut session = session();
        let track = session.add_bus_track("Source");
        let bus = session.add_bus_track("Return");
        session
            .add_track_output(track, auris_core::Destination::Bus(bus))
            .unwrap();
        session.forget_history();
        let before = session.project().clone();
        let dirty = session.is_dirty();
        session.watch_mixer_signals(true);
        let old = Arc::clone(&session.signal_meters);
        assert!(old.is_watched());
        assert_eq!(session.project(), &before);
        assert_eq!(session.is_dirty(), dirty);

        session.add_effect(Some(track), COMPRESSOR).unwrap();
        assert!(!Arc::ptr_eq(&old, &session.signal_meters));
        assert!(!old.is_watched());
        assert!(session.signal_meters.is_watched());
        assert!(
            session
                .mixer_graph()
                .edges
                .iter()
                .all(|edge| session.mixer_edge_peak(edge) == 0.)
        );
        session.watch_mixer_signals(false);
        assert!(!session.signal_meters.is_watched());
        session.watch_mixer_signals(true);
        assert_eq!(undo_depth(&mut session), 1);
        assert!(session.signal_meters.is_watched());
    }

    #[test]
    fn automation_batches_validate_before_mutation_and_undo_as_one_edit() {
        let mut session = session();
        let track = session.add_default_instrument_track("Envelope").unwrap();
        let target = ParamTarget::TrackGain(track);
        let points = [
            AutomationPoint::new(Ticks::ZERO, -12.0),
            AutomationPoint::new(Ticks::QUARTER * 4, 0.0),
        ];
        assert!(
            session
                .write_automation_points(target, &points, true, Some(AutomationCurve::Linear))
                .unwrap()
        );
        assert_eq!(
            session.automated_value(target, Ticks::QUARTER * 2),
            Some(-6.0)
        );
        let saved = session.automation().clone();
        for bad in [
            vec![points[0], AutomationPoint::new(Ticks::QUARTER, f32::NAN)],
            vec![points[0], AutomationPoint::new(Ticks(-1), 0.0)],
            vec![points[0], points[0]],
            Vec::new(),
        ] {
            assert!(
                session
                    .write_automation_points(target, &bad, true, None)
                    .is_err()
            );
            assert_eq!(session.automation(), &saved);
        }
        session.undo();
        assert!(!session.is_automated(target));
        session.undo();
        assert!(session.project().track(track).is_none());
    }

    #[test]
    fn gain_offsets_keep_an_existing_curve_and_restore_both_edges() {
        let mut session = session();
        let track = session.add_default_instrument_track("Envelope").unwrap();
        let target = ParamTarget::TrackGain(track);
        for (beat, value) in [(0, -12.0), (4, -10.0), (8, -6.0), (12, -8.0), (16, -12.0)] {
            session.set_automation_point(target, Ticks::QUARTER * beat, value);
        }
        let before = session.project().clone();
        assert!(session.offset_gain_range(target, Ticks::QUARTER * 4, Ticks::QUARTER * 12, -3.0));
        for beat in [0, 2, 4, 12, 14, 16] {
            assert_eq!(
                session.automated_value(target, Ticks::QUARTER * beat),
                before.automation.value_at(target, Ticks::QUARTER * beat)
            );
        }
        for beat in [5, 6, 8, 10, 11] {
            assert!(
                (session
                    .automated_value(target, Ticks::QUARTER * beat)
                    .unwrap()
                    - before
                        .automation
                        .value_at(target, Ticks::QUARTER * beat)
                        .unwrap()
                    + 3.0)
                    .abs()
                    < 0.001
            );
        }
        session.undo();
        assert_eq!(session.project(), &before);
        assert!(!session.offset_gain_range(target, Ticks::QUARTER * 4, Ticks::QUARTER * 12, 40.0));
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn a_hold_covers_its_stretch_and_nothing_else() {
        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let target = ParamTarget::TrackGain(track);
        session.set_param(target, -6.0);

        let quarter = |n: i64| Ticks(Ticks::QUARTER.0 * n);
        assert!(session.hold_automation(target, quarter(8), quarter(16), -9.0));

        // Inside, the held value; outside, the fader position the track already had — the
        // first hold on an unautomated fader pins the fader everywhere it does not reach.
        assert_eq!(session.automated_value(target, Ticks::ZERO), Some(-6.0));
        assert_eq!(session.automated_value(target, quarter(8)), Some(-9.0));
        assert_eq!(session.automated_value(target, quarter(12)), Some(-9.0));
        assert_eq!(session.automated_value(target, quarter(16)), Some(-6.0));
        assert_eq!(session.automated_value(target, quarter(32)), Some(-6.0));

        // Saying the same thing again is not an edit, and one undo takes the whole hold back
        // rather than one of its points.
        assert!(!session.hold_automation(target, quarter(8), quarter(16), -9.0));
        session.undo();
        assert!(!session.is_automated(target));
    }

    #[test]
    fn two_holds_compose_rather_than_erase_each_other() {
        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let target = ParamTarget::TrackGain(track);
        let quarter = |n: i64| Ticks(Ticks::QUARTER.0 * n);

        assert!(session.hold_automation(target, quarter(8), quarter(16), -3.0));
        assert!(session.hold_automation(target, quarter(24), quarter(32), -6.0));
        assert_eq!(session.automated_value(target, quarter(12)), Some(-3.0));
        assert_eq!(session.automated_value(target, quarter(20)), Some(0.0));
        assert_eq!(session.automated_value(target, quarter(28)), Some(-6.0));
        assert_eq!(session.automated_value(target, quarter(40)), Some(0.0));

        // A hold placed over an earlier one is the new answer to that stretch: the old
        // points under it go, rather than fighting the new edges.
        assert!(session.hold_automation(target, quarter(8), quarter(16), -12.0));
        assert_eq!(session.automated_value(target, quarter(12)), Some(-12.0));
        assert_eq!(session.automated_value(target, quarter(28)), Some(-6.0));
    }

    #[test]
    fn a_hold_on_nothing_holds_nothing() {
        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let target = ParamTarget::TrackGain(track);
        // A track the document does not have, and a stretch with no width.
        assert!(!session.hold_automation(
            ParamTarget::TrackGain(TrackId(9_999)),
            Ticks::ZERO,
            Ticks::QUARTER,
            -3.0
        ));
        assert!(!session.hold_automation(target, Ticks::QUARTER, Ticks::QUARTER, -3.0));
        assert!(!session.is_automated(target));
    }

    #[test]
    fn only_an_effect_that_listens_is_offered_a_source() {
        let mut session = session();
        let track = session.add_default_instrument_track("Bass").unwrap();
        let keyed = session.add_effect(Some(track), COMPRESSOR).unwrap();
        let plain = session.add_effect(Some(track), "auris.fx.reverb").unwrap();
        assert!(session.effect_wants_sidechain(Some(track), keyed));
        assert!(!session.effect_wants_sidechain(Some(track), plain));
        // Asked twice, because the answer is cached after the first instantiation and a cache
        // that answers differently the second time is worse than no cache.
        assert!(session.effect_wants_sidechain(Some(track), keyed));
    }

    #[test]
    fn a_key_is_written_down_and_taken_back() {
        let mut session = session();
        let kick = session.add_default_instrument_track("Kick").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let slot = session.add_effect(Some(bass), COMPRESSOR).unwrap();
        assert_eq!(session.effect_sidechain(Some(bass), slot), None);

        session
            .set_effect_sidechain(Some(bass), slot, Some(kick))
            .expect("the kick is upstream of nothing");
        assert_eq!(session.effect_sidechain(Some(bass), slot), Some(kick));

        // Writing the same key again is not an edit, so it cannot cost an undo step: one undo
        // still has to reach all the way back past the write that did happen.
        session
            .set_effect_sidechain(Some(bass), slot, Some(kick))
            .expect("no change");
        session.undo();
        assert_eq!(session.effect_sidechain(Some(bass), slot), None);
    }

    #[test]
    fn a_key_that_cannot_be_rendered_is_refused_without_costing_an_undo_step() {
        let mut session = session();
        let kick = session.add_default_instrument_track("Kick").unwrap();
        let bus = session.add_bus_track("Drums");
        session
            .set_track_output(kick, auris_core::project::Destination::Bus(bus))
            .expect("a bus is a bus");
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let slot = session.add_effect(Some(kick), COMPRESSOR).unwrap();
        session
            .set_effect_sidechain(Some(kick), slot, Some(bass))
            .expect("the bass is downstream of nothing");

        // The kick already feeds the bus, so the bus cannot be rendered before it.
        assert!(matches!(
            session.set_effect_sidechain(Some(kick), slot, Some(bus)),
            Err(SessionError::RoutingLoop { from, to }) if from == bus.0 && to == kick.0
        ));
        // Nor can a chain key from the track it is sitting on.
        assert!(matches!(
            session.set_effect_sidechain(Some(kick), slot, Some(kick)),
            Err(SessionError::RoutingLoop { .. })
        ));
        // Nor from a track that is not there.
        assert!(matches!(
            session.set_effect_sidechain(Some(kick), slot, Some(TrackId(9_999))),
            Err(SessionError::UnknownTrack(_))
        ));
        assert_eq!(session.effect_sidechain(Some(kick), slot), Some(bass));
        // A refusal is not an edit: one undo has to reach past all three of them to the write
        // that succeeded, rather than being spent on a step that reverses nothing.
        session.undo();
        assert_eq!(session.effect_sidechain(Some(kick), slot), None);
    }

    #[test]
    fn the_sources_offered_are_the_ones_that_could_actually_be_used() {
        let mut session = session();
        let kick = session.add_default_instrument_track("Kick").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let bus = session.add_bus_track("Drums");
        session
            .set_track_output(kick, auris_core::project::Destination::Bus(bus))
            .expect("a bus is a bus");

        // On the bass: everything but itself, since nothing is downstream of it.
        assert_eq!(session.sidechain_sources(Some(bass)), vec![kick, bus]);
        // On the kick: not itself, and not the bus it feeds.
        assert_eq!(session.sidechain_sources(Some(kick)), vec![bass]);
        // On the master, which runs last: everything.
        assert_eq!(session.sidechain_sources(None), vec![kick, bass, bus]);
    }

    #[test]
    fn deleting_the_track_a_chain_was_keyed_from_clears_the_key() {
        let mut session = session();
        let kick = session.add_default_instrument_track("Kick").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let slot = session.add_effect(Some(bass), COMPRESSOR).unwrap();
        session
            .set_effect_sidechain(Some(bass), slot, Some(kick))
            .expect("upstream of nothing");

        session.remove_track(kick).expect("the kick is there");
        assert_eq!(session.effect_sidechain(Some(bass), slot), None);
    }

    #[test]
    fn parameters_round_trip_through_the_document() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let target = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        let descriptor = session.descriptor_for(target).unwrap();

        let value = descriptor.clamp(descriptor.max);
        session.set_param(target, value);
        assert_eq!(session.param_value(target, &descriptor), value);

        // The value must land in the saved state under the descriptor's stable key.
        let state = &session
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state;
        assert_eq!(state.params.get(descriptor.key.as_ref()), Some(&value));
    }

    #[test]
    fn mixer_controls_get_synthesised_descriptors() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();

        let gain = session
            .descriptor_for(ParamTarget::TrackGain(track))
            .unwrap();
        assert_eq!(gain.format(0.0), "+0.0 dB");
        session.set_param(ParamTarget::TrackGain(track), -6.0);
        assert_eq!(session.project().track(track).unwrap().mixer.gain_db, -6.0);

        let pan = session.descriptor_for(ParamTarget::MasterPan).unwrap();
        assert_eq!(pan.format(0.0), "C");
        session.set_param(ParamTarget::MasterPan, 1.0);
        assert_eq!(session.project().master.pan, 1.0);
    }

    #[test]
    fn a_lane_takes_over_a_parameter_and_giving_it_up_hands_it_back() {
        // The whole contract in one test: no lane means no answer and the stored value stands,
        // a lane answers, and removing the last point is removing the lane.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        assert_eq!(session.automated_value(fader, Ticks::ZERO), None);
        assert!(!session.is_automated(fader));

        assert!(session.set_automation_point(fader, Ticks::ZERO, -6.0));
        assert!(session.is_automated(fader));
        assert_eq!(
            session.automated_value(fader, Ticks::from_beats(9.0)),
            Some(-6.0)
        );

        assert!(session.remove_automation_point(fader, Ticks::ZERO));
        assert!(!session.is_automated(fader));
        assert_eq!(session.automated_value(fader, Ticks::ZERO), None);
    }

    #[test]
    fn a_lane_reads_between_its_points() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        session.set_automation_point(fader, Ticks::ZERO, -12.0);
        session.set_automation_point(fader, Ticks::from_beats(8.0), 0.0);
        assert_eq!(
            session.automated_value(fader, Ticks::from_beats(4.0)),
            Some(-6.0)
        );
    }

    #[test]
    fn a_written_value_is_clamped_by_the_parameter_it_drives() {
        // A lane is written in the parameter's own units, so a point outside its range is a point
        // the plugin would refuse anyway — better stored as what will actually be heard.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        session.set_automation_point(fader, Ticks::ZERO, 500.0);
        let written = session.automated_value(fader, Ticks::ZERO).expect("a lane");
        assert!(
            written <= 12.0,
            "the fader tops out at +12 dB, wrote {written}"
        );
    }

    #[test]
    fn a_discrete_parameter_gets_a_lane_that_holds() {
        // Interpolating a chooser would sweep through every option between two settings and sound
        // all of them. Which curve a lane gets is decided where the descriptor is legible.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_track_instrument(track, "auris.synth.chiptune")
            .unwrap();
        let waveform = session
            .param_descriptors(
                &session.project().tracks[0]
                    .kind
                    .as_instrument()
                    .unwrap()
                    .instrument_id
                    .clone(),
            )
            .iter()
            .position(|descriptor| descriptor.steps.is_some())
            .map(|index| ParamTarget::Instrument {
                track,
                param: ParamId(index as u32),
            });
        let Some(chooser) = waveform else {
            panic!("the default instrument has no discrete parameter to test with");
        };
        session.set_automation_point(chooser, Ticks::ZERO, 0.0);
        session.set_automation_point(chooser, Ticks::from_beats(8.0), 2.0);
        assert_eq!(
            session.automation().lane(chooser).map(|lane| lane.curve),
            Some(AutomationCurve::Hold)
        );
        assert_eq!(
            session.automated_value(chooser, Ticks::from_beats(4.0)),
            Some(0.0),
            "a chooser holds rather than passing through what is between"
        );
    }

    #[test]
    fn a_lane_cannot_be_written_into_thin_air() {
        // A fader's descriptor is synthesised rather than looked up, so it answers for a track id
        // nobody ever created; without an existence check a lane would be written and then
        // silently dropped by the graph builder.
        let mut session = session();
        assert!(!session.set_automation_point(
            ParamTarget::TrackGain(TrackId(9_999)),
            Ticks::ZERO,
            -6.0
        ));
        assert!(session.automation().is_empty());
    }

    #[test]
    fn every_automation_command_is_one_undo_step_and_only_when_it_changed_something() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        session.forget_history();

        session.set_automation_point(fader, Ticks::ZERO, -6.0);
        assert_eq!(undo_depth(&mut session), 1);
        // The same point again is not an edit.
        session.set_automation_point(fader, Ticks::ZERO, -6.0);
        assert_eq!(undo_depth(&mut session), 1);
        // Nor is removing a point that was never there.
        assert!(!session.remove_automation_point(fader, Ticks::from_beats(4.0)));
        assert_eq!(undo_depth(&mut session), 1);

        session.set_automation_point(fader, Ticks::from_beats(4.0), 0.0);
        assert_eq!(session.undo(), Some(Edit::WriteAutomation(fader)));
        assert_eq!(
            session.automation().lane(fader).map(|l| l.points().len()),
            Some(1)
        );
    }

    #[test]
    fn a_plugin_lane_records_the_key_its_parameter_is_saved_under() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let descriptors = session.instrument_descriptors(track);
        let first = descriptors[0].clone();
        let knob = ParamTarget::Instrument {
            track,
            param: first.id,
        };

        assert!(session.set_automation_point(knob, Ticks::ZERO, first.default));
        assert_eq!(
            session.automation().lane(knob).and_then(|lane| lane.key()),
            Some(&*first.key),
            "the same key the parameter's static value is stored under"
        );

        // A fader is addressed by track id, which is nobody's position in a list.
        let fader = ParamTarget::TrackGain(track);
        assert!(session.set_automation_point(fader, Ticks::ZERO, -6.0));
        assert_eq!(
            session.automation().lane(fader).and_then(|lane| lane.key()),
            None
        );
    }

    #[test]
    fn opening_a_document_puts_a_moved_plugin_parameter_back_under_its_lane() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let descriptors = session.instrument_descriptors(track);
        assert!(
            descriptors.len() >= 2,
            "the default instrument needs two parameters for one to move"
        );
        let named = descriptors[1].clone();
        let target = ParamTarget::Instrument {
            track,
            param: named.id,
        };
        assert!(session.set_automation_point(target, Ticks::from_beats(2.0), named.default));

        // The document a save from before the plugin reordered its list would produce: the key
        // still names the parameter, the position no longer does. Built by serialising the real
        // automation and moving the target, because that is the road a file off disk takes.
        let stale = ParamTarget::Instrument {
            track,
            param: descriptors[0].id,
        };
        let mut json = serde_json::to_value(session.automation()).expect("serialises");
        json[0]["target"] = serde_json::to_value(stale).expect("serialises");
        session.project.automation = serde_json::from_value(json).expect("deserialises");
        assert!(
            session.automation().lane(stale).is_some(),
            "this is the document being opened"
        );

        assert!(session.realign_automation(), "the lane had moved");
        let lane = session
            .automation()
            .lane(target)
            .expect("back on the parameter its key names");
        assert_eq!(lane.points().len(), 1);
        assert!(session.automation().lane(stale).is_none());
        assert!(
            session.is_dirty(),
            "a repair worth keeping leaves the document unsaved, as a relocated sample does"
        );
    }

    #[test]
    fn opening_and_copying_a_project_keeps_lanes_for_missing_plugins() {
        use auris_core::{AssetPath, EffectSlot};
        use std::sync::atomic::AtomicBool;

        let scratch = Scratch::new("unavailable-plugin-automation");
        let mut author = session();
        let track = author
            .add_default_instrument_track("External synth")
            .unwrap();
        let built_in = author
            .add_default_instrument_track("Built-in synth")
            .unwrap();
        let missing_file = AssetPath::external(scratch.join("missing.clap"));
        let instrument = author
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_instrument_mut()
            .unwrap();
        instrument.instrument_id = "clap:unavailable.synth".into();
        instrument.file = Some(missing_file.clone());
        instrument
            .instrument_state
            .set_hosted_bytes(b"saved synth patch");
        let slot = author.project.next_effect_slot_id();
        let mut effect = EffectSlot::hosted(slot, "clap:unavailable.effect", missing_file);
        effect.state.set_hosted_bytes(b"saved effect patch");
        author.project.master.effects.push(effect);

        let instrument_lane = ParamTarget::Instrument {
            track,
            param: ParamId(5),
        };
        let master_lane = ParamTarget::Effect {
            track: None,
            slot,
            param: ParamId(7),
        };
        let removed_knob = ParamTarget::Instrument {
            track: built_in,
            param: ParamId(99),
        };
        for (target, key) in [
            (instrument_lane, "cutoff"),
            (master_lane, "mix"),
            (removed_knob, "old-knob"),
        ] {
            author.project.automation.set_point(
                target,
                Some(key.into()),
                AutomationCurve::Linear,
                Ticks::ZERO,
                0.25,
            );
            author.project.automation.set_point(
                target,
                Some(key.into()),
                AutomationCurve::Linear,
                Ticks::from_beats(2.0),
                0.75,
            );
        }
        let source = scratch.join("Original.auris");
        author.save(&source).unwrap();
        let cancelled = AtomicBool::new(false);
        let mut mobile = session();
        let read = mobile
            .begin_open_project(&source)
            .run(&cancelled)
            .unwrap()
            .unwrap();
        mobile.continue_open_project(read).unwrap();
        assert!(mobile.automation().lane(removed_knob).is_none());
        mobile.rename_track(built_in, "Edited on mobile").unwrap();
        mobile.save_in_place().unwrap();
        let copied = mobile
            .begin_save_as(&scratch.join("Round Trip.auris"))
            .unwrap()
            .write_copy(&cancelled)
            .unwrap()
            .unwrap();

        let mut desktop = session();
        desktop.open(&copied.document).unwrap();
        for target in [instrument_lane, master_lane] {
            assert_eq!(
                desktop.automation().lane(target),
                author.automation().lane(target)
            );
        }
        assert_eq!(desktop.project.track(track), author.project.track(track));
        assert_eq!(
            desktop.project.master.effects,
            author.project.master.effects
        );
        assert_eq!(
            desktop.project.track(built_in).unwrap().name,
            "Edited on mobile"
        );
    }

    #[test]
    fn a_drag_across_a_lane_is_one_undo_step() {
        // The mechanism every other drag uses: the transaction is opened by the gesture, so the
        // fifty points a pointer writes on the way collapse into the one it landed on.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        session.set_automation_point(fader, Ticks::ZERO, -6.0);
        session.forget_history();

        session.begin_transaction(Edit::WriteAutomation(fader));
        let mut at = Ticks::ZERO;
        for step in 1..=20 {
            at = session
                .move_automation_point(fader, at, Ticks(step * 48), -6.0 + step as f32 * 0.1)
                .expect("the point is there to move");
        }
        session.end_transaction();
        assert_eq!(undo_depth(&mut session), 1);
    }

    #[test]
    fn deleting_a_track_takes_its_lanes_with_it() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.set_automation_point(ParamTarget::TrackGain(track), Ticks::ZERO, -6.0);
        session.set_automation_point(ParamTarget::MasterGain, Ticks::ZERO, -3.0);
        session.remove_track(track).unwrap();
        assert_eq!(session.automation().len(), 1);
        assert!(session.automation().lane(ParamTarget::MasterGain).is_some());
    }

    #[test]
    fn a_lane_survives_a_save_and_an_open() {
        let scratch = Scratch::new("automation-round-trip");
        let mut session = self::tests::session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let fader = ParamTarget::TrackGain(track);
        session.set_automation_point(fader, Ticks::ZERO, -12.0);
        session.set_automation_point(fader, Ticks::from_beats(8.0), 0.0);
        let report = session.save_as(&scratch.join("Automated.auris")).unwrap();

        let mut reopened = self::tests::session();
        reopened.open(&report.document).unwrap();
        let fader = ParamTarget::TrackGain(reopened.project().tracks[0].id);
        assert_eq!(
            reopened.automated_value(fader, Ticks::from_beats(4.0)),
            Some(-6.0),
            "the curve has to survive the round trip, not just the points"
        );
    }

    #[test]
    fn prism_extra_patch_updates_without_rebuild_and_undoes_cleanly() {
        let mut session = self::tests::session();
        let track = session
            .add_instrument_track("Prism Lead", auris_synth::Prism::ID)
            .unwrap();
        assert!(session.has_synth_telemetry(track));
        session.watch_synth_telemetry(Some(track));
        let before_monitor = Arc::clone(&session.synth_monitors[&track]);

        let custom = auris_synth::PrismPatch {
            lfo_shapes: auris_synth::prism::matrix::default_lfo_shapes(),
            modulations: vec![auris_synth::prism::matrix::ModRoute::new(
                auris_synth::prism::matrix::ModSource::Macro1,
                "filter1_cutoff",
                0.75,
            )],
            fx_order: auris_synth::prism::matrix::default_fx_order(),
            custom_tables: Default::default(),
        };
        let extra = custom.to_extra();
        assert!(session.set_instrument_extra(track, extra.clone()).unwrap());
        assert!(!session.set_instrument_extra(track, extra.clone()).unwrap());
        assert_eq!(session.instrument_extra(track), Some(&extra));
        // Updating Prism's extra patch swaps a RuntimePatch onto the live graph rather than
        // rebuilding it, so the monitor handle remains the exact same instance.
        assert!(Arc::ptr_eq(
            &before_monitor,
            &session.synth_monitors[&track]
        ));

        assert_eq!(session.undo(), Some(Edit::SetPluginState));
        assert_eq!(
            session.instrument_extra(track),
            Some(&serde_json::Value::Null)
        );
        assert_eq!(session.redo(), Some(Edit::SetPluginState));
        assert_eq!(session.instrument_extra(track), Some(&extra));
    }
}
