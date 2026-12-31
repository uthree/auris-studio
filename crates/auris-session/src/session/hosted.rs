//! Third-party CLAP plugins, and the awkward fact that a graph is rebuilt more often than a
//! plugin should be.
//!
//! # Why a slot owns two instances
//!
//! Everything else in a render graph is thrown away and built again on every structural edit —
//! add a track, change a solo, move a clip — because building a biquad costs nothing. A hosted
//! plugin is not like that. Surge XT reads its own data folder, publishes seven hundred and
//! seventy-five parameters and carries fifty kilobytes of patch; instantiating one per edit would
//! be felt.
//!
//! It cannot simply be kept, either. The graph *owns* its effects, and the graph the engine is
//! rendering does not come back until the audio thread has swapped it out and handed it down the
//! return channel — some time after the replacement has to exist. So at the moment a new graph is
//! built, the old effect is still out, and a CLAP plugin will not activate twice.
//!
//! Hence the pair. A slot keeps the instance whose effect is in the live graph and, once that
//! effect comes home, keeps *it* as the spare for next time. A burst of edits alternates between
//! two instances; a quiet session settles back to one. What is never paid is the cost of reading
//! the plugin off disk again.
//!
//! # What travels between them
//!
//! On a handover the outgoing instance is asked for its state and the incoming one is given it,
//! so anything the plugin changed about itself — a preset loaded from its own interface, a knob
//! turned there — survives. The document's parameter map is then applied on top, because that is
//! the half the user automated and it must win.
//!
//! # And what happens to the window
//!
//! A plugin's own window belongs to an *instance*; wanting it open is a fact about the *slot*. So
//! the slot keeps the wish and puts the window wherever the answer currently is — on the instance
//! [`HostedSlot::plugin_mut`] returns, and on no other. Two views of one slot that disagree, a
//! window drawn by one instance beside a parameter panel reading another, is the thing this
//! prevents; a window that moves on the rare rebuild which really does swap instances is what it
//! costs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_clap::{
    ClapEffect, ClapError, ClapInstrument, ClapLibrary, ClapPlugin, ClapPluginInfo, RawWindowHandle,
};
use auris_core::asset::AssetPath;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{Effect, Parameterized, PluginKind, PluginState, PrepareContext};
use auris_core::project::{EffectSlotId, Project, TrackId};
use auris_engine::{PlacedEffects, PlacedInstruments};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;
use super::plugin_trust::PluginTrust;
use super::portable_plugin::{self, PortablePluginBindings};

/// Every hosted plugin this session has, and the files they came from.
#[derive(Default)]
pub(super) struct HostedPlugins {
    /// One entry per `.clap` file, however many slots use it. Loading the same file twice would
    /// be two copies of the plugin's code in the process.
    libraries: BTreeMap<PathBuf, ClapLibrary>,
    /// Plugins supplied by the application package, indexed by their portable CLAP id.
    bundled: BTreeMap<String, (ClapPluginInfo, PathBuf)>,
    /// Local counterparts for Android-packaged libraries referenced by the current project.
    portable: Arc<PortablePluginBindings>,
    slots: BTreeMap<EffectSlotId, HostedSlot>,
    /// A track holds at most one instrument, so these are keyed by the track rather than by a
    /// slot of their own. Everything else about them is the same problem with the same answer.
    instruments: BTreeMap<TrackId, HostedSlot>,
    /// The window every plugin window is told to float above.
    ///
    /// Given by the frontend once, because a plugin window that has to be moved between instances
    /// needs it again at a moment nobody is asking for anything. The session cannot check that it
    /// is still a window; what makes it safe is that it names the application's own, which outlives
    /// the session — and dropping the session closes every plugin window before it goes.
    parent: Option<RawWindowHandle>,
    /// Instances let go of while their rendering halves were still out.
    ///
    /// Dropping a [`ClapPlugin`] whose effect is still in a graph does not free it — clack's
    /// `PluginInstance::Drop` deliberately *leaks* rather than hand ownership to the audio
    /// thread — so a slot on its way out parks its instances here instead, and
    /// [`Self::sweep_retired`] drops each one once its effect has come home down the engine's
    /// return channel and been dropped there.
    retiring: Vec<ClapPlugin>,
}

/// Which hosted plugin's own window is meant.
///
/// The two live in different maps, because a track holds at most one instrument and a chain holds
/// any number of effects. To everything about windows they are the same thing, so this is what a
/// frontend passes rather than picking between two near-identical methods.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluginWindow {
    /// The window of a plugin in an effect chain.
    Effect(EffectSlotId),
    /// The window of the plugin that plays a track.
    Instrument(TrackId),
}

/// One place in the project filled by a hosted plugin.
struct HostedSlot {
    file: PathBuf,
    clap_id: String,
    /// The instance whose rendering half is in the graph the engine holds.
    live: Option<ClapPlugin>,
    /// An instance with nothing out, ready to be activated for the next graph.
    spare: Option<ClapPlugin>,
    /// Whether the user wants this plugin's own window on screen.
    ///
    /// A wish about the slot, held here rather than read off an instance, because the instance a
    /// window is drawn by can change under it and the wish must not.
    editor: bool,
    /// Whether the plugin declared a port for a key, as its last activation reported.
    ///
    /// Recorded when the effect is built rather than asked for on demand, because asking a
    /// `ClapPlugin` about its ports is `&mut` — it reads them back off the plugin — and a
    /// frontend deciding whether to draw a source picker is not.
    sidechain: bool,
    /// What the plugin last said its parameters were, by [`ParamId`].
    ///
    /// Read from the plugin rather than from the document, because for a hosted plugin the
    /// document knows only what Auris itself has written: a patch loaded inside the plugin, or a
    /// knob turned in its own window, happens somewhere the session never sees. Cached rather than
    /// asked at the moment of drawing because asking is `&mut` — the plugin may compute a value —
    /// and drawing is not.
    values: Vec<Option<f32>>,
    /// Native editor/state changes observed without serializing the plugin.
    source_revision: u64,
}

impl HostedPlugins {
    pub(super) fn bundled_instruments(&self) -> impl Iterator<Item = &(ClapPluginInfo, PathBuf)> {
        self.bundled
            .values()
            .filter(|(info, _)| info.kind == auris_core::plugin::PluginKind::Instrument)
    }

    fn bundled_file(&self, id: &str) -> Option<PathBuf> {
        self.bundled.get(id).map(|(_, file)| file.clone())
    }

    pub(super) fn set_portable_bindings(&mut self, bindings: Arc<PortablePluginBindings>) {
        self.portable = bindings;
    }

    fn resolve_file(&self, stored: &AssetPath, id: &str, kind: PluginKind) -> Option<PathBuf> {
        if let Some(file) = self.bundled_file(id) {
            return Some(file);
        }
        portable_plugin::requested_file(&self.portable, stored, crate::PluginFormat::Clap, id, kind)
    }

    pub(super) fn load_bundled(&mut self, files: &[PathBuf]) {
        for file in files {
            // SAFETY: the frontend supplies these trusted paths from its installation or its
            // library of explicitly imported plugins. Projects cannot contribute paths here.
            match unsafe { self.catalog(file) } {
                Ok(plugins) => {
                    for info in plugins {
                        self.bundled
                            .entry(info.clap_id.clone())
                            .or_insert_with(|| (info, file.clone()));
                    }
                }
                Err(error) => log::warn!("could not load bundled CLAP {}: {error}", file.display()),
            }
        }
    }

    /// Prepares a user-selected source without changing any live slot or its state.
    pub(super) fn prepare_composed_instrument(
        &mut self,
        file: &Path,
        clap_id: &str,
        prepare: &PrepareContext,
    ) -> Result<ClapPlugin, ClapError> {
        // SAFETY: the caller is composing with a source explicitly selected by the user.
        unsafe { self.catalog(file) }?;
        let library = &self.libraries[file];
        let mut plugin = library.instantiate(clap_id)?;
        let instrument = plugin.activate_instrument(prepare)?;
        plugin.deactivate_instrument(instrument);
        Ok(plugin)
    }

    /// Commits an already-validated source; old graph owners retire through the normal path.
    pub(super) fn install_composed_instrument(
        &mut self,
        track: TrackId,
        file: PathBuf,
        clap_id: String,
        plugin: ClapPlugin,
    ) {
        if let Some(old) = self.instruments.remove(&track) {
            old.retire_into(&mut self.retiring);
        }
        self.instruments.insert(
            track,
            HostedSlot {
                file,
                clap_id,
                live: None,
                spare: Some(plugin),
                editor: false,
                sidechain: false,
                values: Vec::new(),
                source_revision: 0,
            },
        );
    }

    pub(super) fn drum_source_revision(&self, track: TrackId) -> Option<u64> {
        let slot = self.instruments.get(&track)?;
        slot.plugin()?;
        Some(slot.source_revision)
    }

    pub(super) fn detached_instrument(
        &mut self,
        track: TrackId,
        state: &PluginState,
        prepare: &PrepareContext,
    ) -> Result<ClapInstrument, SessionError> {
        let slot = self.instruments.get(&track).ok_or_else(|| {
            SessionError::RenderSource("The CLAP instrument is unavailable".into())
        })?;
        let library = self.libraries.get(&slot.file).ok_or_else(|| {
            SessionError::RenderSource("The CLAP instrument library is unavailable".into())
        })?;
        let mut plugin = library.instantiate(&slot.clap_id)?;
        if let Some(bytes) = state.hosted_bytes() {
            plugin.load_state(&bytes)?;
        }
        let instrument = plugin.activate_instrument(prepare)?;
        // The renderer owns only the audio half. Keep the independent main-thread
        // half until the render drops its instrument, without replacing the live slot.
        self.retiring.push(plugin);
        Ok(instrument)
    }

    /// Snapshots the actual instrument for an independent measurement worker.
    pub(super) fn drum_probe_state(
        &mut self,
        track: TrackId,
        saved: &PluginState,
    ) -> Result<PluginState, SessionError> {
        let plugin = self
            .instruments
            .get_mut(&track)
            .and_then(HostedSlot::plugin_mut)
            .ok_or_else(|| {
                SessionError::DrumAnalysis("the CLAP instrument is unavailable".into())
            })?;
        let mut state = saved.clone();
        state.set_hosted_bytes(&plugin.save_state()?);
        let descriptors = plugin.parameters().to_vec();
        for descriptor in descriptors {
            let value = plugin.value(descriptor.id).ok_or_else(|| {
                SessionError::DrumAnalysis(
                    "the CLAP instrument could not snapshot a parameter".into(),
                )
            })?;
            state.params.insert(descriptor.key.to_string(), value);
        }
        Ok(state)
    }

    /// Loads a `.clap` file and lists what is inside it, reusing an already-open one.
    ///
    /// # Safety
    ///
    /// Delegates to [`ClapLibrary::load`]: this maps third-party machine code into the process.
    /// The caller is asserting the user asked for this file.
    pub(super) unsafe fn catalog(&mut self, file: &Path) -> Result<Vec<ClapPluginInfo>, ClapError> {
        let library = match self.libraries.get(file) {
            Some(library) => library,
            None => {
                // SAFETY: delegated to this function's own contract.
                let library = unsafe { ClapLibrary::load(file) }?;
                self.libraries.entry(file.to_path_buf()).or_insert(library)
            }
        };
        library.plugins()
    }

    /// The parameters a hosted slot's plugin declares, or `None` when the slot has no live
    /// instance to ask.
    pub(super) fn parameters(&self, slot: EffectSlotId) -> Option<&[ParamDescriptor]> {
        self.slots.get(&slot)?.plugin().map(ClapPlugin::parameters)
    }

    /// The same, for a track's hosted instrument.
    pub(super) fn instrument_parameters(&self, track: TrackId) -> Option<&[ParamDescriptor]> {
        self.instruments
            .get(&track)?
            .plugin()
            .map(ClapPlugin::parameters)
    }

    /// Whether a hosted slot's plugin declared a port for a key.
    ///
    /// `false` for a slot that is not hosted and for one whose plugin has never been built, which
    /// is the same answer either way: nothing to offer a source to.
    pub(super) fn wants_sidechain(&self, slot: EffectSlotId) -> bool {
        self.slots.get(&slot).is_some_and(|slot| slot.sidechain)
    }

    /// What a hosted slot's plugin calls itself.
    pub(super) fn name(&self, slot: EffectSlotId) -> Option<&str> {
        self.slots.get(&slot)?.plugin().map(name_of)
    }

    /// The same, for a track's hosted instrument.
    pub(super) fn instrument_name(&self, track: TrackId) -> Option<&str> {
        self.instruments.get(&track)?.plugin().map(name_of)
    }

    /// Whether a track's hosted instrument can play a note between two keys, or `None` when
    /// there is no live instance to ask, or no note port at all.
    pub(super) fn instrument_retunes_notes(&mut self, track: TrackId) -> Option<bool> {
        self.instruments
            .get_mut(&track)
            .and_then(HostedSlot::plugin_mut)
            .and_then(ClapPlugin::note_language)
            .map(|language| language.retunes_notes())
    }

    /// Whether a track's hosted instrument is sent MIDI controllers, or `None` when there is
    /// no live instance to ask. A plugin whose note port speaks only CLAP's own dialect has no
    /// event a controller could travel in, and is not.
    pub(super) fn instrument_takes_controllers(&mut self, track: TrackId) -> Option<bool> {
        let plugin = self.instruments.get_mut(&track)?.plugin_mut()?;
        Some(plugin.note_language().is_some_and(|language| language.midi))
    }

    /// The key names a hosted instrument publishes for its first note input port.
    pub(super) fn instrument_note_names(&mut self, track: TrackId) -> Vec<(u8, String)> {
        self.instruments
            .get_mut(&track)
            .and_then(HostedSlot::plugin_mut)
            .map(ClapPlugin::note_names)
            .unwrap_or_default()
    }

