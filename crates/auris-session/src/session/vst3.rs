//! VST3 instances owned by an editing session.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::asset::AssetPath;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{PluginKind, PluginState, PrepareContext};
use auris_core::project::{EffectSlotId, Project, TrackId};
use auris_engine::{PlacedEffects, PlacedInstruments};
use auris_vst3::{Vst3Error, Vst3Plugin, Vst3PluginInfo};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;
use super::plugin_trust::PluginTrust;
use super::portable_plugin::{self, PortablePluginBindings};

#[derive(Default)]
pub(super) struct Vst3Plugins {
    bundled: BundledVst3,
    portable: Arc<PortablePluginBindings>,
    slots: BTreeMap<EffectSlotId, Vst3Slot>,
    instruments: BTreeMap<TrackId, Vst3Slot>,
    retiring: Vec<Vst3Plugin>,
    render_error: Option<Vst3Error>,
}

type BundledVst3 = BTreeMap<String, (Vst3PluginInfo, PathBuf)>;

struct Vst3Slot {
    file: PathBuf,
    class_id: String,
    plugin: Vst3Plugin,
    needs_state_restore: bool,
    source_revision: u64,
}

struct Request<'a> {
    file: PathBuf,
    bundled: bool,
    class_id: String,
    state: &'a PluginState,
}

impl Vst3Plugins {
    pub(super) fn set_portable_bindings(&mut self, bindings: Arc<PortablePluginBindings>) {
        self.portable = bindings;
    }

    pub(super) fn load_bundled(&mut self, files: &[PathBuf]) {
        for file in files {
            // These paths come from the installed application package, never a project.
            match auris_vst3::plugins_in(file) {
                Ok(classes) => {
                    for class in classes {
                        self.bundled
                            .entry(class.class_id.to_ascii_uppercase())
                            .or_insert_with(|| (class, file.clone()));
                    }
                }
                Err(error) => log::warn!("could not load bundled VST3 {}: {error}", file.display()),
            }
        }
    }

    /// Commits a source that was loaded before the composed document replaced its predecessor.
    pub(super) fn install_composed_instrument(
        &mut self,
        track: TrackId,
        file: PathBuf,
        class_id: String,
        plugin: Vst3Plugin,
    ) {
        if let Some(old) = self.instruments.remove(&track) {
            self.retiring.push(old.plugin);
        }
        self.instruments.insert(
            track,
            Vst3Slot {
                file,
                class_id,
                plugin,
                needs_state_restore: true,
                source_revision: 0,
            },
        );
    }

    pub(super) fn drum_source_revision(&self, track: TrackId) -> Option<u64> {
        Some(self.instruments.get(&track)?.source_revision)
    }

    pub(super) fn detached_instrument(
        &mut self,
        track: TrackId,
        state: &PluginState,
        prepare: &PrepareContext,
    ) -> Result<auris_vst3::Vst3Instrument, SessionError> {
        let slot = self.instruments.get(&track).ok_or_else(|| {
            SessionError::RenderSource("The VST3 instrument is unavailable".into())
        })?;
        let plugin = Vst3Plugin::load(&slot.file, &slot.class_id, prepare)?;
        if let Some(bytes) = state.hosted_bytes() {
            plugin.load_state(&bytes)?;
        }
        let instrument = plugin.offline_instrument()?;
        self.retiring.push(plugin);
        Ok(instrument)
    }

    pub(super) fn snapshot_for_render(&self, project: &mut Project) -> Result<(), SessionError> {
        for track in &mut project.tracks {
            if let Some(instrument) = track.kind.as_instrument_mut()
                && let Some(slot) = self.instruments.get(&track.id)
            {
                instrument
                    .instrument_state
                    .set_hosted_bytes(&slot.plugin.save_state()?);
                for descriptor in slot.plugin.parameters() {
                    if let Some(value) = slot.plugin.value(descriptor.id) {
                        instrument
                            .instrument_state
                            .params
                            .insert(descriptor.key.to_string(), value);
                    }
                }
            }
        }
        for strip in project
            .tracks
            .iter_mut()
            .map(|t| &mut t.mixer)
            .chain([&mut project.master])
        {
            for effect in &mut strip.effects {
                if let Some(slot) = self.slots.get(&effect.id) {
                    effect.state.set_hosted_bytes(&slot.plugin.save_state()?);
                    for descriptor in slot.plugin.parameters() {
                        if let Some(value) = slot.plugin.value(descriptor.id) {
                            effect
                                .state
                                .params
                                .insert(descriptor.key.to_string(), value);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn render_metadata(&self, which: super::PluginWindow) -> Option<serde_json::Value> {
        let plugin = match which {
            super::PluginWindow::Instrument(track) => &self.instruments.get(&track)?.plugin,
            super::PluginWindow::Effect(slot) => &self.slots.get(&slot)?.plugin,
        };
        let info = plugin.info();
        Some(
            serde_json::json!({"format":"vst3","id":info.class_id,"name":info.name,"vendor":info.vendor,"version":info.version}),
        )
    }

    /// Consumes native editor notifications and mirrors their values into the document.
    ///
    /// Parameter values already reached renderers through their atomic snapshots. Opaque preset
    /// and lifecycle changes request a fresh renderer because they cannot be represented by one
    /// normalized value.
    pub(super) fn service(&mut self, project: &mut Project) -> (bool, bool) {
        match self.service_inner(project, false) {
            Ok(result) => result,
            Err(error) => {
                self.remember_render_error(error);
                (false, false)
            }
        }
    }

    pub(super) fn service_for_save(
        &mut self,
        project: &mut Project,
    ) -> Result<(bool, bool), Vst3Error> {
        match self.service_inner(project, true) {
            Ok(result) => Ok(result),
            Err(Vst3Error::StateSync {
                plugin,
                operation,
                detail,
            }) => {
                self.remember_render_error(Vst3Error::StateSync {
                    plugin: plugin.clone(),
                    operation,
                    detail: detail.clone(),
                });
                Err(Vst3Error::StateSync {
                    plugin,
                    operation,
                    detail,
                })
            }
            Err(error) => {
                let detail = error.to_string();
                self.remember_render_error(Vst3Error::StateSync {
                    plugin: "VST3 plugin".into(),
                    operation: "captured for saving",
                    detail: detail.clone(),
                });
                Err(Vst3Error::StateSync {
                    plugin: "VST3 plugin".into(),
                    operation: "captured for saving",
                    detail,
                })
            }
        }
    }

    fn service_inner(
        &mut self,
        project: &mut Project,
        wait_for_editor: bool,
    ) -> Result<(bool, bool), Vst3Error> {
        let mut dirty = false;
        let mut rebuild = false;
        let mut poll_error = None;
        // Native close requests need teardown even after the window reports itself closed.
        // Service every editor before source polling so one plugin's failure cannot strand
        // another plugin's window, and never hold its controller lock during native callbacks.
        for slot in self.slots.values_mut().chain(self.instruments.values_mut()) {
            if let Err(error) = slot.plugin.service_gui()
                && poll_error.is_none()
            {
                poll_error = Some(error);
            }
        }
        for (id, slot) in &mut self.slots {
            let captured = if wait_for_editor {
                let (changes, state) = slot.plugin.take_source_changes_for_save()?;
                Ok((changes, Some(state)))
            } else {
                slot.plugin
                    .take_source_changes()
                    .map(|changes| (changes, None))
            };
            let (changes, captured_state) = match captured {
                Ok(captured) => captured,
                Err(error) => {
                    // A polling failure for one plugin must not discard the dirty/rebuild flags
                    // already produced by another plugin in this pass. The failed source keeps a
                    // full-refresh request and will retry on the next poll.
                    if poll_error.is_none() {
                        poll_error = Some(error);
                    }
                    continue;
                }
            };
            if let Some(failure) = changes.renderer_failure
                && self.render_error.is_none()
            {
                let error = Vst3Error::RendererStopped {
                    plugin: slot.plugin.info().name.clone(),
                    failure,
                };
                log::error!("{error}");
                self.render_error = Some(error);
            }
            if changes.source_changed {
                slot.source_revision = slot.source_revision.wrapping_add(1);
                dirty = true;
            }
            rebuild |= changes.renderer_reload_required;
            for (param, value) in changes.values {
                let Some(descriptor) = slot.plugin.parameters().get(param.index()) else {
                    continue;
                };
                for strip in std::iter::once(&mut project.master)
                    .chain(project.tracks.iter_mut().map(|track| &mut track.mixer))
                {
                    if let Some(effect) = strip.effects.iter_mut().find(|effect| effect.id == *id) {
                        effect
                            .state
                            .params
                            .insert(descriptor.key.to_string(), value);
                        break;
                    }
                }
            }
            if let Some(bytes) = captured_state {
                for strip in std::iter::once(&mut project.master)
                    .chain(project.tracks.iter_mut().map(|track| &mut track.mixer))
                {
                    if let Some(effect) = strip.effects.iter_mut().find(|effect| effect.id == *id) {
                        effect.state.set_hosted_bytes(&bytes);
                        break;
                    }
                }
            }
        }
        for (track, slot) in &mut self.instruments {
            let captured = if wait_for_editor {
                let (changes, state) = slot.plugin.take_source_changes_for_save()?;
                Ok((changes, Some(state)))
            } else {
                slot.plugin
                    .take_source_changes()
                    .map(|changes| (changes, None))
            };
            let (changes, captured_state) = match captured {
                Ok(captured) => captured,
                Err(error) => {
                    if poll_error.is_none() {
                        poll_error = Some(error);
                    }
                    continue;
                }
            };
            if let Some(failure) = changes.renderer_failure
                && self.render_error.is_none()
            {
                let error = Vst3Error::RendererStopped {
                    plugin: slot.plugin.info().name.clone(),
                    failure,
                };
                log::error!("{error}");
                self.render_error = Some(error);
            }
            if changes.source_changed {
                slot.source_revision = slot.source_revision.wrapping_add(1);
                dirty = true;
            }
            rebuild |= changes.renderer_reload_required;
            let Some(state) = project
                .track_mut(*track)
                .and_then(|track| track.kind.as_instrument_mut())
                .map(|instrument| &mut instrument.instrument_state)
            else {
                continue;
            };
            if let Some(bytes) = captured_state {
                state.set_hosted_bytes(&bytes);
            }
            for (param, value) in changes.values {
                let Some(descriptor) = slot.plugin.parameters().get(param.index()) else {
                    continue;
                };
                state.params.insert(descriptor.key.to_string(), value);
            }
        }
        self.sweep();
        if let Some(error) = poll_error {
            self.remember_render_error(error);
        }
        Ok((dirty, rebuild))
    }

    pub(super) fn take_render_error(&mut self) -> Option<Vst3Error> {
        self.render_error.take()
    }

    fn remember_render_error(&mut self, error: Vst3Error) {
        log::error!("{error}");
        if self.render_error.is_none() {
            self.render_error = Some(error);
        }
    }

    pub(super) fn set_effect_param(
        &mut self,
        slot: EffectSlotId,
        param: ParamId,
        value: f32,
    ) -> Result<bool, auris_vst3::Vst3Error> {
        let Some(slot) = self.slots.get(&slot) else {
            return Ok(false);
        };
        let name = slot.plugin.info().name.clone();
        match slot.plugin.set_param(param, value) {
            Ok(()) => Ok(true),
            Err(source) => Err(self.remember_state_error(name, "updated", source)),
        }
    }

    pub(super) fn set_instrument_param(
        &mut self,
        track: TrackId,
        param: ParamId,
        value: f32,
    ) -> Result<bool, auris_vst3::Vst3Error> {
        let Some(slot) = self.instruments.get(&track) else {
            return Ok(false);
        };
        let name = slot.plugin.info().name.clone();
        match slot.plugin.set_param(param, value) {
            Ok(()) => Ok(true),
            Err(source) => Err(self.remember_state_error(name, "updated", source)),
        }
    }

    /// Captures both opaque state and current parameter values for a hosted VST3 plugin.
    pub(super) fn sound_state(
        &self,
        which: super::PluginWindow,
        saved: &PluginState,
    ) -> Result<PluginState, SessionError> {
        let plugin = match which {
            super::PluginWindow::Instrument(track) => {
                self.instruments.get(&track).map(|slot| &slot.plugin)
            }
            super::PluginWindow::Effect(slot) => self.slots.get(&slot).map(|slot| &slot.plugin),
        }
        .ok_or_else(|| SessionError::SoundPreset("the VST3 plugin is unavailable".into()))?;
        let mut state = saved.clone();
        state.set_hosted_bytes(&plugin.save_state()?);
        for descriptor in plugin.parameters() {
            let value = plugin.value(descriptor.id).ok_or_else(|| {
                SessionError::SoundPreset("the VST3 plugin could not snapshot a parameter".into())
            })?;
            state.params.insert(descriptor.key.to_string(), value);
        }
        Ok(state)
    }

    /// The opaque state a track's hosted VST3 instrument is currently carrying.
    pub(super) fn save_instrument_state(
        &self,
        track: TrackId,
    ) -> Result<Option<Vec<u8>>, Vst3Error> {
        let Some(slot) = self.instruments.get(&track) else {
            return Ok(None);
        };
        slot.plugin.save_state().map(Some)
    }

    /// Loads opaque state into a track's hosted VST3 control instance.
    ///
    /// Callers must rebuild the render graph afterwards so independent VST3 render instances
    /// pick up the new opaque state. `Ok(false)` means there is no instance to load it into.
    pub(super) fn load_instrument_state(
        &mut self,
        track: TrackId,
        bytes: &[u8],
    ) -> Result<bool, Vst3Error> {
        let Some(slot) = self.instruments.get_mut(&track) else {
            return Ok(false);
        };
        slot.plugin.load_state(bytes)?;
        slot.needs_state_restore = false;
        slot.source_revision = slot.source_revision.wrapping_add(1);
        Ok(true)
    }

    /// Snapshots the actual instrument for an independent measurement worker.
    pub(super) fn drum_probe_state(
        &self,
        track: TrackId,
        saved: &PluginState,
    ) -> Result<PluginState, SessionError> {
        let plugin = &self
            .instruments
            .get(&track)
            .ok_or_else(|| SessionError::DrumAnalysis("the VST3 instrument is unavailable".into()))?
            .plugin;
        let mut state = saved.clone();
        state.set_hosted_bytes(&plugin.save_state()?);
        for descriptor in plugin.parameters() {
            let value = plugin.value(descriptor.id).ok_or_else(|| {
                SessionError::DrumAnalysis(
                    "the VST3 instrument could not snapshot a parameter".into(),
                )
            })?;
            state.params.insert(descriptor.key.to_string(), value);
        }
        Ok(state)
    }

    /// Retires one instrument so the next graph restores the document's opaque patch.
    pub(super) fn forget_instrument(&mut self, track: TrackId) {
        if let Some(slot) = self.instruments.remove(&track) {
            self.retiring.push(slot.plugin);
        }
        self.sweep();
    }

    pub(super) fn clear(&mut self) {
        self.render_error = None;
        self.retiring.extend(
            std::mem::take(&mut self.slots)
                .into_values()
                .map(|slot| slot.plugin),
        );
        self.retiring.extend(
            std::mem::take(&mut self.instruments)
                .into_values()
                .map(|slot| slot.plugin),
        );
        self.sweep();
    }

    pub(super) fn sweep(&mut self) {
        self.retiring.retain(|plugin| !plugin.is_idle());
    }

    pub(super) fn place(
        &mut self,
        project: &Project,
        prepare: &PrepareContext,
        trust: &mut PluginTrust,
        offline: bool,
    ) -> PlacedEffects {
        self.sweep();
        let wanted = effect_requests(project, &self.bundled, &self.portable);
        retire_missing(&mut self.slots, &wanted, &mut self.retiring);
        let mut placed = PlacedEffects::new();
        for (id, request) in wanted {
            let rendered = {
                let slot = match fit(
                    &mut self.slots,
                    id,
                    &request,
                    prepare,
                    &mut self.retiring,
                    trust,
                ) {
                    Ok(Some(slot)) => slot,
                    Ok(None) => continue,
                    Err(error) => {
                        self.remember_render_error(error);
                        continue;
                    }
                };
                restore(slot, request.state).and_then(|()| {
                    if offline {
                        slot.plugin.offline_effect()
                    } else {
                        slot.plugin.effect()
                    }
                })
            };
            match rendered {
                Ok(effect) => {
                    placed.insert(id, Box::new(effect));
                }
                Err(error) => self.remember_render_error(error),
            }
        }
        placed
    }

    pub(super) fn place_instruments(
        &mut self,
        project: &Project,
        prepare: &PrepareContext,
        trust: &mut PluginTrust,
        offline: bool,
    ) -> PlacedInstruments {
        self.sweep();
        let wanted = instrument_requests(project, &self.bundled, &self.portable);
        retire_missing(&mut self.instruments, &wanted, &mut self.retiring);
        let mut placed = PlacedInstruments::new();
        for (track, request) in wanted {
            let slot = match fit(
                &mut self.instruments,
                track,
                &request,
                prepare,
                &mut self.retiring,
                trust,
            ) {
                Ok(Some(slot)) => slot,
                Ok(None) => continue,
                Err(error) => {
                    self.remember_render_error(error);
                    continue;
                }
            };
            let rendered = restore(slot, request.state).and_then(|()| {
                if offline {
                    slot.plugin.offline_instrument()
                } else {
                    slot.plugin.instrument()
                }
            });
            match rendered {
                Ok(instrument) => {
                    placed.insert(track, Box::new(instrument));
                }
                Err(error) => self.remember_render_error(error),
            }
        }
        placed
    }

    pub(super) fn parameters(&self, slot: EffectSlotId) -> Option<&[ParamDescriptor]> {
        Some(self.slots.get(&slot)?.plugin.parameters())
    }

    /// Whether a track's VST3 instrument hears MIDI controller `number`, or `None` when there
    /// is no instance to ask.
    pub(super) fn instrument_maps_controller(&self, track: TrackId, number: u8) -> Option<bool> {
        Some(self.instruments.get(&track)?.plugin.maps_controller(number))
    }

    pub(super) fn instrument_parameters(&self, track: TrackId) -> Option<&[ParamDescriptor]> {
        Some(self.instruments.get(&track)?.plugin.parameters())
    }

    pub(super) fn name(&self, slot: EffectSlotId) -> Option<&str> {
        Some(&self.slots.get(&slot)?.plugin.info().name)
    }

    pub(super) fn instrument_name(&self, track: TrackId) -> Option<&str> {
        Some(&self.instruments.get(&track)?.plugin.info().name)
    }

    pub(super) fn wants_sidechain(&self, slot: EffectSlotId) -> bool {
        self.slots
            .get(&slot)
            .is_some_and(|slot| slot.plugin.wants_sidechain())
    }

    pub(super) fn value_effect(&self, slot: EffectSlotId, id: ParamId) -> Option<f32> {
        self.slots.get(&slot)?.plugin.value(id)
    }

    pub(super) fn value_instrument(&self, track: TrackId, id: ParamId) -> Option<f32> {
        self.instruments.get(&track)?.plugin.value(id)
    }

    fn remember_state_error(
        &mut self,
        plugin: String,
        operation: &'static str,
        source: Vst3Error,
    ) -> Vst3Error {
        let detail = source.to_string();
        self.remember_render_error(Vst3Error::StateSync {
            plugin: plugin.clone(),
            operation,
            detail: detail.clone(),
        });
        Vst3Error::StateSync {
            plugin,
            operation,
            detail,
        }
    }

    pub(super) fn has_effect_window(&self, slot: EffectSlotId) -> bool {
        self.slots
            .get(&slot)
            .is_some_and(|slot| slot.plugin.has_gui())
    }

    pub(super) fn has_instrument_window(&self, track: TrackId) -> bool {
        self.instruments
            .get(&track)
            .is_some_and(|slot| slot.plugin.has_gui())
    }

    pub(super) fn effect_window_is_open(&self, slot: EffectSlotId) -> bool {
        self.slots
            .get(&slot)
            .is_some_and(|slot| slot.plugin.gui_is_open())
    }

    pub(super) fn instrument_window_is_open(&self, track: TrackId) -> bool {
        self.instruments
            .get(&track)
            .is_some_and(|slot| slot.plugin.gui_is_open())
    }

    pub(super) fn set_effect_window_open(
        &mut self,
        slot: EffectSlotId,
        open: bool,
    ) -> Result<bool, auris_vst3::Vst3Error> {
        let Some(slot) = self.slots.get_mut(&slot) else {
            return Ok(false);
        };
        slot.plugin.set_gui_open(open)?;
        Ok(true)
    }

    pub(super) fn set_instrument_window_open(
        &mut self,
        track: TrackId,
        open: bool,
    ) -> Result<bool, auris_vst3::Vst3Error> {
        let Some(slot) = self.instruments.get_mut(&track) else {
            return Ok(false);
        };
        slot.plugin.set_gui_open(open)?;
        Ok(true)
    }
}

/// The slot for `key`, loading its plugin when the slot is new or names another plugin.
///
/// `Ok(None)` when the file lies outside every plugin folder: loading a VST3 runs its code, and a
/// project is data anybody can send. See [`super::plugin_trust`].
fn fit<'a, K: Ord + Copy>(
    slots: &'a mut BTreeMap<K, Vst3Slot>,
    key: K,
    request: &Request<'_>,
    prepare: &PrepareContext,
    retiring: &mut Vec<Vst3Plugin>,
    trust: &mut PluginTrust,
) -> Result<Option<&'a mut Vst3Slot>, Vst3Error> {
    let replace = slots
        .get(&key)
        .is_some_and(|slot| slot.file != request.file || slot.class_id != request.class_id);
    if replace && let Some(old) = slots.remove(&key) {
        retiring.push(old.plugin);
    }
    if let std::collections::btree_map::Entry::Vacant(entry) = slots.entry(key) {
        if !request.bundled && !trust.allows(&request.file) {
            log::warn!(
                "`{}` is outside every plugin folder; not loading it",
                request.file.display()
            );
            trust.block(&request.file);
            return Ok(None);
        }
        match Vst3Plugin::load(&request.file, &request.class_id, prepare) {
            Ok(plugin) => {
                entry.insert(Vst3Slot {
                    file: request.file.clone(),
                    class_id: request.class_id.clone(),
                    plugin,
                    needs_state_restore: true,
                    source_revision: 0,
                });
            }
            Err(error) => {
                return Err(error);
            }
        }
    }
    slots
        .get_mut(&key)
        .map(Some)
        .ok_or_else(|| Vst3Error::UnknownPlugin(request.class_id.clone()))
}

fn restore(slot: &mut Vst3Slot, state: &PluginState) -> Result<(), Vst3Error> {
    if slot.needs_state_restore {
        if let Some(bytes) = state.hosted_bytes() {
            slot.plugin.load_state(&bytes)?;
        }
        slot.needs_state_restore = false;
    }
    for descriptor in slot.plugin.parameters() {
        if let Some(value) = state.params.get(descriptor.key.as_ref()) {
            slot.plugin.set_param(descriptor.id, *value)?;
        }
    }
    Ok(())
}

fn retire_missing<K: Ord + Copy>(
    slots: &mut BTreeMap<K, Vst3Slot>,
    wanted: &BTreeMap<K, Request<'_>>,
    retiring: &mut Vec<Vst3Plugin>,
) {
    let leaving: Vec<K> = slots
        .keys()
        .filter(|key| !wanted.contains_key(key))
        .copied()
        .collect();
    for key in leaving {
        if let Some(slot) = slots.remove(&key) {
            retiring.push(slot.plugin);
        }
    }
}

fn plugin_request<'a>(
    stored: &AssetPath,
    id: &str,
    kind: PluginKind,
    state: &'a PluginState,
    bundled: &BundledVst3,
    portable: &PortablePluginBindings,
) -> Option<Request<'a>> {
    let class_id = id.strip_prefix(auris_vst3::ID_PREFIX)?;
    if let Some((class, file)) = bundled.get(&class_id.to_ascii_uppercase())
        && class.kind == kind
    {
        return Some(Request {
            file: file.clone(),
            bundled: true,
            class_id: class.class_id.clone(),
            state,
        });
    }
    Some(Request {
        file: portable_plugin::requested_file(
            portable,
            stored,
            crate::PluginFormat::Vst3,
            class_id,
            kind,
        )?,
        bundled: false,
        class_id: class_id.to_string(),
        state,
    })
}

fn effect_requests<'a>(
    project: &'a Project,
    bundled: &BundledVst3,
    portable: &PortablePluginBindings,
) -> BTreeMap<EffectSlotId, Request<'a>> {
    std::iter::once(&project.master)
        .chain(project.tracks.iter().map(|track| &track.mixer))
        .flat_map(|strip| &strip.effects)
        .filter_map(|slot| {
            Some((
                slot.id,
                plugin_request(
                    slot.file.as_ref()?,
                    &slot.effect_id,
                    PluginKind::Effect,
                    &slot.state,
                    bundled,
                    portable,
                )?,
            ))
        })
        .collect()
}