    /// The state a hosted slot's plugin is carrying, for the document to save.
    ///
    /// Asks the instance that is rendering, because it is the one a preset or an on-screen knob
    /// would have changed. `Ok(None)` means there is no instantiated slot to ask; a plugin that
    /// exists but refuses to serialize is an error, because treating that as absence would let a
    /// project save succeed with stale opaque bytes.
    pub(super) fn save_state(&mut self, slot: EffectSlotId) -> Result<Option<Vec<u8>>, ClapError> {
        let Some(plugin) = self.slots.get_mut(&slot).and_then(HostedSlot::plugin_mut) else {
            return Ok(None);
        };
        plugin.save_state().map(Some)
    }

    /// Captures both opaque state and current parameter values for a reusable patch.
    pub(super) fn sound_state(
        &mut self,
        which: PluginWindow,
        saved: &PluginState,
    ) -> Result<PluginState, SessionError> {
        let plugin = self
            .window_slot(which)
            .and_then(HostedSlot::plugin_mut)
            .ok_or_else(|| SessionError::SoundPreset("the CLAP plugin is unavailable".into()))?;
        let mut state = saved.clone();
        state.set_hosted_bytes(&plugin.save_state()?);
        for descriptor in plugin.parameters().to_vec() {
            let value = plugin.value(descriptor.id).ok_or_else(|| {
                SessionError::SoundPreset("the CLAP plugin could not snapshot a parameter".into())
            })?;
            state.params.insert(descriptor.key.to_string(), value);
        }
        Ok(state)
    }

    /// The same, for a track's hosted instrument.
    pub(super) fn save_instrument_state(
        &mut self,
        track: TrackId,
    ) -> Result<Option<Vec<u8>>, ClapError> {
        let Some(plugin) = self
            .instruments
            .get_mut(&track)
            .and_then(HostedSlot::plugin_mut)
        else {
            return Ok(None);
        };
        plugin.save_state().map(Some)
    }

    /// Loads opaque state into a track's hosted instrument, as a preset chosen in its own window
    /// would be.
    ///
    /// The instance that answers is the one rendering, so the change is heard at once; the other
    /// instance of the pair takes it from this one at the next handover. `Ok(false)` means there
    /// is no instance to load it into.
    pub(super) fn load_instrument_state(
        &mut self,
        track: TrackId,
        bytes: &[u8],
    ) -> Result<bool, ClapError> {
        let Some(slot) = self.instruments.get_mut(&track) else {
            return Ok(false);
        };
        let Some(plugin) = slot.plugin_mut() else {
            return Ok(false);
        };
        plugin.load_state(bytes)?;
        plugin.refresh_value_cache();
        slot.source_revision = slot.source_revision.wrapping_add(1);
        Ok(true)
    }

    /// Stands a library in for a `.clap` file, so a test in another module can host a fixture.
    #[cfg(test)]
    pub(super) fn insert_library(&mut self, file: PathBuf, library: ClapLibrary) {
        self.libraries.insert(file, library);
    }

    /// Retires one instrument so the next graph restores the document's opaque patch.
    pub(super) fn forget_instrument(&mut self, track: TrackId) {
        if let Some(slot) = self.instruments.remove(&track) {
            slot.retire_into(&mut self.retiring);
        }
        self.sweep_retired();
    }

    /// Forgets every slot when a document or a saved patch snapshot takes over.
    pub(super) fn clear(&mut self) {
        for slot in std::mem::take(&mut self.slots).into_values() {
            slot.retire_into(&mut self.retiring);
        }
        for slot in std::mem::take(&mut self.instruments).into_values() {
            slot.retire_into(&mut self.retiring);
        }
        self.sweep_retired();
        // The libraries stay: the same file is the same code whichever project is open, and
        // reading Surge XT's data folder again on every **File → New** would be felt.
    }

    /// Drops every retired instance whose rendering half has come home, keeping the rest parked.
    ///
    /// [`ClapPlugin::release`] answers about the state, so an instance whose effect is still in
    /// a graph somewhere simply waits for a later sweep — every tick takes one, and so does
    /// every rebuild.
    pub(super) fn sweep_retired(&mut self) {
        self.retiring.retain_mut(|plugin| !plugin.release());
    }

    /// Whether building a graph now would instantiate a plugin that a short wait would not.
    ///
    /// Each slot keeps two instances, one rendering in the graph the engine holds and one spare,
    /// whose rendering half is in the graph before it. That one comes home only after the audio
    /// thread has swapped the newer graph in, a callback or two later. A rebuild in between finds
    /// neither instance free and loads a third — a third of a second for Surge XT — which is what
    /// a burst of edits paid on every edit. A slot with no live instance yet is not waiting for
    /// anything: its instance is the first.
    pub(super) fn handover_pending(&mut self) -> bool {
        self.slots
            .values_mut()
            .chain(self.instruments.values_mut())
            .any(HostedSlot::handover_pending)
    }

    /// Builds the effect for every hosted slot in `project`.
    ///
    /// Slots the project no longer has are dropped. A slot whose file or plugin cannot be loaded
    /// produces nothing, which leaves the graph to fill it with the bypassed placeholder it uses
    /// for any effect it cannot build — a project with a plugin that is not installed opens, with
    /// that one slot silent. So does a plugin outside every plugin folder: see [`super::plugin_trust`].
    pub(super) fn place(
        &mut self,
        project: &Project,
        prepare: &PrepareContext,
        trust: &mut PluginTrust,
    ) -> PlacedEffects {
        self.sweep_retired();
        let wanted = hosted_slots(project, |stored, id, kind| {
            self.resolve_file(stored, id, kind)
        });
        let leaving: Vec<EffectSlotId> = self
            .slots
            .keys()
            .filter(|id| !wanted.contains_key(id))
            .copied()
            .collect();
        for id in leaving {
            if let Some(slot) = self.slots.remove(&id) {
                // Not dropped: the slot's live effect may still be in the graph the engine
                // holds, and letting go of the instance now would leak it — see `retiring`.
                slot.retire_into(&mut self.retiring);
            }
        }

        let mut placed = PlacedEffects::new();
        for (id, request) in &wanted {
            let Some(file) = self.library_path(&request.file, trust) else {
                continue;
            };
            let slot = fit(
                &mut self.slots,
                *id,
                &file,
                &request.clap_id,
                &mut self.retiring,
            );
            let Some(library) = self.libraries.get(&file) else {
                continue;
            };
            match slot.take_effect(library, request.state, prepare, &mut self.retiring) {
                Ok(effect) => {
                    placed.insert(*id, Box::new(effect) as Box<dyn auris_core::plugin::Effect>);
                }
                Err(error) => {
                    log::warn!(
                        "`{}` keeps its slot but stays silent: {error}",
                        request.clap_id
                    );
                }
            }
        }
        self.settle_editors();
        placed
    }

    /// Builds the instrument for every track in `project` whose sound is a hosted plugin.
    ///
    /// The same contract as [`place`](Self::place): tracks that no longer name a plugin are
    /// dropped, and a plugin that cannot be built leaves the track to the graph's silent
    /// stand-in rather than failing the rebuild.
    pub(super) fn place_instruments(
        &mut self,
        project: &Project,
        prepare: &PrepareContext,
        trust: &mut PluginTrust,
    ) -> PlacedInstruments {
        let wanted = hosted_instruments(project, |stored, id, kind| {
            self.resolve_file(stored, id, kind)
        });
        let leaving: Vec<TrackId> = self
            .instruments
            .keys()
            .filter(|id| !wanted.contains_key(id))
            .copied()
            .collect();
        for id in leaving {
            if let Some(slot) = self.instruments.remove(&id) {
                slot.retire_into(&mut self.retiring);
            }
        }

        let mut placed = PlacedInstruments::new();
        for (track, request) in &wanted {
            let Some(file) = self.library_path(&request.file, trust) else {
                continue;
            };
            let slot = fit(
                &mut self.instruments,
                *track,
                &file,
                &request.clap_id,
                &mut self.retiring,
            );
            let Some(library) = self.libraries.get(&file) else {
                continue;
            };
            match slot.take_instrument(library, request.state, prepare, &mut self.retiring) {
                Ok(instrument) => {
                    placed.insert(
                        *track,
                        Box::new(instrument) as Box<dyn auris_core::plugin::Instrument>,
                    );
                }
                Err(error) => {
                    log::warn!(
                        "`{}` keeps its track but stays silent: {error}",
                        request.clap_id
                    );
                }
            }
        }
        self.settle_editors();
        placed
    }

    /// The slot a window belongs to, whichever map it lives in.
    fn window_slot(&mut self, which: PluginWindow) -> Option<&mut HostedSlot> {
        match which {
            PluginWindow::Effect(id) => self.slots.get_mut(&id),
            PluginWindow::Instrument(id) => self.instruments.get_mut(&id),
        }
    }

    /// Asks a hosted plugin what its parameters are now, for the panel about to draw them.
    pub(super) fn refresh_values(&mut self, which: PluginWindow) {
        if let Some(slot) = self.window_slot(which) {
            slot.refresh_values();
        }
    }

    /// What the plugin last said one of its parameters was.
    pub(super) fn value(&self, which: PluginWindow, param: ParamId) -> Option<f32> {
        let slot = match which {
            PluginWindow::Effect(id) => self.slots.get(&id),
            PluginWindow::Instrument(id) => self.instruments.get(&id),
        };
        *slot?.values.get(param.index())?
    }

    /// Whether this plugin has a window of its own that could be opened.
    pub(super) fn has_window(&mut self, which: PluginWindow) -> bool {
        self.window_slot(which)
            .and_then(HostedSlot::plugin_mut)
            .is_some_and(ClapPlugin::has_gui)
    }

    /// Whether its window is meant to be on screen.
    pub(super) fn window_is_open(&self, which: PluginWindow) -> bool {
        let slot = match which {
            PluginWindow::Effect(id) => self.slots.get(&id),
            PluginWindow::Instrument(id) => self.instruments.get(&id),
        };
        slot.is_some_and(|slot| slot.editor)
    }

    /// Puts a plugin's window on screen or takes it off.
    pub(super) fn set_window_open(
        &mut self,
        which: PluginWindow,
        open: bool,
    ) -> Result<(), ClapError> {
        let parent = self.parent;
        let Some(slot) = self.window_slot(which) else {
            return Err(ClapError::NoGui {
                id: format!("{which:?}"),
                reason: "nothing hosted is here".into(),
            });
        };
        let was_open = slot.plugin_mut().is_some_and(|plugin| plugin.gui_is_open());
        slot.editor = open;
        if let Err(error) = slot.settle_editor(parent) {
            slot.editor = false;
            return Err(error);
        }
        // Settling also runs on every tick. Only an explicit open request may take focus.
        if open
            && was_open
            && let Some(plugin) = slot.plugin_mut()
        {
            plugin.raise_gui()?;
        }
        Ok(())
    }

    /// Runs every hosted plugin's clocks and keeps its window where the slot says.
    ///
    /// Called from the session's tick. Returns whether any plugin reported that it had changed
    /// something about itself, which the caller owes the document a dirty mark for.
    pub(super) fn service(&mut self) -> bool {
        self.sweep_retired();
        let mut dirty = false;
        for slot in self.slots.values_mut().chain(self.instruments.values_mut()) {
            dirty |= slot.service();
        }
        self.settle_editors();
        dirty
    }

    /// Puts every window back on the instance that now answers for its slot.
    ///
    /// Also after a graph rebuild, and not only on the tick: a rebuild is the one thing that can
    /// move the answer, and waiting a frame to follow it would be a frame of the window and the
    /// parameter panel showing two different instances.
    fn settle_editors(&mut self) {
        let parent = self.parent;
        for slot in self.slots.values_mut().chain(self.instruments.values_mut()) {
            if let Err(error) = slot.settle_editor(parent) {
                log::warn!("`{}` would not show its window: {error}", slot.clap_id);
                // Or it would be asked again on the next tick, and every tick after that.
                slot.editor = false;
            }
        }
    }

    /// Whether this file is already open.
    pub(super) fn has_library(&self, file: &Path) -> bool {
        self.libraries.contains_key(file)
    }

    /// Makes sure a file is open, returning the key it is filed under.
    ///
    /// A file the document names is opened only from a plugin folder. A project is data anybody
    /// can send, and opening a library runs its code, so a path outside every plugin folder is
    /// refused and recorded for the frontend to report rather than trusted because it is written
    /// down.
    fn library_path(&mut self, file: &Path, trust: &mut PluginTrust) -> Option<PathBuf> {
        if self.libraries.contains_key(file) {
            return Some(file.to_path_buf());
        }
        if !trust.allows(file) {
            log::warn!(
                "`{}` is outside every plugin folder; not loading it",
                file.display()
            );
            trust.block(file);
            return None;
        }
        // SAFETY: the file lies in a plugin folder the platform or the user designated. Nothing
        // safer is available: hosting a plugin means running its code.
        match unsafe { ClapLibrary::load(file) } {
            Ok(library) => {
                self.libraries.insert(file.to_path_buf(), library);
                Some(file.to_path_buf())
            }
            Err(error) => {
                log::warn!("cannot load `{}`: {error}", file.display());
                None
            }
        }
    }
}

impl HostedSlot {
    /// Whichever instance can answer a question about the plugin.
    fn plugin(&self) -> Option<&ClapPlugin> {
        self.live.as_ref().or(self.spare.as_ref())
    }

    /// The same, to be asked something that changes it.
    fn plugin_mut(&mut self) -> Option<&mut ClapPlugin> {
        self.live.as_mut().or(self.spare.as_mut())
    }

    /// Asks the plugin what its parameters are now.
    ///
    /// Active processors publish display snapshots without calling into the plugin from a
    /// paint pass. Inactive instances can still be queried directly, including restored presets.
    fn refresh_values(&mut self) {
        let Some(plugin) = self.live.as_mut().or(self.spare.as_mut()) else {
            return;
        };
        let count = plugin.parameters().len();
        self.values.resize(count, None);
        for (index, value) in self.values.iter_mut().enumerate() {
            let id = ParamId(index as u32);
            *value = if plugin.is_active() {
                plugin.cached_value(id)
            } else {
                plugin.value(id)
            };
        }
    }