fn instrument_requests<'a>(
    project: &'a Project,
    bundled: &BundledVst3,
    portable: &PortablePluginBindings,
) -> BTreeMap<TrackId, Request<'a>> {
    project
        .tracks
        .iter()
        .filter_map(|track| {
            let instrument = track.kind.as_instrument()?;
            Some((
                track.id,
                plugin_request(
                    instrument.file.as_ref()?,
                    &instrument.instrument_id,
                    PluginKind::Instrument,
                    &instrument.instrument_state,
                    bundled,
                    portable,
                )?,
            ))
        })
        .collect()
}

impl Session {
    /// Lists the VST3 audio classes supplied by the installed application package.
    pub fn bundled_vst3_plugins(&self) -> impl Iterator<Item = &Vst3PluginInfo> {
        self.vst3.bundled.values().map(|(class, _)| class)
    }

    /// Adds a VST3 effect supplied by the application package to a track or the master.
    pub fn add_bundled_vst3_effect(
        &mut self,
        track: Option<TrackId>,
        id: &str,
    ) -> Result<EffectSlotId, SessionError> {
        let (id, file) = self.bundled_vst3_source(id, PluginKind::Effect)?;
        self.add_vst3_effect_source(track, id, &file)
    }

    /// Changes a track's instrument to a VST3 audio class supplied by the application package.
    pub fn set_bundled_vst3_instrument(
        &mut self,
        track: TrackId,
        id: &str,
    ) -> Result<(), SessionError> {
        let (id, file) = self.bundled_vst3_source(id, PluginKind::Instrument)?;
        self.set_vst3_instrument_source(track, id, &file)
    }

    fn bundled_vst3_source(
        &self,
        id: &str,
        kind: PluginKind,
    ) -> Result<(String, PathBuf), SessionError> {
        let class_id = id.strip_prefix(auris_vst3::ID_PREFIX).unwrap_or(id);
        self.vst3
            .bundled
            .get(&class_id.to_ascii_uppercase())
            .filter(|(class, _)| class.kind == kind)
            .map(|(class, file)| (class.auris_id(), file.clone()))
            .ok_or_else(|| SessionError::UnknownPlugin(id.to_string()))
    }

    /// Takes a pending failure from an independently owned live VST3 renderer.
    ///
    /// The renderer stays stopped so it cannot replay a partial MIDI/automation batch. This is
    /// a one-shot notification for frontends; changing the graph creates a fresh instance.
    pub fn take_vst3_render_error(&mut self) -> Option<auris_vst3::Vst3Error> {
        self.vst3.take_render_error()
    }

    /// Every installed `.vst3` bundle in standard and user-selected plugin paths.
    pub fn installed_vst3_files(&self, extra: &[PathBuf]) -> Vec<PathBuf> {
        let (found, truncated) = super::plugin_discovery::scan_vst3_files(extra);
        if truncated {
            log::warn!(
                "VST3 discovery reached its safety limit; narrow the configured plugin paths"
            );
        }
        found
    }