    /// Runs the plugin's clocks and puts its window where the slot says it should be.
    ///
    /// Both instances get their timers run, not only the one being asked questions: a timer is a
    /// promise the host made when the plugin registered it, and an instance rendering in the graph
    /// is as entitled to it as one holding a window.
    fn service(&mut self) -> bool {
        let mut closed = false;
        let mut dirty = false;
        for plugin in [self.live.as_mut(), self.spare.as_mut()]
            .into_iter()
            .flatten()
        {
            plugin.tick_timers();
            let requests = plugin.take_requests();
            if requests.gui_closed {
                plugin.close_gui();
                closed = true;
            }
            // The plugin changed something about itself — a preset loaded in its own window, a
            // knob turned there. Nothing in the document has moved, and that is exactly the
            // problem: without this the title bar says saved, autosave writes nothing, and the
            // afternoon's work is inside a plugin that is about to be dropped.
            dirty |= requests.dirty;
            if requests.dirty || requests.rescan_values || requests.restart {
                self.source_revision = self.source_revision.wrapping_add(1);
            }
            if requests.rescan_values || requests.dirty {
                plugin.refresh_value_cache();
            }
        }
        // Somebody clicked the window's close box, which is the same thing as asking for it to be
        // shut. Reading it as anything else means the button that opens it does nothing next time
        // it is pressed, because as far as the slot is concerned it is already open.
        if closed {
            self.editor = false;
        }
        dirty
    }

    /// Gives the slot's one window to the instance the slot answers with, and to no other.
    fn settle_editor(&mut self, parent: Option<RawWindowHandle>) -> Result<(), ClapError> {
        let wanted = self.editor;
        // Ordered: the outgoing instance lets go before the incoming one asks, so a plugin that
        // will only have one window open at a time still ends up with one.
        if self.live.is_some()
            && let Some(spare) = self.spare.as_mut()
        {
            spare.close_gui();
        }
        let Some(plugin) = self.plugin_mut() else {
            return Ok(());
        };
        match wanted {
            // SAFETY: frontends obtain this handle from their live application window. The
            // session owns every plugin editor and closes them before that window is released.
            true => unsafe { plugin.open_gui(parent) },
            false => {
                plugin.close_gui();
                Ok(())
            }
        }
    }

    /// Drains the slot's instances into `graveyard` on the way out.
    ///
    /// The way a slot leaves — never by plain drop. An instance whose effect is still in the
    /// engine's graph cannot be freed yet, and clack answers a drop at that moment by leaking
    /// it; parked instead, it is dropped by a later sweep once the effect has come home.
    fn retire_into(mut self, graveyard: &mut Vec<ClapPlugin>) {
        for mut plugin in self.live.take().into_iter().chain(self.spare.take()) {
            plugin.close_gui();
            graveyard.push(plugin);
        }
    }

    /// Produces the effect for the next graph, reusing an instance when one is free.
    fn take_effect(
        &mut self,
        library: &ClapLibrary,
        state: &PluginState,
        prepare: &PrepareContext,
        graveyard: &mut Vec<ClapPlugin>,
    ) -> Result<ClapEffect, ClapError> {
        let mut plugin = self.incoming(library, state, graveyard)?;
        let mut effect = plugin.activate(prepare)?;
        self.sidechain = effect.wants_sidechain();
        // The document's parameter map last, so a value the user automated wins over the one
        // baked into the patch.
        effect.load_state(state);
        self.settle(plugin);
        Ok(effect)
    }

    /// The same, for a track's instrument.
    fn take_instrument(
        &mut self,
        library: &ClapLibrary,
        state: &PluginState,
        prepare: &PrepareContext,
        graveyard: &mut Vec<ClapPlugin>,
    ) -> Result<ClapInstrument, ClapError> {
        let mut plugin = self.incoming(library, state, graveyard)?;
        let mut instrument = plugin.activate_instrument(prepare)?;
        instrument.load_state(state);
        self.settle(plugin);
        Ok(instrument)
    }

    /// The instance to activate next, carrying whatever state it should already have.
    fn incoming(
        &mut self,
        library: &ClapLibrary,
        state: &PluginState,
        graveyard: &mut Vec<ClapPlugin>,
    ) -> Result<ClapPlugin, ClapError> {
        let reused_live = self.reclaim(graveyard);

        let mut plugin = match self.spare.take() {
            Some(plugin) => plugin,
            None => library.instantiate(&self.clap_id)?,
        };

        // Where the incoming instance's state comes from: the outgoing one if there is one, so a
        // preset the user loaded inside the plugin survives a rebuild; otherwise the document,
        // which is the case on the first build after opening a project.
        let bytes = match (reused_live, self.live.as_mut()) {
            // This is the very instance that was live. Its state is already newer than the
            // document snapshot, so loading anything into it would only roll it backwards.
            (true, _) => None,
            // A second instance must never fall back to its factory default when the outgoing
            // instance exists but refuses to serialize. Abort this rebuild and leave the old
            // instance live instead of changing the sound invisibly.
            (false, Some(outgoing)) => Some(outgoing.save_state()?),
            (false, None) => state.hosted_bytes(),
        };
        if let Some(bytes) = bytes
            && let Err(error) = plugin.load_state(&bytes)
        {
            log::warn!("`{}` could not take its state back: {error}", self.clap_id);
        }
        Ok(plugin)
    }

    /// Files the newly activated instance as the live one.
    ///
    /// The outgoing instance is not dropped: its rendering half is still in the graph the engine
    /// has not let go of, and it is the one `reclaim` will pick up next time.
    fn settle(&mut self, plugin: ClapPlugin) {
        if let Some(outgoing) = self.live.replace(plugin) {
            self.spare = Some(outgoing);
        }
    }

    /// Whether the next [`Self::incoming`] would have to instantiate only because neither
    /// instance's rendering half has come home yet.
    ///
    /// Releasing an instance whose half is home is what [`Self::reclaim`] would do next anyway,
    /// so asking here changes nothing the next build would not.
    fn handover_pending(&mut self) -> bool {
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        !live.release() && self.spare.as_mut().is_some_and(|spare| !spare.release())
    }

    /// Takes back whichever instances have had their effects dropped.
    ///
    /// Keeps at most one spare, and prefers the most recently used, which is the one carrying the
    /// newest state. A slot that is rebuilt rarely ends up back at a single instance.
    fn reclaim(&mut self, graveyard: &mut Vec<ClapPlugin>) -> bool {
        let reused_live = self.live.as_mut().is_some_and(ClapPlugin::release);
        if reused_live {
            if let Some(mut old_spare) = self.spare.take()
                && !old_spare.release()
            {
                graveyard.push(old_spare);
            }
            self.spare = self.live.take();
        }
        // A spare with an effect still out is not a spare: handing it to `activate` would be told
        // the plugin is already active, and the slot would go silent for no reason a user could
        // see. It cannot simply be dropped either — clack would leak an instance whose effect is
        // still alive — so it is parked for a later sweep. Its state was copied forward when it
        // stopped being live.
        //
        // This is not the two-instance case; it is the three-instance one, which an export
        // running while the transport plays produces.
        if !reused_live
            && self.spare.as_mut().is_some_and(|spare| !spare.release())
            && let Some(spare) = self.spare.take()
        {
            graveyard.push(spare);
        }
        reused_live
    }
}

/// What one hosted slot asks the session for.
struct HostedRequest<'a> {
    file: PathBuf,
    clap_id: String,
    state: &'a PluginState,
}

/// What a plugin calls itself.
fn name_of(plugin: &ClapPlugin) -> &str {
    plugin.info().name.as_str()
}

/// The slot filed under `key`, made to match what the document now asks for.
///
/// A slot whose plugin was swapped for another is a different slot in all but its key, and starts
/// again with no instances: keeping them would hand the next graph a Surge XT where the document
/// says Vital.
fn fit<'a, K: Ord + Copy>(
    slots: &'a mut BTreeMap<K, HostedSlot>,
    key: K,
    file: &Path,
    clap_id: &str,
    graveyard: &mut Vec<ClapPlugin>,
) -> &'a mut HostedSlot {
    let fresh = || HostedSlot {
        file: file.to_path_buf(),
        clap_id: clap_id.to_string(),
        live: None,
        spare: None,
        // A different plugin's window is not this plugin's window, so a slot that was swapped out
        // from under an open editor comes back with none — and the one that was open closed with
        // the instance it belonged to.
        editor: false,
        sidechain: false,
        values: Vec::new(),
        source_revision: 0,
    };
    let slot = slots.entry(key).or_insert_with(fresh);
    if slot.clap_id != clap_id || slot.file != file {
        // The old plugin's instances retire rather than drop — the outgoing effect may still be
        // in the graph the engine holds, and dropping its instance now would leak it.
        std::mem::replace(slot, fresh()).retire_into(graveyard);
    }
    slot
}

/// Reads the hosted slots out of a project.
///
/// A slot is hosted when it names a file. Its `effect_id` carries the `clap:` prefix that keeps
/// hosted ids out of the registry's namespace, and what the plugin itself answers to is the rest.
fn hosted_slots(
    project: &Project,
    resolve: impl Fn(&AssetPath, &str, PluginKind) -> Option<PathBuf>,
) -> BTreeMap<EffectSlotId, HostedRequest<'_>> {
    let strips = std::iter::once(&project.master).chain(project.tracks.iter().map(|t| &t.mixer));

    strips
        .flat_map(|strip| strip.effects.iter())
        .filter(|slot| slot.effect_id.starts_with(auris_clap::ID_PREFIX))
        .filter_map(|slot| {
            let stored = slot.file.as_ref()?;
            let clap_id = clap_id_of(&slot.effect_id);
            let file = resolve(stored, clap_id, PluginKind::Effect)?;
            Some((
                slot.id,
                HostedRequest {
                    file,
                    clap_id: clap_id.to_string(),
                    state: &slot.state,
                },
            ))
        })
        .collect()
}

/// Reads the tracks whose instrument is a hosted plugin.
///
/// The same rule as [`hosted_slots`]: naming a file is what makes it hosted.
fn hosted_instruments(
    project: &Project,
    resolve: impl Fn(&AssetPath, &str, PluginKind) -> Option<PathBuf>,
) -> BTreeMap<TrackId, HostedRequest<'_>> {
    project
        .tracks
        .iter()
        .filter_map(|track| {
            let inner = track.kind.as_instrument()?;
            if !inner.instrument_id.starts_with(auris_clap::ID_PREFIX) {
                return None;
            }
            let stored = inner.file.as_ref()?;
            let clap_id = clap_id_of(&inner.instrument_id);
            let file = resolve(stored, clap_id, PluginKind::Instrument)?;
            Some((
                track.id,
                HostedRequest {
                    file,
                    clap_id: clap_id.to_string(),
                    state: &inner.instrument_state,
                },
            ))
        })
        .collect()
}

/// Strips the namespace prefix an Auris id wears, leaving what the plugin calls itself.
fn clap_id_of(effect_id: &str) -> &str {
    effect_id.strip_prefix("clap:").unwrap_or(effect_id)
}