    /// Inspects one VST3 bundle and lists its audio classes.
    pub fn vst3_plugins_in(&mut self, file: &Path) -> Result<Vec<Vst3PluginInfo>, SessionError> {
        Ok(auris_vst3::plugins_in(file)?)
    }

    /// Adds a VST3 effect to a track chain or the master bus.
    pub fn add_vst3_effect(
        &mut self,
        track: Option<TrackId>,
        file: &Path,
        class_id: &str,
    ) -> Result<EffectSlotId, SessionError> {
        if let Some(track) = track {
            self.require_track(track)?;
        }
        let known = self
            .vst3_plugins_in(file)?
            .into_iter()
            .find(|info| info.class_id == class_id)
            .ok_or_else(|| SessionError::UnknownPlugin(class_id.to_string()))?;
        self.add_vst3_effect_source(track, known.auris_id(), file)
    }

    fn add_vst3_effect_source(
        &mut self,
        track: Option<TrackId>,
        id: String,
        file: &Path,
    ) -> Result<EffectSlotId, SessionError> {
        if let Some(track) = track {
            self.require_track(track)?;
        }
        self.record(Edit::AddEffect);
        let slot = self
            .project
            .add_hosted_effect(track, id, AssetPath::external(file))
            .ok_or_else(|| SessionError::UnknownTrack(track.map_or(0, |track| track.0)))?;
        self.invalidate_graph();
        Ok(slot)
    }

    /// Replaces a track's instrument with a VST3 instrument class.
    pub fn set_vst3_instrument(
        &mut self,
        track: TrackId,
        file: &Path,
        class_id: &str,
    ) -> Result<(), SessionError> {
        self.require_track(track)?;
        let known = self
            .vst3_plugins_in(file)?
            .into_iter()
            .find(|info| info.class_id == class_id)
            .ok_or_else(|| SessionError::UnknownPlugin(class_id.to_string()))?;
        self.set_vst3_instrument_source(track, known.auris_id(), file)
    }

    fn set_vst3_instrument_source(
        &mut self,
        track: TrackId,
        id: String,
        file: &Path,
    ) -> Result<(), SessionError> {
        self.require_track(track)?;
        self.record(Edit::ChangeInstrument);
        if !self
            .project
            .set_hosted_instrument(track, id, AssetPath::external(file))
        {
            return Err(SessionError::UnknownTrack(track.0));
        }
        self.invalidate_graph();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::AssetPath;

    #[test]
    fn packaged_vst3_uses_the_class_and_kind_without_rewriting_the_document() {
        let class_id = "6E33225254224A00AA69301AF318797D";
        let id = format!("{}{class_id}", auris_vst3::ID_PREFIX);
        let pc = AssetPath::external(r"\\original-computer\plugins\Gain.vst3");
        let file = PathBuf::from("/installed/libauris_vst3_gain.so");
        let info = Vst3PluginInfo {
            class_id: class_id.to_owned(),
            name: "Gain".into(),
            vendor: String::new(),
            version: String::new(),
            kind: PluginKind::Effect,
            category: auris_core::plugin::PluginCategory::Other,
            has_gui: false,
        };
        let mut bundled = BundledVst3::new();
        bundled.insert(class_id.to_owned(), (info, file.clone()));
        let mut project = Project::new("Shared plugin", 48_000.0);
        let slot = project.add_hosted_effect(None, &id, pc.clone()).unwrap();
        let track = project.add_instrument_track("Wrong kind", &id);
        assert!(project.set_hosted_instrument(track, &id, pc.clone()));

        let portable = PortablePluginBindings::new();
        let effects = effect_requests(&project, &bundled, &portable);
        assert_eq!(effects[&slot].file, file);
        assert!(effects[&slot].bundled);
        assert!(instrument_requests(&project, &bundled, &portable).is_empty());
        assert_eq!(project.master.effects[0].file.as_ref(), Some(&pc));
    }

    #[test]
    fn same_named_plugin_files_keep_their_format_and_identity_after_save_and_load() {
        let scratch = tempfile::tempdir().unwrap();
        let clap_path = scratch.path().join("Twin.clap");
        let vst3_path = scratch.path().join("Twin.vst3");
        let clap_id = format!("{}00000000000000000000000000000001", auris_clap::ID_PREFIX);
        let vst3_id = format!("{}00000000000000000000000000000001", auris_vst3::ID_PREFIX);
        let mut project = Project::new("Same names", 48_000.0);
        let clap_track = project.add_instrument_track("Twin", &clap_id);
        let vst3_track = project.add_instrument_track("Twin", &vst3_id);
        project.set_hosted_instrument(clap_track, &clap_id, AssetPath::external(&clap_path));
        project.set_hosted_instrument(vst3_track, &vst3_id, AssetPath::external(&vst3_path));
        let clap_effect = project
            .add_hosted_effect(None, &clap_id, AssetPath::external(&clap_path))
            .unwrap();
        let vst3_effect = project
            .add_hosted_effect(None, &vst3_id, AssetPath::external(&vst3_path))
            .unwrap();

        let path = scratch.path().join("Song.auris");
        auris_io::save_project(&path, &mut project).unwrap();
        let loaded = auris_io::load_project(&path).unwrap();
        for (track, id, file, format) in [
            (clap_track, &clap_id, &clap_path, crate::PluginFormat::Clap),
            (vst3_track, &vst3_id, &vst3_path, crate::PluginFormat::Vst3),
        ] {
            let instrument = loaded.track(track).unwrap().kind.as_instrument().unwrap();
            assert_eq!(&instrument.instrument_id, id);
            assert_eq!(instrument.file, Some(AssetPath::external(file)));
            assert_eq!(crate::PluginFormat::from_plugin_id(id), Some(format));
        }
        // The VST3 host must never claim the identically named CLAP instrument or insert.
        let bundled = BundledVst3::new();
        let portable = PortablePluginBindings::new();
        let instruments = instrument_requests(&loaded, &bundled, &portable);
        assert_eq!(instruments.len(), 1);
        assert_eq!(instruments[&vst3_track].file, vst3_path);
        assert!(!instruments.contains_key(&clap_track));
        let effects = effect_requests(&loaded, &bundled, &portable);
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[&vst3_effect].file, vst3_path);
        assert!(!effects.contains_key(&clap_effect));
        let clap_slot = loaded
            .master
            .effects
            .iter()
            .find(|slot| slot.id == clap_effect)
            .unwrap();
        assert_eq!(clap_slot.effect_id, clap_id);
        assert_eq!(clap_slot.file, Some(AssetPath::external(clap_path)));
    }

    #[test]
    fn a_network_plugin_named_by_a_document_is_not_loaded_automatically() {
        let mut project = Project::new("VST3", 48_000.0);
        let slot = project
            .add_hosted_effect(
                None,
                format!("{}class", auris_vst3::ID_PREFIX),
                AssetPath::external(r"\\server\share\test.vst3"),
            )
            .unwrap();

        assert!(
            !effect_requests(
                &project,
                &BundledVst3::new(),
                &PortablePluginBindings::new()
            )
            .contains_key(&slot)
        );
    }
}