/// Where CLAP plugins are installed, as the specification lays them out.
///
/// The list is per platform and is not configurable *here*: a user with plugins somewhere else
/// points at the file, which is what [`Session::hosted_plugins_in`] takes.
pub fn clap_search_paths() -> Vec<PathBuf> {
    if cfg!(target_os = "android") {
        return Vec::new();
    }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);

    match cfg!(target_os = "windows") {
        true => [
            var("CommonProgramFiles").map(|path| path.join("CLAP")),
            var("LOCALAPPDATA").map(|path| path.join("Programs").join("Common").join("CLAP")),
        ]
        .into_iter()
        .flatten()
        .collect(),
        false => [
            Some(PathBuf::from("/Library/Audio/Plug-Ins/CLAP")),
            var("HOME").map(|home| home.join("Library/Audio/Plug-Ins/CLAP")),
            var("HOME").map(|home| home.join(".clap")),
            Some(PathBuf::from("/usr/lib/clap")),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

impl Session {
    /// Registers a CLAP file the user explicitly chose to install.
    ///
    /// Loading runs the selected library's code. `commit` publishes the trusted file after its
    /// catalog has been checked. The current session only uses it once publication succeeds.
    pub fn register_clap_library(
        &mut self,
        file: &Path,
        commit: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<usize, SessionError> {
        let already_loaded = self.hosted.libraries.contains_key(file);
        let validated = (|| {
            let catalog = self.hosted_plugins_in(file)?;
            if catalog.is_empty() {
                return Err(SessionError::PluginDiscovery(
                    "the CLAP file has no plugins".into(),
                ));
            }
            let mut ids = std::collections::BTreeSet::new();
            for info in &catalog {
                if self.hosted.bundled.contains_key(&info.clap_id) || !ids.insert(&info.clap_id) {
                    return Err(SessionError::PluginDiscovery(format!(
                        "CLAP plugin {} is already registered",
                        info.clap_id
                    )));
                }
            }
            commit().map_err(|error| SessionError::PluginDiscovery(error.to_string()))?;
            Ok(catalog)
        })();
        let catalog = match validated {
            Ok(catalog) => catalog,
            Err(error) => {
                if !already_loaded {
                    self.hosted.libraries.remove(file);
                }
                return Err(error);
            }
        };
        let count = catalog.len();
        for info in catalog {
            self.hosted
                .bundled
                .insert(info.clap_id.clone(), (info, file.to_path_buf()));
        }
        self.invalidate_graph();
        Ok(count)
    }

    /// Lists the CLAP instruments and effects from trusted application or imported libraries.
    pub fn bundled_clap_plugins(&self) -> impl Iterator<Item = &ClapPluginInfo> {
        self.hosted.bundled.values().map(|(info, _)| info)
    }

    /// Changes an instrument track to a CLAP sound from a trusted library.
    pub fn set_bundled_clap_instrument(
        &mut self,
        track: TrackId,
        id: &str,
    ) -> Result<(), SessionError> {
        let id = clap_id_of(id);
        let file = self
            .hosted
            .bundled
            .get(id)
            .filter(|(info, _)| info.kind == auris_core::plugin::PluginKind::Instrument)
            .map(|(_, file)| file.clone())
            .ok_or_else(|| SessionError::UnknownPlugin(id.to_string()))?;
        self.set_hosted_instrument(track, &file, id)
    }

    /// Adds an effect from a trusted library to the selected track or the master.
    pub fn add_bundled_clap_effect(
        &mut self,
        owner: Option<TrackId>,
        id: &str,
    ) -> Result<EffectSlotId, SessionError> {
        let id = clap_id_of(id);
        let file = self
            .hosted
            .bundled
            .get(id)
            .filter(|(info, _)| info.kind == auris_core::plugin::PluginKind::Effect)
            .map(|(_, file)| file.clone())
            .ok_or_else(|| SessionError::UnknownPlugin(id.to_string()))?;
        self.add_hosted_effect(owner, &file, id)
    }

    pub(crate) fn analysis_loaded_fonts(
        &self,
    ) -> Vec<(auris_core::SoundFontId, Arc<auris_io::SoundFont>)> {
        self.project
            .soundfonts
            .keys()
            .filter_map(|id| self.fonts.get(*id).map(|font| (*id, font)))
            .collect()
    }
    /// Snapshot current hosted patches/parameters without editing the source document.
    pub(crate) fn analysis_render_project(&mut self) -> Result<Project, SessionError> {
        let mut project = self.project.clone();
        self.vst3.snapshot_for_render(&mut project)?;
        for track in &mut project.tracks {
            let id = track.id;
            if let Some(instrument) = track.kind.as_instrument_mut()
                && instrument.instrument_id.starts_with("clap:")
            {
                instrument.instrument_state = self
                    .hosted
                    .sound_state(PluginWindow::Instrument(id), &instrument.instrument_state)?;
            }
        }
        for strip in project
            .tracks
            .iter_mut()
            .map(|t| &mut t.mixer)
            .chain([&mut project.master])
        {
            for effect in &mut strip.effects {
                if effect.effect_id.starts_with("clap:") {
                    effect.state = self
                        .hosted
                        .sound_state(PluginWindow::Effect(effect.id), &effect.state)?;
                }
            }
        }
        Ok(project)
    }

    pub(crate) fn render_plugin_metadata(
        &mut self,
        which: PluginWindow,
    ) -> Option<serde_json::Value> {
        if let Some(info) = self.vst3.render_metadata(which) {
            return Some(info);
        }
        let plugin = self.hosted.window_slot(which)?.plugin_mut()?;
        let info = plugin.info();
        Some(
            serde_json::json!({"format":"clap","id":info.clap_id,"name":info.name,"vendor":info.vendor,"version":info.version}),
        )
    }

    /// Every `.clap` file installed in the usual places, plus anywhere else asked for.
    ///
    /// Only the files: opening them is what [`Self::hosted_plugins_in`] does, and a browser that
    /// loaded every plugin on the machine to draw a list would run their code to do it.
    ///
    /// `extra` is where somebody keeps plugins that the conventional folders do not cover — a
    /// build tree, a bounced copy on an external disk, a shared folder on a studio machine.
    /// Each entry is either a `.clap` taken as it stands or a directory walked like the standard
    /// roots, so pointing at one plugin and pointing at a hundred are the same gesture.
    pub fn installed_clap_files(&self, extra: &[PathBuf]) -> Vec<PathBuf> {
        let (found, truncated) = super::plugin_discovery::scan_clap_files(extra);
        if truncated {
            log::warn!(
                "CLAP discovery reached its safety limit; narrow the configured plugin paths"
            );
        }
        found
    }

    /// Opens a `.clap` file and lists the plugins inside it.
    ///
    /// This runs third-party code — loading a plugin is running it — so it happens when somebody
    /// asks for this file and not before. The file stays open afterwards, because a browser that
    /// closed it would reopen it the moment the plugin was used.
    pub fn hosted_plugins_in(&mut self, file: &Path) -> Result<Vec<ClapPluginInfo>, SessionError> {
        // SAFETY: the caller reached this because a user chose the file. Nothing safer exists:
        // there is no way to read a CLAP plugin's contents without loading its binary.
        Ok(unsafe { self.hosted.catalog(file) }?)
    }

    /// Adds a hosted plugin to a track's chain, or to the master bus when `track` is `None`.
    ///
    /// The plugin is instantiated on the next graph build, not here — which is also when a plugin
    /// that has gone missing since it was listed reports itself, by leaving its slot silent.
    pub fn add_hosted_effect(
        &mut self,
        track: Option<TrackId>,
        file: &Path,
        clap_id: &str,
    ) -> Result<EffectSlotId, SessionError> {
        if let Some(id) = track {
            self.require_track(id)?;
        }
        // Checked before anything is recorded: a plugin that is not in the file must not cost an
        // undo step and a slot that can never be filled.
        let known = self
            .hosted_plugins_in(file)?
            .into_iter()
            .find(|info| info.clap_id == clap_id)
            .ok_or_else(|| SessionError::UnknownPlugin(clap_id.to_string()))?;

        self.record(Edit::AddEffect);
        let slot = self
            .project
            .add_hosted_effect(track, known.auris_id(), AssetPath::external(file))
            .ok_or_else(|| SessionError::UnknownTrack(track.map_or(0, |t| t.0)))?;
        self.invalidate_graph();
        Ok(slot)
    }

    /// Points a track's instrument at a plugin hosted from a file.
    ///
    /// The clips stay where they are — this changes what plays the part, not the part. The plugin
    /// itself is instantiated on the next graph build, not here.
    pub fn set_hosted_instrument(
        &mut self,
        track: TrackId,
        file: &Path,
        clap_id: &str,
    ) -> Result<(), SessionError> {
        self.require_track(track)?;
        // Checked before anything is recorded, so a plugin that is not in the file costs neither
        // an undo step nor a track that can no longer be heard.
        let known = self
            .hosted_plugins_in(file)?
            .into_iter()
            .find(|info| info.clap_id == clap_id)
            .ok_or_else(|| SessionError::UnknownPlugin(clap_id.to_string()))?;

        self.record(Edit::ChangeInstrument);
        if !self
            .project
            .set_hosted_instrument(track, known.auris_id(), AssetPath::external(file))
        {
            return Err(SessionError::UnknownTrack(track.0));
        }
        self.project.remove_instrument_automation(track);
        self.invalidate_graph();
        Ok(())
    }

    /// Names the window a plugin's own window should float above.
    ///
    /// A frontend calls this once, with its main window. Passing `None` — or never calling it at
    /// all — still gives working plugin windows; they behave like any other top-level window,
    /// which on Windows means sinking behind the application the moment it is clicked.
    ///
    /// The handle is kept rather than passed in each time, because a window that has to be moved
    /// between instances needs it at a moment nobody asked for anything. Nothing here can check
    /// that it still names a window: what makes it safe is that it names the application's own,
    /// and dropping the session closes every plugin window before that can go.
    pub fn set_plugin_window_parent(&mut self, parent: Option<RawWindowHandle>) {
        self.hosted.parent = parent;
    }

    /// Whether this plugin has a window of its own that could be opened.
    ///
    /// `false` for everything that is not a hosted plugin, for a hosted plugin that draws nothing,
    /// and for one whose windowing this platform cannot provide. A frontend should not offer the
    /// command when this is `false` — there is nothing behind it.
    pub fn plugin_window_exists(&mut self, which: PluginWindow) -> bool {
        self.hosted.has_window(which)
            || match which {
                PluginWindow::Effect(slot) => self.vst3.has_effect_window(slot),
                PluginWindow::Instrument(track) => self.vst3.has_instrument_window(track),
            }
    }

    /// Whether a plugin's own window is on screen.
    pub fn plugin_window_is_open(&self, which: PluginWindow) -> bool {
        self.hosted.window_is_open(which)
            || match which {
                PluginWindow::Effect(slot) => self.vst3.effect_window_is_open(slot),
                PluginWindow::Instrument(track) => self.vst3.instrument_window_is_open(track),
            }
    }

    /// Opens or closes a plugin's own window.
    ///
    /// Not an undoable edit and not part of the document: which windows are open is a fact about
    /// this sitting, like which panel is showing. A project that reopened four plugin windows
    /// because it was saved with four open would be a project that took over the screen.
    /// An explicit open request also raises an existing editor, preserving its current view.
    pub fn set_plugin_window_open(
        &mut self,
        which: PluginWindow,
        open: bool,
    ) -> Result<(), SessionError> {
        let handled = match which {
            PluginWindow::Effect(slot) => self.vst3.set_effect_window_open(slot, open)?,
            PluginWindow::Instrument(track) => self.vst3.set_instrument_window_open(track, open)?,
        };
        if handled {
            return Ok(());
        }
        Ok(self.hosted.set_window_open(which, open)?)
    }

    /// The parameters a hosted slot's plugin declares.
    ///
    /// Empty until the plugin has been built, which is the first graph rebuild after it was
    /// added — and empty for good if it could not be loaded.
    pub fn hosted_parameters(&self, slot: EffectSlotId) -> &[ParamDescriptor] {
        self.hosted
            .parameters(slot)
            .or_else(|| self.vst3.parameters(slot))
            .unwrap_or(&[])
    }

    /// The parameters a track's hosted instrument declares.
    pub fn hosted_instrument_parameters(&self, track: TrackId) -> &[ParamDescriptor] {
        self.hosted
            .instrument_parameters(track)
            .or_else(|| self.vst3.instrument_parameters(track))
            .unwrap_or(&[])
    }

    /// What a track's hosted instrument calls itself, or `None` when it is a built-in.
    pub fn hosted_instrument_name(&self, track: TrackId) -> Option<&str> {
        self.hosted
            .instrument_name(track)
            .or_else(|| self.vst3.instrument_name(track))
    }

    /// The parameters of whatever plays a track, hosted or built in.
    ///
    /// The instrument counterpart of [`Self::effect_descriptors`], and the same reasoning: the
    /// registry cannot answer for a plugin it did not build, so the track is the thing to ask
    /// about.
    pub fn instrument_descriptors(&mut self, track: TrackId) -> Arc<Vec<ParamDescriptor>> {
        // A panel asking what to draw is the moment somebody is about to look at these, and the
        // only moment worth reading a hosted plugin's own values at — see
        // [`Self::param_value`](Session::param_value) for why they cannot simply come from the
        // document.
        self.hosted.refresh_values(PluginWindow::Instrument(track));
        let hosted = self.hosted_instrument_parameters(track);
        if !hosted.is_empty() {
            return Arc::new(hosted.to_vec());
        }
        let Some(id) = self
            .project
            .track(track)
            .and_then(|track| track.kind.as_instrument())
            .map(|inner| inner.instrument_id.clone())
        else {
            return Arc::new(Vec::new());
        };
        self.param_descriptors(&id)
    }

    /// What a hosted slot's plugin calls itself, or `None` for a slot that is not hosted.
    ///
    /// A hosted plugin has no registry entry, so the id a frontend would otherwise show is a
    /// reverse-DNS string somebody else chose — `clap:org.surge-synth-team.surge-xt-fx` where a
    /// built-in would have said "Reverb".
    pub fn hosted_name(&self, slot: EffectSlotId) -> Option<&str> {
        self.hosted.name(slot).or_else(|| self.vst3.name(slot))
    }

    /// The parameters of whatever is in an effect slot, hosted or built in.
    ///
    /// The registry can only be asked by plugin id, which for a hosted plugin answers nothing —
    /// and could not answer correctly anyway, since two slots may hold the same plugin from two
    /// different files. So the slot is the thing to ask about.
    pub fn effect_descriptors(&mut self, slot: EffectSlotId) -> Arc<Vec<ParamDescriptor>> {
        self.hosted.refresh_values(PluginWindow::Effect(slot));
        let hosted = self.hosted_parameters(slot);
        if !hosted.is_empty() {
            return Arc::new(hosted.to_vec());
        }
        let Some(effect_id) = std::iter::once(&self.project.master)
            .chain(self.project.tracks.iter().map(|track| &track.mixer))
            .flat_map(|strip| strip.effects.iter())
            .find(|existing| existing.id == slot)
            .map(|existing| existing.effect_id.clone())
        else {
            return Arc::new(Vec::new());
        };
        self.param_descriptors(&effect_id)
    }

    /// Copies every hosted plugin's own state into the document.
    ///
    /// Called before the document is written. A CLAP plugin's state is not a thing the session
    /// can keep in step as it changes — the plugin changes it whenever it likes, and says so only
    /// by setting a flag — so it is collected at the one moment it has to be right.
    pub(super) fn collect_hosted_state(&mut self) -> Result<(), SessionError> {
        // A save may be requested between frontend polls. Drain native-editor changes first so
        // stale document parameters cannot overwrite the newer controller values when the saved
        // opaque state is restored later.
        let (vst3_changed, rebuild_vst3) = match self.vst3.service_for_save(&mut self.project) {
            Ok(result) => result,
            Err(error) => {
                // An earlier VST3 in this same collection pass may already have copied its
                // live controller/state into the document. Preserve that partial progress as
                // an unsaved edit and rebuild conservatively instead of returning with a
                // silently changed, apparently-clean document and a stale renderer.
                self.dirty = true;
                self.revision = self.revision.wrapping_add(1);
                self.invalidate_graph();
                return Err(error.into());
            }
        };
        if vst3_changed {
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
        if rebuild_vst3 {
            self.invalidate_graph();
        }
        // Snapshot every CLAP instance before mutating the document. One plugin may refuse after
        // an earlier one succeeded; staging prevents that failure from half-committing a newer
        // subset of opaque states into the in-memory project.
        let slots: Vec<EffectSlotId> = hosted_slots(&self.project, |stored, id, kind| {
            self.hosted.resolve_file(stored, id, kind)
        })
        .into_keys()
        .collect();
        let mut effect_states = Vec::with_capacity(slots.len());
        for id in slots {
            let Some(bytes) = self.hosted.save_state(id)? else {
                continue;
            };
            effect_states.push((id, bytes));
        }

        let tracks: Vec<TrackId> = hosted_instruments(&self.project, |stored, id, kind| {
            self.hosted.resolve_file(stored, id, kind)
        })
        .into_keys()
        .collect();
        let mut instrument_states = Vec::with_capacity(tracks.len());
        for id in tracks {
            let Some(bytes) = self.hosted.save_instrument_state(id)? else {
                continue;
            };
            instrument_states.push((id, bytes));
        }

        for (id, bytes) in effect_states {
            for strip in std::iter::once(&mut self.project.master)
                .chain(self.project.tracks.iter_mut().map(|track| &mut track.mixer))
            {
                if let Some(slot) = strip.effects.iter_mut().find(|slot| slot.id == id) {
                    slot.state.set_hosted_bytes(&bytes);
                }
            }
        }

        for (id, bytes) in instrument_states {
            if let Some(inner) = self
                .project
                .track_mut(id)
                .and_then(|track| track.kind.as_instrument_mut())
            {
                inner.instrument_state.set_hosted_bytes(&bytes);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_clap::testkit::{
        FIXTURE_ID, REFUSE_STATE_SAVE, TONE_ID, fixture_library, instrument_library,
    };
    use auris_core::param::ParamId;
    use auris_core::plugin::{Effect, ProcessContext};
    use auris_core::time::Ticks;
    use auris_core::{AssetPath, AudioBuffer};

    #[test]
    fn a_plugin_that_takes_midi_is_sent_the_pedal_once_it_can_be_asked() {
        let scratch = super::super::fixtures::Scratch::new("pedal-clap");
        let file = scratch.join("tone.clap");
        std::fs::write(&file, b"fixture").unwrap();
        let mut session = super::super::fixtures::session();
        let track = session.add_default_instrument_track("Tone").unwrap();
        let id = format!("{}{TONE_ID}", auris_clap::ID_PREFIX);
        // No instance yet: its notes are held for it, and the answer is not kept.
        assert!(!session.holds_pedal(track, &id));
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let id = session.project.tracks[session.project.track_index(track).unwrap()]
            .kind
            .as_instrument()
            .unwrap()
            .instrument_id
            .clone();
        // The test tone's note port speaks MIDI as well as CLAP's own notes.
        assert!(session.holds_pedal(track, &id));
        assert_eq!(
            session.hosted.instrument_takes_controllers(track),
            Some(true)
        );
    }

    #[test]
    fn analysis_snapshot_captures_actual_hosted_patch_and_metadata_without_editing() {
        let scratch = super::super::fixtures::Scratch::new("analysis-clap-state");
        let file = scratch.join("tone.clap");
        std::fs::write(&file, b"fixture").unwrap();
        let mut session = super::super::fixtures::session();
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        let track = session.add_default_instrument_track("Tone").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let before = session.project.clone();
        session
            .hosted
            .instruments
            .get_mut(&track)
            .unwrap()
            .plugin_mut()
            .unwrap()
            .load_state(&0.25f32.to_le_bytes())
            .unwrap();
        let snapshot = session.analysis_render_project().unwrap();
        let state = &snapshot
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state;
        assert_eq!(state.hosted_bytes(), Some(0.25f32.to_le_bytes().to_vec()));
        assert!(state.params.values().any(|v| *v == 0.25));
        let metadata = session
            .render_plugin_metadata(PluginWindow::Instrument(track))
            .unwrap();
        assert_eq!(metadata["format"], "clap");
        assert!(metadata["vendor"].is_string());
        assert!(metadata["version"].is_string());
        assert_eq!(session.project, before);
    }

    #[test]
    fn a_hosted_plugin_renders_only_at_the_rate_it_was_activated_at() {
        // A plugin hears its rate once, at activation. A job built for the project's rate and
        // run at another used to play every hosted part out of tune — the workshop's 22.05 kHz
        // audition sounded more than a semitone flat beside the same song opened as a project.
        let scratch = super::super::fixtures::Scratch::new("hosted-render-rate");
        let file = scratch.join("tone.clap");
        std::fs::write(&file, b"fixture").unwrap();
        let mut session = super::super::fixtures::session();
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        let track = session.add_default_instrument_track("Tone").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let clip = session
            .add_midi_clip(track, "Note", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER * 2),
            )
            .unwrap();
        let options = auris_engine::OfflineOptions {
            sample_rate: Some(22_050.0),
            ..Default::default()
        };
        let mut progress = auris_engine::RenderProgress::default();
        assert!(matches!(
            session.render_job().render(&options, &mut progress),
            Err(crate::SessionError::RenderSource(_))
        ));
        let audio = session
            .render_job_at(Some(22_050.0))
            .render(&options, &mut progress)
            .unwrap();
        assert_eq!(audio.sample_rate(), 22_050.0);
        assert!(audio.peak() > 0.1);
    }

    #[test]
    fn reusable_sound_captures_effect_values_changed_inside_the_plugin() {
        let scratch = super::super::fixtures::Scratch::new("reusable-clap-effect");
        let file = scratch.join("gain.clap");
        std::fs::write(&file, b"fixture").unwrap();
        let mut session = super::super::fixtures::session();
        session
            .hosted
            .libraries
            .insert(file.clone(), fixture_library());
        let source = session.add_default_instrument_track("Source").unwrap();
        let slot = session
            .add_hosted_effect(Some(source), &file, FIXTURE_ID)
            .unwrap();
        session.set_param(
            crate::ParamTarget::Effect {
                track: Some(source),
                slot,
                param: ParamId(0),
            },
            0.9,
        );
        session
            .hosted
            .slots
            .get_mut(&slot)
            .unwrap()
            .plugin_mut()
            .unwrap()
            .load_state(&0.25f32.to_le_bytes())
            .unwrap();
        let sound = session.capture_sound(source, "Quarter gain").unwrap();
        assert_eq!(sound.effects[0].state.params["clap.4242"], 0.25);
        let target = session.add_default_instrument_track("Target").unwrap();
        session.apply_sound(target, &sound).unwrap();
        let slot = session.project.track(target).unwrap().mixer.effects[0].id;
        session.hosted.refresh_values(PluginWindow::Effect(slot));
        assert_eq!(
            session.hosted.value(PluginWindow::Effect(slot), ParamId(0)),
            Some(0.25)
        );
    }

    #[test]
    fn reusable_sound_restores_a_different_opaque_patch_on_the_same_plugin_and_undoes() {
        let scratch = super::super::fixtures::Scratch::new("reusable-clap");
        let file = scratch.join("tone.clap");
        std::fs::write(&file, b"fixture").unwrap();
        let mut session = super::super::fixtures::session();
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        let track = session.add_default_instrument_track("Tone").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let original = session.capture_sound(track, "Unity").unwrap();
        session
            .hosted
            .instruments
            .get_mut(&track)
            .unwrap()
            .plugin_mut()
            .unwrap()
            .load_state(&0.25f32.to_le_bytes())
            .unwrap();
        let quiet = session.capture_sound(track, "Quiet").unwrap();
        assert_ne!(original.state.hosted_bytes(), quiet.state.hosted_bytes());
        session.apply_sound(track, &original).unwrap();
        assert_eq!(session.capture_sound(track, "Unity").unwrap(), original);
        assert_eq!(session.undo(), Some(Edit::ApplySoundPreset));
        assert_eq!(session.capture_sound(track, "Quiet").unwrap(), quiet);
        assert_eq!(session.redo(), Some(Edit::ApplySoundPreset));
        assert_eq!(session.capture_sound(track, "Unity").unwrap(), original);
    }

    /// Starts a song in `session` whose one part, `Selected`, plays a CLAP instrument.
    fn begin_clap_song(session: &mut Session, path: &Path, plugin_id: &str) -> Result<(), String> {
        let request = crate::SongRequest {
            sources: vec![crate::SongSourceChoice {
                role: "Selected".into(),
                instrument: "auris.synth.fm2".into(),
                source: Some(crate::session::PartSource::Clap {
                    path: path.to_path_buf(),
                    plugin_id: plugin_id.into(),
                }),
            }],
            ..crate::SongRequest::default()
        };
        let idea = crate::SongIdea {
            title: "Draft".into(),
            description: "Keys".into(),
            tempo: 120.0,
            key: "C major".into(),
            density: 0.5,
            lead: "piano".into(),
        };
        session.begin_song(&request, &idea)
    }

    #[test]
    fn a_song_with_a_selected_clap_instrument_survives_save_and_open() {
        let scratch = super::super::fixtures::Scratch::new("composed-clap");
        let file = scratch.join("tone.clap");
        std::fs::write(&file, b"in-process instrument fixture").unwrap();
        let mut session = Session::new(super::super::SessionOptions::headless()).unwrap();
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        begin_clap_song(&mut session, &file, TONE_ID).unwrap();
        let track = session
            .project
            .tracks
            .iter()
            .find(|track| track.name == "Selected")
            .unwrap()
            .id;
        let inner = session
            .project
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap();
        assert_eq!(inner.instrument_id, format!("clap:{TONE_ID}"));
        assert_eq!(inner.file, Some(AssetPath::external(&file)));
        assert!(session.hosted.instruments[&track].plugin().is_some());
        let state = change_native_instrument_level(&mut session, track, 0.17);
        let document = session
            .save_as(&scratch.join("Song.auris"))
            .unwrap()
            .document;
        session.open(&document).unwrap();
        assert_eq!(
            session
                .hosted
                .save_instrument_state(track)
                .unwrap()
                .unwrap(),
            state
        );
    }

    #[test]
    fn clap_song_sources_accept_files_and_directory_bundles() {
        let scratch = super::super::fixtures::Scratch::new("composed-clap-layouts");
        for (name, bundle) in [("file.clap", false), ("bundle.clap", true)] {
            let path = scratch.join(name);
            if bundle {
                std::fs::create_dir(&path).unwrap();
            } else {
                std::fs::write(&path, b"in-process instrument fixture").unwrap();
            }
            let mut session = Session::new(super::super::SessionOptions::headless()).unwrap();
            // Preloading isolates source validation from native binary loading, so both
            // platform layouts are exercised on every test host.
            session
                .hosted
                .libraries
                .insert(path.clone(), instrument_library());
            begin_clap_song(&mut session, &path, TONE_ID)
                .unwrap_or_else(|error| panic!("cannot start a song with {name}: {error}"));
            let track = session
                .project
                .tracks
                .iter()
                .find(|track| track.name == "Selected")
                .unwrap();
            let inner = track.kind.as_instrument().unwrap();
            assert_eq!(inner.instrument_id, format!("clap:{TONE_ID}"));
            assert_eq!(inner.file, Some(AssetPath::external(&path)));
            assert!(session.hosted.instruments[&track.id].plugin().is_some());
        }
    }

    #[test]
    fn an_effect_as_an_instrument_is_refused_before_document_replacement() {
        let scratch = super::super::fixtures::Scratch::new("composed-clap-refusal");
        let file = scratch.join("effect.clap");
        std::fs::write(&file, b"in-process effect fixture").unwrap();
        let mut session = Session::new(super::super::SessionOptions::headless()).unwrap();
        session
            .hosted
            .libraries
            .insert(file.clone(), fixture_library());
        session.add_default_instrument_track("Keep me").unwrap();
        session.forget_history();
        let before = session.project.clone();
        for id in [FIXTURE_ID, "not.in.this.library"] {
            assert!(begin_clap_song(&mut session, &file, id).is_err());
            assert_eq!(session.project, before);
            assert!(!session.can_undo());
        }
    }

    fn prepare() -> PrepareContext {
        PrepareContext::new(48_000.0, 64, 2)
    }

    fn slot() -> HostedSlot {
        HostedSlot {
            file: PathBuf::from("/auris/testkit/test-gain.clap"),
            clap_id: FIXTURE_ID.to_string(),
            live: None,
            spare: None,
            editor: false,
            sidechain: false,
            values: Vec::new(),
            source_revision: 0,
        }
    }

    fn render(effect: &mut ClapEffect, level: f32) -> f32 {
        let mut buffer = AudioBuffer::stereo(8, 48_000.0);
        for channel in 0..buffer.channel_count() {
            buffer.channel_mut(channel).fill(level);
        }
        effect.process(
            &mut buffer,
            &ProcessContext::realtime(48_000.0, 8, 0, 120.0, true),
        );
        buffer.channel(0)[0]
    }

    #[test]
    fn an_id_keeps_its_namespace_out_of_the_plugins_way() {
        assert_eq!(clap_id_of("clap:com.u-he.diva"), "com.u-he.diva");
        // A plugin whose own id starts with the prefix is not double-stripped.
        assert_eq!(clap_id_of("clap:clap:odd"), "clap:odd");
        assert_eq!(clap_id_of("auris.dsp.gain"), "auris.dsp.gain");
    }

    #[test]
    fn installed_clap_files_accepts_case_insensitive_extensions() {
        let scratch = super::super::fixtures::Scratch::new("uppercase-clap-discovery");
        let plugin = scratch.join("Synth.CLAP");
        std::fs::write(&plugin, b"not loaded during discovery").unwrap();
        let session = super::super::fixtures::session();

        let root = plugin.parent().unwrap().to_path_buf();
        let found = session.installed_clap_files(&[root]);

        assert!(found.contains(&plugin), "discovered files: {found:?}");
    }

    #[test]
    fn only_a_slot_that_names_a_file_is_hosted() {
        let mut project = Project::new("Hosted", 48_000.0);
        let track = project.add_instrument_track("Lead", "auris.synth.pulse");
        let built_in = project.add_effect(Some(track), "auris.dsp.gain").unwrap();
        let hosted = project
            .add_hosted_effect(
                Some(track),
                "clap:studio.auris.test.gain",
                AssetPath::external("/plugins/test.clap"),
            )
            .unwrap();

        let found = hosted_slots(&project, |stored, _, _| {
            stored.resolve_for_automatic_access(None)
        });
        assert!(!found.contains_key(&built_in));
        assert_eq!(found.len(), 1);
        assert_eq!(found[&hosted].clap_id, "studio.auris.test.gain");
    }

    #[test]
    fn a_network_plugin_named_by_a_document_is_not_loaded_automatically() {
        let mut project = Project::new("Hosted", 48_000.0);
        let hosted = project
            .add_hosted_effect(
                None,
                "clap:studio.auris.test.gain",
                AssetPath::external(r"\\server\share\test.clap"),
            )
            .unwrap();

        assert!(
            !hosted_slots(&project, |stored, _, _| stored
                .resolve_for_automatic_access(None))
            .contains_key(&hosted)
        );
    }

    #[test]
    fn packaged_clap_uses_its_id_and_keeps_the_documents_original_reference() {
        let scratch = super::super::fixtures::Scratch::new("packaged-clap");
        let mut session = super::super::fixtures::session();
        let library = fixture_library();
        let info = library
            .plugins()
            .unwrap()
            .into_iter()
            .find(|info| info.clap_id == FIXTURE_ID)
            .unwrap();
        let file = scratch.join("bundled.clap");
        session
            .hosted
            .bundled
            .insert(info.clap_id.clone(), (info.clone(), file.clone()));
        session.hosted.libraries.insert(file, library);
        let original = AssetPath::external(r"\\different-computer\CLAP\Gain.clap");
        let slot = session
            .project
            .add_hosted_effect(None, info.auris_id(), original.clone())
            .unwrap();
        session.rebuild_graph();
        assert_eq!(session.hosted_name(slot), Some(info.name.as_str()));
        session.set_param(
            crate::ParamTarget::Effect {
                track: None,
                slot,
                param: ParamId(0),
            },
            0.75,
        );
        session.collect_hosted_state().unwrap();
        let effect = &session.project.master.effects[0];
        assert_eq!(effect.file.as_ref(), Some(&original));
        assert!(
            effect
                .state
                .hosted_bytes()
                .is_some_and(|bytes| !bytes.is_empty())
        );
        assert!(session.take_blocked_plugin().is_none());
    }

    #[test]
    fn a_rebuild_while_the_old_effect_is_still_out_makes_a_second_instance() {
        // The case the whole pair exists for: the engine has not handed the previous graph back,
        // so the plugin that is rendering cannot be activated again.
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();

        let first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        assert!(slot.live.is_some());
        assert!(slot.spare.is_none(), "nothing has been freed yet");

        let second = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("second");
        assert!(
            slot.spare.is_some(),
            "the outgoing instance is kept, not dropped, because its effect is still rendering"
        );

        drop(first);
        drop(second);
    }

    #[test]
    fn a_slot_settles_back_to_one_instance_once_the_graph_comes_home() {
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();

        let first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        drop(first); // the engine returned the graph and it was dropped

        let second = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("second");
        assert!(
            slot.spare.is_none(),
            "a freed instance is reused rather than added to"
        );
        drop(second);
    }

    #[test]
    fn a_handover_is_pending_only_while_both_instances_are_out() {
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();
        let mut graveyard = Vec::new();
        assert!(
            !slot.handover_pending(),
            "nothing to wait for before the first build"
        );

        let first = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("first");
        assert!(
            !slot.handover_pending(),
            "the second instance is needed whatever the wait: the first is still playing"
        );
        let second = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("second");
        assert!(
            slot.handover_pending(),
            "both halves out: building now would load a third instance"
        );

        drop(first);
        assert!(!slot.handover_pending(), "the spare came home");
        let third = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("third");
        assert!(graveyard.is_empty(), "the spare was reused, not parked");
        drop(second);
        drop(third);
    }

    #[test]
    fn reclaim_parks_an_in_flight_spare_before_replacing_it() {
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();
        let mut graveyard = Vec::new();

        let first = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("first");
        let second = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("second");
        drop(second);

        let third = slot
            .take_effect(&library, &state, &prepare(), &mut graveyard)
            .expect("third");
        assert_eq!(
            graveyard.len(),
            1,
            "the first instance still has its rendering half and must be parked"
        );

        drop(first);
        assert!(graveyard[0].release());
        drop(third);
    }

    #[test]
    fn a_handover_carries_the_plugins_own_state_across() {
        // A preset loaded inside the plugin is not in the document, and a rebuild must not lose
        // it. The fixture's state *is* its gain, so this is visible in the audio.
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();

        let mut first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        first.set_param(ParamId(0), 0.5);
        assert_eq!(render(&mut first, 1.0), 0.5);
        drop(first);

        let mut second = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("second");
        assert_eq!(
            render(&mut second, 1.0),
            0.5,
            "the new instance must start where the old one left off"
        );
    }

    #[test]
    fn a_handover_aborts_when_the_outgoing_instance_cannot_save() {
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();

        // Keep the rendering half alive so the rebuild really needs a second instance and must
        // serialize the first. Falling back to the second instance's default here changes the
        // audible preset without changing the document.
        let first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        slot.live
            .as_mut()
            .expect("the outgoing instance")
            .load_state(&REFUSE_STATE_SAVE)
            .expect("the fixture accepts its failure sentinel");

        let error = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect_err("the incoming instance must not start from a factory default");
        assert!(matches!(error, ClapError::State { saving: true, .. }));
        assert!(
            slot.live.is_some(),
            "the outgoing instance remains authoritative"
        );
        drop(first);
    }

    #[test]
    fn reusing_the_live_instance_does_not_reload_stale_document_state() {
        let library = fixture_library();
        let mut slot = slot();
        let mut state = PluginState::empty();
        state.set_hosted_bytes(&0.25f32.to_le_bytes());

        let mut first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        first.set_param(ParamId(0), 0.5);
        assert_eq!(render(&mut first, 1.0), 0.5);
        drop(first);

        let mut second = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("second");
        assert_eq!(
            render(&mut second, 1.0),
            0.5,
            "the returned live instance is newer than the saved document snapshot"
        );
    }

    #[test]
    fn the_document_wins_over_the_patch() {
        // The other direction: what the user automated is in the document's parameter map, and a
        // patch that disagrees must not overwrite it.
        let library = fixture_library();
        let mut slot = slot();

        let mut patched = PluginState::empty();
        patched.set_hosted_bytes(&0.25f32.to_le_bytes());
        patched.params.insert("clap.4242".into(), 2.0);

        let mut effect = slot
            .take_effect(&library, &patched, &prepare(), &mut Vec::new())
            .expect("built");
        assert_eq!(render(&mut effect, 0.5), 1.0, "gain 2.0 from the document");
    }

    #[test]
    fn a_slot_that_leaves_the_project_is_forgotten() {
        let mut hosted = HostedPlugins::default();
        hosted.libraries.insert(
            PathBuf::from("/auris/testkit/test-gain.clap"),
            fixture_library(),
        );

        let mut project = Project::new("Hosted", 48_000.0);
        let track = project.add_instrument_track("Lead", "auris.synth.pulse");
        let slot = project
            .add_hosted_effect(
                Some(track),
                "clap:studio.auris.test.gain",
                AssetPath::external("/auris/testkit/test-gain.clap"),
            )
            .unwrap();

        let placed = hosted.place(&project, &prepare(), &mut PluginTrust::default());
        assert_eq!(placed.len(), 1);
        assert!(hosted.slots.contains_key(&slot));
        drop(placed);

        project.remove_effect(slot);
        let placed = hosted.place(&project, &prepare(), &mut PluginTrust::default());
        assert!(placed.is_empty());
        assert!(
            !hosted.slots.contains_key(&slot),
            "an instance nobody can reach is an instance nobody can free"
        );
    }

    #[test]
    fn an_instance_let_go_mid_flight_is_parked_until_its_effect_comes_home() {
        // Dropping a `ClapPlugin` whose effect is still in the engine's graph does not free it:
        // clack answers that drop by leaking the instance. So a slot leaving while its effect is
        // still out has to park its instances, and only a sweep after the effect has come home
        // may drop them for real.
        let mut hosted = HostedPlugins::default();
        hosted.libraries.insert(
            PathBuf::from("/auris/testkit/test-gain.clap"),
            fixture_library(),
        );

        let mut project = Project::new("Hosted", 48_000.0);
        let track = project.add_instrument_track("Lead", "auris.synth.pulse");
        let slot = project
            .add_hosted_effect(
                Some(track),
                "clap:studio.auris.test.gain",
                AssetPath::external("/auris/testkit/test-gain.clap"),
            )
            .unwrap();

        let first = hosted.place(&project, &prepare(), &mut PluginTrust::default());
        assert_eq!(first.len(), 1);

        // The slot leaves the project while `first` — the engine's graph — is still alive.
        project.remove_effect(slot);
        let second = hosted.place(&project, &prepare(), &mut PluginTrust::default());
        assert!(second.is_empty());
        assert_eq!(
            hosted.retiring.len(),
            1,
            "the live instance is parked, not dropped"
        );
        hosted.sweep_retired();
        assert_eq!(
            hosted.retiring.len(),
            1,
            "and stays parked while its effect is still out"
        );

        // The engine hands the old graph back and it is dropped off the audio thread.
        drop(first);
        hosted.sweep_retired();
        assert!(
            hosted.retiring.is_empty(),
            "freed once its effect came home"
        );
    }

    #[test]
    fn an_unrelated_undo_keeps_the_hosted_slot_alive() {
        // Undo restores a variant of the same document, whose slot ids still name the same
        // plugins. Clearing the slots on every document swap — as undo once did — dropped a
        // live instance whose effect was still in the engine's graph (a leak, see above) and
        // threw away plugin-internal state the undo was never aimed at.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .expect("the fixture is in the library");
        assert_eq!(session.hosted.slots.len(), 1);

        session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session.undo();
        assert_eq!(
            session.hosted.slots.len(),
            1,
            "an unrelated undo must not evict the slot"
        );
    }

    /// A session with the fixture already open, standing in for a `.clap` on disk.
    fn session_with_fixture() -> (super::Session, PathBuf) {
        let mut session = super::super::fixtures::session();
        let file = PathBuf::from("/auris/testkit/test-gain.clap");
        session
            .hosted
            .libraries
            .insert(file.clone(), fixture_library());
        (session, file)
    }

    /// The same, with the instrument fixture open as a second file.
    fn session_with_instrument() -> (super::Session, PathBuf) {
        let mut session = super::super::fixtures::session();
        let file = PathBuf::from("/auris/testkit/test-tone.clap");
        session
            .hosted
            .libraries
            .insert(file.clone(), instrument_library());
        (session, file)
    }

    #[test]
    fn only_midi_only_instruments_are_reported_untuned_after_a_scale_change() {
        use crate::prelude::TuningPreset;
        use auris_clap::testkit::{MIDI_TONE_ID, midi_instrument_library};

        let (mut session, file) = session_with_instrument();
        let midi_file = PathBuf::from("/auris/testkit/test-midi-tone.clap");
        session
            .hosted
            .libraries
            .insert(midi_file.clone(), midi_instrument_library());
        let expressive = session.add_default_instrument_track("CLAP + MIDI").unwrap();
        let midi = session.add_default_instrument_track("MIDI only").unwrap();
        session
            .set_hosted_instrument(expressive, &file, TONE_ID)
            .unwrap();
        session
            .set_hosted_instrument(midi, &midi_file, MIDI_TONE_ID)
            .unwrap();
        assert!(session.tracks_playing_untuned().is_empty());
        session.set_tuning_preset(TuningPreset::Edo(31)).unwrap();
        assert_eq!(session.tracks_playing_untuned(), [midi]);
        session.undo().unwrap();
        assert!(session.tracks_playing_untuned().is_empty());
        session.redo().unwrap();
        assert_eq!(session.tracks_playing_untuned(), [midi]);
    }

    #[test]
    fn agent_hosted_controls_change_rendered_audio_and_undo_as_one_batch() {
        use crate::live_agent::{Command, InstrumentControl};

        let (mut session, file) = session_with_instrument();
        let effect_file = PathBuf::from("/auris/testkit/test-gain.clap");
        session
            .hosted
            .libraries
            .insert(effect_file.clone(), fixture_library());
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Note", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER * 3),
            )
            .unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &effect_file, FIXTURE_ID)
            .unwrap();
        let render = |session: &mut super::Session| {
            session
                .render_job()
                .render(
                    &auris_engine::OfflineOptions::whole_project(),
                    &mut auris_engine::RenderProgress::default(),
                )
                .unwrap()
                .channel_rms(0)
        };
        let original = render(&mut session);
        session.forget_history();
        let before = session.project().clone();
        let instrument_key = session.instrument_descriptors(track)[0].key.to_string();
        let preview: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(
                    serde_json::from_value(serde_json::json!({
                        "action":"sound_design","operation":{"kind":"preview_instrument",
                            "track":track.0,"pitch":60,"hold_ms":200,"tail_ms":100,
                            "edits":[{"param":instrument_key,"value":0.5}]
                        }
                    }))
                    .unwrap(),
                )
                .unwrap(),
        )
        .unwrap();
        let peak_delta = preview["delta_from_baseline"]["peak_db"].as_f64().unwrap();
        assert!(
            (peak_delta - 20.0 * 0.5_f64.log10()).abs() < 0.01,
            "{preview}"
        );
        assert_eq!(session.project(), &before);
        assert!(session.undo().is_none());
        assert!((render(&mut session) / original - 1.0).abs() < 1e-4);
        let edit = || Command::SetInstrumentParams {
            expected_revision: None,
            edits: vec![InstrumentControl {
                track: track.0,
                param: instrument_key.clone(),
                value: crate::live_agent::ControlValue::Number(0.5),
            }],
        };
        session.agent_command(edit()).unwrap();
        session.agent_command(edit()).unwrap();
        assert!((render(&mut session) / original - 0.5).abs() < 1e-4);
        session.undo().unwrap();
        assert_eq!(session.project(), &before);
        assert!(session.undo().is_none());
        let effect_key = session.effect_descriptors(slot)[0].key.to_string();
        let edit = || Command::MixerGraph {
            operation: crate::mixer_graph::commands::GraphAction::SetParameter {
                node: format!("effect:{}", slot.0),
                param: effect_key.clone(),
                value: 0.25,
            },
        };
        session.agent_command(edit()).unwrap();
        session.agent_command(edit()).unwrap();
        assert!((render(&mut session) / original - 0.25).abs() < 1e-4);
        session.undo().unwrap();
        assert_eq!(session.project(), &before);
        assert!(session.undo().is_none());
    }

    #[test]
    fn agent_instrument_batch_refuses_read_only_controls_before_any_edit() {
        use crate::live_agent::{Command, InstrumentControl};

        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        session.forget_history();
        let before = session.project().clone();
        let descriptors = session.instrument_descriptors(track);
        let read: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::InspectInstrument {
                    track: track.0,
                    offset: 0,
                })
                .unwrap(),
        )
        .unwrap();
        assert_eq!(read["parameters"][1]["read_only"], true);
        assert_eq!(read["parameters"][0]["read_only"], false);
        assert_eq!(read["parameters"][0]["value_domain"], "native");
        let result = session.agent_command(Command::SetInstrumentParams {
            expected_revision: None,
            edits: vec![
                InstrumentControl {
                    track: track.0,
                    param: descriptors[0].key.to_string(),
                    value: crate::live_agent::ControlValue::Number(0.25),
                },
                InstrumentControl {
                    track: track.0,
                    param: descriptors[1].key.to_string(),
                    value: crate::live_agent::ControlValue::Number(12.0),
                },
            ],
        });
        assert!(
            result
                .as_ref()
                .is_err_and(|error| error.contains("read-only")),
            "{result:?}"
        );
        assert_eq!(session.project(), &before);
        assert!(session.undo().is_none());
        let target = crate::ParamTarget::Instrument {
            track,
            param: descriptors[1].id,
        };
        session.set_param(target, 12.0);
        assert!(!session.set_automation_point(target, Ticks::ZERO, 12.0));
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn agent_effect_refuses_read_only_controls_without_history() {
        let (mut session, file) = session_with_fixture();
        let slot = session.add_hosted_effect(None, &file, FIXTURE_ID).unwrap();
        let descriptors = session.effect_descriptors(slot);
        session.forget_history();
        let before = session.project().clone();
        let read: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(crate::live_agent::Command::MixerGraph {
                    operation: crate::mixer_graph::commands::GraphAction::Parameters {
                        node: format!("effect:{}", slot.0),
                        offset: 0,
                        limit: None,
                    },
                })
                .unwrap(),
        )
        .unwrap();
        assert_eq!(read["parameters"][1]["read_only"], true);
        let result = session.agent_command(crate::live_agent::Command::MixerGraph {
            operation: crate::mixer_graph::commands::GraphAction::SetParameter {
                node: format!("effect:{}", slot.0),
                param: descriptors[1].key.to_string(),
                value: 1.0,
            },
        });
        assert!(
            result
                .as_ref()
                .is_err_and(|error| error.contains("read-only")),
            "{result:?}"
        );
        assert_eq!(session.project(), &before);
        assert!(session.undo().is_none());
    }

    #[test]
    fn a_native_plugin_edit_invalidates_rendered_spectrogram_revision() {
        for instrument in [false, true] {
            let (mut session, file) = if instrument {
                session_with_instrument()
            } else {
                session_with_fixture()
            };
            let track = session.add_default_instrument_track("Lead").unwrap();
            let which = if instrument {
                session
                    .set_hosted_instrument(track, &file, TONE_ID)
                    .unwrap();
                PluginWindow::Instrument(track)
            } else {
                PluginWindow::Effect(
                    session
                        .add_hosted_effect(Some(track), &file, FIXTURE_ID)
                        .unwrap(),
                )
            };
            session.poll();
            session.forget_history();
            let document = session.project.clone();
            let revision = session.revision();
            session
                .hosted
                .window_slot(which)
                .and_then(HostedSlot::plugin_mut)
                .unwrap()
                .pretend_the_state_changed();
            assert_eq!(session.revision(), revision);

            session.poll();
            assert_ne!(
                session.revision(),
                revision,
                "a native sound edit must invalidate a rendered spectrum for {which:?}"
            );
            assert_eq!(session.project, document);
            assert!(session.is_dirty());
            assert!(!session.can_undo());
            let changed = session.revision();
            session.poll();
            assert_eq!(session.revision(), changed, "a quiet poll is not an edit");
        }
    }

    #[test]
    fn balance_settles_native_setup_notifications_before_capture() {
        let (mut session, track) = session_with_instrument_score();
        session
            .hosted
            .window_slot(PluginWindow::Instrument(track))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .pretend_the_state_changed();
        let before = session.revision();
        let job = session.begin_balance_levels_job();
        assert_ne!(
            session.revision(),
            before,
            "setup requests were not consumed"
        );
        let settled = session.revision();
        session.poll();
        assert_eq!(session.revision(), settled);
        let result = job
            .run(&mut auris_engine::RenderProgress::default())
            .unwrap();
        assert!(matches!(
            session.continue_composed_balance(result),
            Ok(crate::ComposeBalanceStep::Pending(_))
        ));
    }

    #[test]
    fn balance_rejects_unpolled_native_edits_after_rendering() {
        let (mut session, track) = session_with_instrument_score();
        let result = session
            .begin_balance_levels_job()
            .run(&mut auris_engine::RenderProgress::default())
            .unwrap();
        let before = session.project().clone();
        let revision = session.revision();
        session
            .hosted
            .window_slot(PluginWindow::Instrument(track))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .pretend_the_state_changed();
        assert_eq!(session.revision(), revision, "no window tick has run yet");
        assert!(matches!(
            session.continue_composed_balance(result),
            Err(SessionError::StaleBalance)
        ));
        assert_eq!(session.project(), &before);
    }

    fn session_with_instrument_score() -> (super::Session, TrackId) {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session
            .add_note(clip, auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        session.poll();
        session.forget_history();
        (session, track)
    }

    fn change_native_instrument_level(
        session: &mut super::Session,
        track: TrackId,
        level: f32,
    ) -> Vec<u8> {
        let plugin = session
            .hosted
            .window_slot(PluginWindow::Instrument(track))
            .and_then(HostedSlot::plugin_mut)
            .unwrap();
        let before = plugin.save_state().unwrap();
        let changed = level.to_le_bytes().to_vec();
        assert_ne!(
            before, changed,
            "the fixture must actually change its sound"
        );
        plugin.load_state(&changed).unwrap();
        plugin.pretend_the_state_changed();
        assert_eq!(plugin.save_state().unwrap(), changed);
        changed
    }

    #[test]
    fn conversion_undo_restores_a_native_instrument_edit() {
        let (mut session, track) = session_with_instrument_score();
        let document = session.project.clone();
        let changed = change_native_instrument_level(&mut session, track, 0.25);
        session.poll();
        assert_eq!(
            session.project, document,
            "the native edit is not saved yet"
        );

        session.convert_track_to_audio(track).unwrap();
        assert!(
            session
                .project
                .track(track)
                .unwrap()
                .kind
                .as_audio()
                .is_some()
        );
        assert_eq!(session.undo(), Some(Edit::ConvertTrackToAudio));
        assert_eq!(
            session
                .hosted
                .save_instrument_state(track)
                .unwrap()
                .unwrap(),
            changed,
            "undo must restore the preset that was heard before conversion"
        );
        assert!(
            !session.can_undo(),
            "conversion must add exactly one undo step"
        );
    }

    #[test]
    fn conversion_rejects_a_native_instrument_edit_before_landing() {
        let (mut session, track) = session_with_instrument_score();
        let result = session
            .convert_track_job(track)
            .unwrap()
            .render(&mut |_| {}, &std::sync::atomic::AtomicBool::new(false))
            .unwrap();
        let document = session.project.clone();
        let changed = change_native_instrument_level(&mut session, track, 0.25);
        session.poll();
        assert_eq!(
            session.project, document,
            "the native edit is not saved yet"
        );

        assert!(
            matches!(
                session.land_track_conversion(result),
                Err(SessionError::TrackConversion(_))
            ),
            "a pending render must not replace a newer native preset"
        );
        assert_eq!(session.project, document);
        assert_eq!(
            session
                .hosted
                .save_instrument_state(track)
                .unwrap()
                .unwrap(),
            changed
        );
        assert!(!session.can_undo());
    }

    #[test]
    fn a_native_instrument_edit_changes_only_its_drum_analysis_key_after_poll() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_drum_track("Kit").unwrap();
        let other = session.add_default_drum_track("Other kit").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        session.poll();
        let before = session.drum_analysis_source_key(track).unwrap();
        let unrelated = session.drum_analysis_source_key(other).unwrap();
        session
            .hosted
            .window_slot(PluginWindow::Instrument(track))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .pretend_the_state_changed();
        assert_eq!(session.drum_analysis_source_key(track), Some(before));
        session.poll();
        let changed = session.drum_analysis_source_key(track).unwrap();
        assert_ne!(changed, before);
        assert_eq!(session.drum_analysis_source_key(other), Some(unrelated));
        session.poll();
        assert_eq!(session.drum_analysis_source_key(track), Some(changed));
    }

    #[test]
    fn a_hosted_instrument_replaces_what_plays_a_track_and_not_the_part() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::project::Note::new(60, Ticks::ZERO, Ticks::QUARTER),
            )
            .unwrap();

        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .expect("the fixture is in the library");

        let inner = session
            .project
            .track(track)
            .and_then(|track| track.kind.as_instrument())
            .expect("still an instrument track");
        assert_eq!(inner.instrument_id, "clap:studio.auris.test.tone");
        assert!(inner.is_hosted());
        assert_eq!(inner.clips.len(), 1, "the part is not the instrument");

        // Non-empty is proof the plugin was really built and placed.
        assert_eq!(session.hosted_instrument_parameters(track).len(), 4);
        assert_eq!(session.hosted_instrument_name(track), Some("Test Tone"));
        assert_eq!(
            session.instrument_descriptors(track).len(),
            4,
            "and the plugin editor finds them by asking about the track"
        );

        // And a parameter of it can be described, which is what makes its sliders draggable
        // rather than merely visible.
        let target = crate::param::ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        let descriptor = session
            .descriptor_for(target)
            .expect("a hosted instrument parameter must be describable");
        assert_eq!(descriptor.name, "Level");
        session.set_param(target, 0.25);
        assert_eq!(session.param_value(target, &descriptor), 0.25);
    }

    #[test]
    fn a_hosted_drum_instrument_supplies_its_editor_lane_names() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_drum_track("Kit").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();

        let map = session.suggested_drum_map(track).unwrap();
        assert_eq!(
            map.lanes
                .iter()
                .map(|lane| (lane.note, lane.name.as_str()))
                .collect::<Vec<_>>(),
            [(36, "Fixture Kick"), (38, "Fixture Snare")]
        );
        assert!(map.voices.is_empty(), "names do not invent generator roles");
    }

    #[test]
    fn replacing_a_hosted_instrument_removes_its_old_automation() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let target = crate::param::ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        assert!(session.set_automation_point(target, Ticks::ZERO, 0.25));
        assert!(session.is_automated(target));

        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();

        assert!(!session.is_automated(target));
    }

    #[test]
    fn a_hosted_instrument_actually_plays_the_notes() {
        // The whole point, end to end: a note in the document, through the session's own graph
        // build, into a third-party plugin, and back out as samples.
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::project::Note::new(60, Ticks::ZERO, Ticks::from_beats(2.0)),
            )
            .unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();

        let rendered = session
            .render_job()
            .render(
                &auris_engine::OfflineOptions::whole_project(),
                &mut auris_engine::RenderProgress::default(),
            )
            .expect("render");
        assert!(
            rendered.peak() > 0.5,
            "the fixture holds the note's velocity while it sounds, so silence means the notes \
             never arrived"
        );
    }

    #[test]
    fn a_headless_session_keeps_one_instance_across_many_edits() {
        // A headless session has no audio thread, so nothing ever takes the graphs it sends and
        // hands them back. Left in the queue, every graph kept its plugins' rendering halves out,
        // and every edit after that instantiated each hosted plugin again — Surge XT once per
        // track per `add_clip`, none of them ever freed (#147).
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        for bar in 0..12u32 {
            session
                .add_midi_clip(
                    track,
                    "Bar",
                    Ticks::from_beats(f64::from(bar) * 4.0),
                    Ticks::from_beats(4.0),
                )
                .unwrap();
        }

        let slot = &session.hosted.instruments[&track];
        assert!(slot.live.is_some(), "the track still has its plugin");
        assert!(
            slot.spare.is_none(),
            "with the previous graph handed back, the live instance is reused, not doubled"
        );
        assert!(
            session.hosted.retiring.is_empty(),
            "{} instances were left waiting for graphs that never come home",
            session.hosted.retiring.len()
        );
    }

    #[test]
    fn a_track_that_goes_back_to_a_built_in_lets_its_plugin_go() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        assert!(session.hosted.instruments.contains_key(&track));

        session
            .set_track_instrument(track, "auris.synth.chiptune")
            .unwrap();
        session.rebuild_graph();
        assert!(
            !session.hosted.instruments.contains_key(&track),
            "an instance nobody can reach is an instance nobody can free"
        );
        assert_eq!(session.hosted_instrument_name(track), None);
    }

    #[test]
    fn a_hosted_plugin_that_declares_a_sidechain_port_is_offered_a_source() {
        // The fixture declares one; the built-in reverb does not. A frontend draws the picker off
        // this answer, and it has to come from the *plugin* — the registry has never heard of a
        // hosted one, and two slots can hold the same plugin out of two different files.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let hosted = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .expect("the fixture is in the library");
        let built_in = session.add_effect(Some(track), "auris.fx.reverb").unwrap();

        assert!(session.effect_wants_sidechain(Some(track), hosted));
        assert!(!session.effect_wants_sidechain(Some(track), built_in));
    }

    #[test]
    fn saving_captures_what_a_hosted_instrument_did_to_itself() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();

        session.collect_hosted_state().unwrap();
        let stored = session
            .project
            .track(track)
            .and_then(|track| track.kind.as_instrument())
            .expect("an instrument track")
            .instrument_state
            .hosted_bytes()
            .expect("a hosted track must carry its plugin's state after a save");
        assert_eq!(
            stored,
            1.0f32.to_le_bytes(),
            "the fixture's state is its level, which starts at unity"
        );
    }

    #[test]
    fn a_hosted_effect_goes_into_the_chain_and_is_really_instantiated() {
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();

        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .expect("the fixture is in the library");

        let stored = &session.project.track(track).unwrap().mixer.effects[0];
        assert_eq!(stored.id, slot);
        assert_eq!(stored.effect_id, "clap:studio.auris.test.gain");
        assert_eq!(stored.file, Some(AssetPath::external(&file)));
        assert!(stored.is_hosted());

        // Empty until the plugin exists, so a non-empty list is proof it was built and placed.
        let params = session.hosted_parameters(slot);
        assert_eq!(
            params.len(),
            5,
            "the fixture's gain and its four reports back about what the host did"
        );
        assert_eq!(params[0].key, "clap.4242");

        // And the parameter panel finds it by the same route every other parameter takes.
        let descriptor = session
            .descriptor_for(crate::param::ParamTarget::Effect {
                track: Some(track),
                slot,
                param: ParamId(0),
            })
            .expect("a hosted parameter must be describable");
        assert_eq!(descriptor.name, "Gain");
    }

    #[test]
    fn a_hosted_parameter_can_actually_be_moved() {
        // Describing one and being able to *write* one were two different lookups, and only the
        // first knew about hosted plugins. The second went to the registry for the key to store
        // the value under, got nothing, and returned — so the window drew thirteen sliders that
        // could not be dragged.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();
        let target = crate::param::ParamTarget::Effect {
            track: Some(track),
            slot,
            param: ParamId(0),
        };
        let descriptor = session.descriptor_for(target).unwrap();

        session.set_param(target, 0.25);
        assert_eq!(session.param_value(target, &descriptor), 0.25);
        assert_eq!(
            session.project.track(track).unwrap().mixer.effects[0]
                .state
                .params
                .get("clap.4242"),
            Some(&0.25),
            "the value has to land under the plugin's own key, or a save loses it"
        );
    }

    #[test]
    fn a_plugin_the_file_does_not_hold_costs_no_undo_step() {
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let before = super::super::fixtures::undo_depth(&mut session);

        let error = session
            .add_hosted_effect(Some(track), &file, "com.example.nothing")
            .unwrap_err();
        assert!(error.to_string().contains("com.example.nothing"));

        assert!(
            session
                .project
                .track(track)
                .unwrap()
                .mixer
                .effects
                .is_empty()
        );
        assert_eq!(super::super::fixtures::undo_depth(&mut session), before);
    }

    #[test]
    fn saving_captures_what_the_plugin_did_to_itself() {
        // The document's parameter map is kept in step as the user edits. The plugin's own state
        // is not, and cannot be — so a save has to go and ask for it.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();

        session.collect_hosted_state().unwrap();
        let stored = session.project.track(track).unwrap().mixer.effects[0]
            .state
            .hosted_bytes()
            .expect("a hosted slot must carry its plugin's state after a save");
        assert_eq!(
            stored,
            1.0f32.to_le_bytes(),
            "the fixture's state is its gain, which starts at unity"
        );
        assert_eq!(session.hosted_parameters(slot).len(), 5);
    }

    #[test]
    fn a_failed_effect_state_save_is_reported_without_a_partial_document_update() {
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let first = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();
        let refusing = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();

        let old_first = 0.25f32.to_le_bytes();
        let old_refusing = 0.5f32.to_le_bytes();
        let effects = &mut session.project.track_mut(track).unwrap().mixer.effects;
        effects
            .iter_mut()
            .find(|slot| slot.id == first)
            .unwrap()
            .state
            .set_hosted_bytes(&old_first);
        effects
            .iter_mut()
            .find(|slot| slot.id == refusing)
            .unwrap()
            .state
            .set_hosted_bytes(&old_refusing);

        session
            .hosted
            .window_slot(PluginWindow::Effect(first))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .load_state(&0.75f32.to_le_bytes())
            .unwrap();
        session
            .hosted
            .window_slot(PluginWindow::Effect(refusing))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .load_state(&REFUSE_STATE_SAVE)
            .unwrap();

        let before = session.project.clone();
        let error = session.collect_hosted_state().unwrap_err();
        assert!(matches!(
            error,
            SessionError::Clap(ClapError::State { saving: true, .. })
        ));
        assert_eq!(
            session.project, before,
            "a later refusal must not commit an earlier plugin's newer opaque bytes"
        );
    }

    #[test]
    fn a_failed_instrument_state_save_is_reported_without_stale_success() {
        let (mut session, file) = session_with_instrument();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_hosted_instrument(track, &file, TONE_ID)
            .unwrap();
        let old = 0.25f32.to_le_bytes();
        session
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_instrument_mut())
            .unwrap()
            .instrument_state
            .set_hosted_bytes(&old);
        session
            .hosted
            .window_slot(PluginWindow::Instrument(track))
            .and_then(HostedSlot::plugin_mut)
            .unwrap()
            .load_state(&REFUSE_STATE_SAVE)
            .unwrap();

        let before = session.project.clone();
        let error = session.collect_hosted_state().unwrap_err();
        assert!(matches!(
            error,
            SessionError::Clap(ClapError::State { saving: true, .. })
        ));
        assert_eq!(session.project, before);
    }

    #[test]
    fn a_plugins_own_window_is_opened_and_closed_by_the_slot_it_sits_in() {
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();
        let which = PluginWindow::Effect(slot);

        assert!(session.plugin_window_exists(which));
        assert!(!session.plugin_window_is_open(which));

        session.set_plugin_window_open(which, true).expect("opens");
        assert!(session.plugin_window_is_open(which));

        session
            .set_plugin_window_open(which, false)
            .expect("closes");
        assert!(!session.plugin_window_is_open(which));
    }

    #[test]
    fn only_an_explicit_open_request_raises_an_existing_clap_editor() {
        use auris_clap::testkit::gui_step;
        let (mut session, file) = session_with_fixture();
        let slot = session.add_hosted_effect(None, &file, FIXTURE_ID).unwrap();
        let which = PluginWindow::Effect(slot);
        session.set_plugin_window_open(which, true).unwrap();
        session.poll();
        let calls = session
            .hosted
            .window_slot(which)
            .unwrap()
            .plugin_mut()
            .unwrap()
            .value(ParamId(3))
            .unwrap() as u32;
        assert_eq!(calls & gui_step::RAISED, 0, "polling must not steal focus");

        session.set_plugin_window_open(which, true).unwrap();
        let calls = session
            .hosted
            .window_slot(which)
            .unwrap()
            .plugin_mut()
            .unwrap()
            .value(ParamId(3))
            .unwrap() as u32;
        assert_ne!(calls & gui_step::RAISED, 0);
        assert_eq!(calls & (gui_step::HIDDEN | gui_step::DESTROYED), 0);
        assert!(session.plugin_window_is_open(which));
    }

    #[test]
    fn a_track_with_no_hosted_plugin_offers_no_window() {
        // What the button is drawn from. A built-in instrument has parameters and no window, and
        // asking for one has to be an answer rather than a panic.
        let mut session = super::super::fixtures::session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let which = PluginWindow::Instrument(track);

        assert!(!session.plugin_window_exists(which));
        assert!(!session.plugin_window_is_open(which));
        assert!(session.set_plugin_window_open(which, true).is_err());
    }

    #[test]
    fn a_window_the_user_closed_stops_the_slot_claiming_it_is_open() {
        // Otherwise the button that opens it does nothing the next time it is pressed: the slot
        // still thinks the window is up, so it asks for nothing, and the plugin — which threw its
        // window away — draws nothing.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();
        let which = PluginWindow::Effect(slot);
        session.set_plugin_window_open(which, true).unwrap();

        session
            .hosted
            .window_slot(which)
            .and_then(|slot| slot.plugin_mut())
            .expect("a built instance")
            .pretend_the_window_closed(true);

        session.poll();
        assert!(!session.plugin_window_is_open(which));
    }

    #[test]
    fn an_open_window_follows_the_instance_that_answers_for_the_slot() {
        // The one thing the two-instance handover could get wrong that nothing else would notice:
        // a window drawn by one instance beside a parameter panel reading the other. The rebuild
        // below is the rapid kind — the first effect is still out — which is exactly the case that
        // makes a second instance.
        let library = fixture_library();
        let mut slot = slot();
        let state = PluginState::empty();

        let first = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("first");
        slot.editor = true;
        slot.settle_editor(None).expect("opens");
        assert!(slot.live.as_ref().unwrap().gui_is_open());

        let second = slot
            .take_effect(&library, &state, &prepare(), &mut Vec::new())
            .expect("second");
        assert!(slot.spare.is_some(), "the handover really did make a pair");
        slot.settle_editor(None).expect("moves");

        assert!(
            slot.live.as_ref().unwrap().gui_is_open(),
            "the window belongs to whichever instance the slot now answers with"
        );
        assert!(
            !slot.spare.as_ref().unwrap().gui_is_open(),
            "and to no other, or the plugin has two windows open onto one slot"
        );

        drop(first);
        drop(second);
    }

    #[test]
    fn a_hosted_parameter_reads_back_what_the_plugin_says_rather_than_a_default() {
        // What the plugin's own window made visible: Surge XT showed Delay with a feedback of
        // 50 %, and the panel beside it showed thirteen zeros. The panel only ever knew what Auris
        // itself had written into the document, and Auris had written nothing — so every control
        // fell back to a default the plugin had long since moved away from.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        // Placed on the project rather than through the command, so the patch below is in place
        // before the plugin is built for the first time — which is how a saved project arrives.
        let slot = session
            .project
            .add_hosted_effect(
                Some(track),
                "clap:studio.auris.test.gain",
                AssetPath::external(&file),
            )
            .unwrap();
        session.project.tracks[0].mixer.effects[0]
            .state
            .set_hosted_bytes(&0.25f32.to_le_bytes());
        session.rebuild_graph();

        let target = crate::param::ParamTarget::Effect {
            track: Some(track),
            slot,
            param: ParamId(0),
        };
        // Drawing the panel is what reads the plugin, so this is the call a frontend makes first.
        let descriptors = session.effect_descriptors(slot);
        let descriptor = descriptors[0].clone();
        assert_eq!(
            descriptor.default, 1.0,
            "or a default could be mistaken for an answer"
        );
        assert_eq!(
            session.param_value(target, &descriptor),
            0.25,
            "the patch's value, which is in the plugin and nowhere else"
        );

        // And what the user set in Auris still beats it, which is the same order state is
        // restored in — a drag that lost to the patch would spring back under the pointer.
        session.set_param(target, 2.0);
        assert_eq!(session.param_value(target, &descriptor), 2.0);
    }

    #[test]
    fn a_preset_loaded_inside_a_plugin_puts_the_unsaved_mark_back() {
        // A plugin's own window is a way of editing the project that the session never sees. The
        // plugin says so by setting one flag, and until that flag was read the title bar said
        // saved, autosave wrote nothing, and an afternoon inside Surge XT could be closed away.
        let (mut session, file) = session_with_fixture();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session
            .add_hosted_effect(Some(track), &file, FIXTURE_ID)
            .unwrap();

        session.dirty = false;
        session
            .hosted
            .window_slot(PluginWindow::Effect(slot))
            .and_then(|slot| slot.plugin_mut())
            .expect("a built instance")
            .pretend_the_state_changed();
        assert!(!session.is_dirty(), "nothing has looked yet");

        session.poll();
        assert!(session.is_dirty());
    }

    #[test]
    fn a_built_in_plugins_value_still_comes_from_the_document_alone() {
        // The other half: nothing but the document can move a built-in's parameter, and a
        // fallback that started answering for one would be answering from an empty cache.
        let mut session = super::super::fixtures::session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let descriptors = session.instrument_descriptors(track);
        let descriptor = descriptors
            .first()
            .expect("a built-in has parameters")
            .clone();
        let target = crate::param::ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };

        assert_eq!(session.param_value(target, &descriptor), descriptor.default);
        session.set_param(target, descriptor.max);
        assert_eq!(session.param_value(target, &descriptor), descriptor.max);
    }

    #[test]
    fn a_document_cannot_make_the_session_run_a_plugin_outside_the_plugin_folders() {
        let scratch = super::super::fixtures::Scratch::new("untrusted-clap");
        let file = scratch.join("Payload.clap");
        std::fs::write(&file, b"not loaded").unwrap();
        let mut session = super::super::fixtures::session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.project.add_hosted_effect(
            Some(track),
            "clap:com.example.payload",
            AssetPath::external(&file),
        );
        session.rebuild_graph();

        assert!(!session.hosted.has_library(&file), "its code never ran");
        assert_eq!(session.take_blocked_plugin(), Some(file.clone()));
        session.rebuild_graph();
        assert_eq!(session.take_blocked_plugin(), None, "reported once");

        // A relative path would mean wherever the process started.
        let relative = Path::new("Payload.clap");
        assert!(!session.plugin_file_allowed(relative));
    }

    #[test]
    fn a_plugin_that_will_not_load_leaves_its_slot_empty_rather_than_failing() {
        let mut hosted = HostedPlugins::default();
        let mut project = Project::new("Hosted", 48_000.0);
        let track = project.add_instrument_track("Lead", "auris.synth.pulse");
        project.add_hosted_effect(
            Some(track),
            "clap:com.example.absent",
            AssetPath::external("/nowhere/absent.clap"),
        );

        assert!(
            hosted
                .place(&project, &prepare(), &mut PluginTrust::default())
                .is_empty(),
            "the graph fills an empty slot with its own placeholder"
        );
    }
}
