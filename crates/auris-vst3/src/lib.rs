//! Hosting third-party VST3 plugins for Auris Studio.
//!
//! The VST3 SDK has used the MIT license since version 3.8. This crate adapts the safe,
//! MIT-licensed `vst3-host` API to Auris' format-independent instrument and effect traits.

#![warn(missing_docs)]

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use auris_core::buffer::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit};
use auris_core::plugin::{
    Effect, Instrument, NoteEvent, Parameterized, PluginCategory, PluginDescriptor, PluginKind,
    PrepareContext, ProcessContext,
};
use crossbeam_queue::ArrayQueue;
use thiserror::Error;
use vst3_host::plugin::ProcessMode;
use vst3_host::{
    BusAudioBuffers, BusDirection, MediaType, MidiChannel, MidiEvent, Parameter, Plugin, Vst3Host,
};

const PARAMETER_POINTS_PER_ID: usize = 64;

/// How long a plugin instance is left alive, deactivated, before it is released.
///
/// Ample Guitar M Lite starts four threads of its own with every instance, and releasing an
/// instance a few milliseconds after its last call reaches its destructor while one of those
/// threads is still copying out of memory the destructor has just freed: an access violation
/// inside the plugin that takes the whole process down. The session builds a render instance on
/// every edit and releases the one before it at once, so with that plugin on a track, adding
/// notes crashed within a few hundred edits on most runs. Waiting twenty milliseconds before the
/// release stopped every crash in the measurements; this is ten times that.
const RELEASE_GRACE: Duration = Duration::from_millis(200);

/// Most retired render instances one thread keeps waiting out [`RELEASE_GRACE`].
///
/// An instance can hold a sample library (one Ample Guitar instance is 130 MB) and edits can
/// come faster than the grace, so past this many the oldest is waited for and released rather
/// than letting memory grow with the edit rate.
const MAX_RELEASING: usize = 3;

/// Prefix used for VST3 class ids stored in Auris project files.
pub const ID_PREFIX: &str = "vst3:";

/// A reproducible VST3 preset address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Vst3Preset {
    /// A program advertised by a unit's program list.
    Program {
        /// Unit identifier.
        unit: i32,
        /// Zero-based program index.
        index: i32,
    },
    /// A standard `.vstpreset` file.
    File(PathBuf),
}

/// An error reported while discovering, loading, or driving a VST3 plugin.
#[derive(Debug, Error)]
pub enum Vst3Error {
    /// The underlying host rejected the operation.
    #[error(transparent)]
    Host(#[from] vst3_host::Error),
    /// A plugin file did not expose the requested audio class.
    #[error("VST3 plugin `{0}` was not found in the selected bundle")]
    UnknownPlugin(String),
    /// The plugin instance is currently in use by another thread.
    #[error("VST3 plugin is busy")]
    Busy,
    /// A live renderer was stopped rather than continuing with incomplete input.
    #[error("VST3 renderer for `{plugin}` stopped: {failure}")]
    RendererStopped {
        /// Plugin display name.
        plugin: String,
        /// Why the renderer could not safely continue.
        failure: Vst3RenderFailure,
    },
    /// The control instance could not provide state required for a lossless save or rebuild.
    #[error("VST3 state for `{plugin}` could not be {operation}: {detail}")]
    StateSync {
        /// Plugin display name.
        plugin: String,
        /// Operation that was attempted.
        operation: &'static str,
        /// Underlying host diagnostic.
        detail: String,
    },
}

/// Why an audio-thread VST3 renderer stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vst3RenderFailure {
    /// A complete MIDI/automation batch did not fit the preallocated realtime queues.
    RealtimeCapacityExceeded,
    /// The plugin rejected preparation, transport, event delivery, or processing.
    ProcessingRejected,
}

impl std::fmt::Display for Vst3RenderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RealtimeCapacityExceeded => {
                f.write_str("its fixed realtime MIDI/automation capacity was exceeded")
            }
            Self::ProcessingRejected => f.write_str("the plugin rejected realtime processing"),
        }
    }
}

impl Vst3RenderFailure {
    const NONE: u32 = 0;
    const CAPACITY: u32 = 1;
    const PROCESSING: u32 = 2;

    fn encode(self) -> u32 {
        match self {
            Self::RealtimeCapacityExceeded => Self::CAPACITY,
            Self::ProcessingRejected => Self::PROCESSING,
        }
    }

    fn decode(value: u32) -> Option<Self> {
        match value {
            Self::CAPACITY => Some(Self::RealtimeCapacityExceeded),
            Self::PROCESSING => Some(Self::ProcessingRejected),
            _ => None,
        }
    }

    fn from_host(error: &vst3_host::Error) -> Self {
        if matches!(error, vst3_host::Error::RealtimeCapacityExceeded) {
            Self::RealtimeCapacityExceeded
        } else {
            Self::ProcessingRejected
        }
    }
}

/// Metadata for one audio class exported by a `.vst3` bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vst3PluginInfo {
    /// The plugin's stable, 32-hex-character VST3 class id.
    pub class_id: String,
    /// Display name.
    pub name: String,
    /// Manufacturer.
    pub vendor: String,
    /// Plugin version supplied by the bundle.
    pub version: String,
    /// Whether the class generates or transforms audio.
    pub kind: PluginKind,
    /// Browser group inferred from VST3 metadata.
    pub category: PluginCategory,
    /// Whether the plugin reports a native editor.
    pub has_gui: bool,
}

/// Source edits drained from a VST3 plugin's native editor.
#[derive(Debug, Default)]
pub struct Vst3SourceChanges {
    /// Current normalized parameter values changed by the editor.
    pub values: Vec<(ParamId, f32)>,
    /// Whether the plugin reported any source edit that makes the document dirty.
    pub source_changed: bool,
    /// Whether an opaque state, program, layout, or restart change requires a fresh renderer.
    pub renderer_reload_required: bool,
    /// Why a renderer stopped after a processing or bounded-capacity failure.
    pub renderer_failure: Option<Vst3RenderFailure>,
}

impl Vst3PluginInfo {
    /// The globally namespaced id written into an Auris project.
    pub fn auris_id(&self) -> String {
        format!("{ID_PREFIX}{}", self.class_id)
    }

    /// Converts the discovery record to Auris' common presentation type.
    pub fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor {
            id: Cow::Owned(self.auris_id()),
            name: Cow::Owned(self.name.clone()),
            vendor: Cow::Owned(self.vendor.clone()),
            description: Cow::Owned(format!("VST3 {}", self.version)),
            kind: self.kind,
            category: self.category,
        }
    }
}

/// Lists the audio classes contained in one VST3 bundle.
///
/// Inspecting a VST3 bundle executes its code. Call this only for a file selected by the user;
/// bulk scanning should first use [`installed_vst3_files`], which only walks directories.
pub fn plugins_in(path: &Path) -> Result<Vec<Vst3PluginInfo>, Vst3Error> {
    let detailed = vst3_host::get_detailed_plugin_info(path)?;
    let fallback_kind = kind_of(&detailed.info.category, detailed.info.has_midi_input);
    let mut found: Vec<_> = detailed
        .classes
        .iter()
        .filter(|class| class.category.contains("Audio Module Class"))
        .map(|class| {
            let (kind, category) = class_kind(
                &class.sub_categories,
                &detailed.info.category,
                detailed.info.has_midi_input,
            );
            Vst3PluginInfo {
                class_id: class.class_id.clone(),
                name: if class.name.is_empty() {
                    detailed.info.name.clone()
                } else {
                    class.name.clone()
                },
                vendor: detailed.info.vendor.clone(),
                version: if class.version.is_empty() {
                    detailed.info.version.clone()
                } else {
                    class.version.clone()
                },
                kind,
                category,
                has_gui: detailed.info.has_gui,
            }
        })
        .collect();
    if found.is_empty() {
        found.push(Vst3PluginInfo {
            class_id: detailed.info.uid,
            name: detailed.info.name,
            vendor: detailed.info.vendor,
            version: detailed.info.version,
            kind: fallback_kind,
            category: category_of(&detailed.info.category, fallback_kind),
            has_gui: detailed.info.has_gui,
        });
    }
    Ok(found)
}

/// Returns installed `.vst3` bundles without loading plugin code.
pub fn installed_vst3_files(extra_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut host = match Vst3Host::new() {
        Ok(host) => host,
        Err(error) => {
            log::warn!("cannot create VST3 scanner: {error}");
            return Vec::new();
        }
    };
    for path in extra_paths {
        if let Err(error) = host.add_scan_path(path) {
            log::warn!("cannot add VST3 scan path `{}`: {error}", path.display());
        }
    }
    let mut files = host.scan_plugin_paths();
    files.sort();
    files.dedup();
    files
}

/// Returns the standard and caller-provided roots where VST3 bundles may be installed.
///
/// This performs no filesystem traversal. Callers that need stricter discovery budgets can walk
/// these roots themselves instead of using [`installed_vst3_files`].
pub fn vst3_search_paths(extra_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = vst3_host::discovery::scan_standard_paths();
    paths.extend(extra_paths.iter().cloned());
    paths.sort();
    paths.dedup();
    paths
}

fn load_configured_plugin(
    path: &Path,
    class_id: &str,
    prepare: &PrepareContext,
) -> Result<(Plugin, bool), Vst3Error> {
    let mut host = Vst3Host::builder()
        .sample_rate(prepare.sample_rate)
        .block_size(prepare.max_block_frames.max(1))
        .build()?;
    let mut plugin = host.load_plugin_class(path, class_id)?;
    let layout = plugin.audio_bus_layout()?;
    let sidechain = layout.inputs.len() > 1;
    // Some instruments, including Vital, do not mark their main output default-active.
    if layout.outputs.first().is_some_and(|bus| !bus.active) {
        plugin.set_bus_active(MediaType::Audio, BusDirection::Output, 0, true)?;
    }
    for index in 1..layout.inputs.len() {
        plugin.set_bus_active(MediaType::Audio, BusDirection::Input, index as i32, true)?;
    }
    Ok((plugin, sidechain))
}

/// A loaded VST3 instance retained by the editing session.
///
/// The native editor and project-state calls use this control-thread instance. Render wrappers
/// own independent instances, so editor work can never stall or bypass an audio block.
pub struct Vst3Plugin {
    shared: Arc<Shared>,
    window: Option<vst3_host::PluginWindow>,
}

struct Shared {
    plugin: Arc<Mutex<Plugin>>,
    path: PathBuf,
    class_id: String,
    info: Vst3PluginInfo,
    descriptor: PluginDescriptor,
    parameters: Arc<Vec<ParamDescriptor>>,
    parameter_ids: Arc<Vec<u32>>,
    parameter_lookup: Arc<HashMap<u32, usize>>,
    snapshot: Arc<ParameterSnapshot>,
    active_renderers: Arc<AtomicUsize>,
    render_teardowns: Mutex<Vec<RenderTeardown>>,
    /// Render instances back from their renderers, deactivated and waiting to be released.
    releasing: Mutex<Releasing<RenderInstance>>,
    /// At most one render instance per thread, back from its renderer and deactivated, kept for
    /// the next renderer that thread builds instead of loading the plugin again.
    spares: Mutex<Spares<RenderInstance>>,
    /// How many render instances have been loaded from the bundle.
    render_loads: AtomicUsize,
    /// When the control instance was loaded. It is not released sooner than the grace after.
    loaded_at: Instant,
    render_failure: Arc<AtomicU32>,
    full_refresh_required: AtomicBool,
    prepare: PrepareContext,
    sidechain: bool,
}

struct ParameterSnapshot {
    values: Box<[AtomicU32]>,
    revision: AtomicU64,
}

struct RenderTeardown {
    returned: Arc<ArrayQueue<ManuallyDrop<RenderInstance>>>,
    owner_thread: ThreadId,
}

/// A plugin instance owned by a renderer, with what decides whether another may have it next.
///
/// Every edit rebuilds the graph and so builds a renderer of each hosted plugin. Loading the
/// plugin for each one costs its whole start-up (a sampled guitar reads 130 MB) and destroying the
/// one before it is what set off the Ample Guitar crash `RELEASE_GRACE` waits out; an instance
/// that came back healthy is handed to the next renderer instead.
struct RenderInstance {
    plugin: Plugin,
    mode: ProcessMode,
    /// Cleared once its renderer failed: whatever left it failing may still be in it.
    healthy: bool,
}

impl RenderInstance {
    fn config(&self) -> RenderConfig {
        RenderConfig {
            sample_rate: self.plugin.sample_rate(),
            block_size: self.plugin.block_size(),
            mode: self.mode,
        }
    }
}

impl Deref for RenderInstance {
    type Target = Plugin;

    fn deref(&self) -> &Plugin {
        &self.plugin
    }
}

impl DerefMut for RenderInstance {
    fn deref_mut(&mut self) -> &mut Plugin {
        &mut self.plugin
    }
}

/// What a render instance was set up for, which a renderer handed it must want too.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RenderConfig {
    sample_rate: f64,
    block_size: usize,
    mode: ProcessMode,
}

/// Whether a spare render instance set up for `spare` can be handed to a renderer wanting
/// `wanted`, instead of loading a new one.
///
/// Process mode is fixed by `setupProcessing`, and a different rate or block size would be a
/// `reconfigure` of a plugin that has already sized its buffers for the old one; a fresh load is
/// the plainer path for both. An instance whose renderer failed is never handed on.
fn reusable(spare: RenderConfig, healthy: bool, wanted: RenderConfig) -> bool {
    healthy
        && spare.sample_rate.to_bits() == wanted.sample_rate.to_bits()
        && spare.block_size == wanted.block_size
        && spare.mode == wanted.mode
}

impl ParameterSnapshot {
    fn new(values: &[f32]) -> Self {
        Self {
            values: values
                .iter()
                .map(|value| AtomicU32::new(value.to_bits()))
                .collect(),
            revision: AtomicU64::new(1),
        }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn value(&self, index: usize) -> Option<f32> {
        self.values
            .get(index)
            .map(|value| f32::from_bits(value.load(Ordering::Relaxed)))
    }

    fn publish(&self, index: usize, value: f32) -> bool {
        let Some(slot) = self.values.get(index) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let bits = value.to_bits();
        if slot.swap(bits, Ordering::Relaxed) == bits {
            return false;
        }
        self.revision.fetch_add(1, Ordering::Release);
        true
    }
}

/// Owns a render-thread value without ever destroying it on that thread.
struct DeferredOwnerDrop<T> {
    value: ManuallyDrop<T>,
    returned: Arc<ArrayQueue<ManuallyDrop<T>>>,
    active: Arc<AtomicUsize>,
}

impl<T> DeferredOwnerDrop<T> {
    fn new(
        value: T,
        returned: Arc<ArrayQueue<ManuallyDrop<T>>>,
        active: &Arc<AtomicUsize>,
    ) -> Self {
        active.fetch_add(1, Ordering::AcqRel);
        Self {
            value: ManuallyDrop::new(value),
            returned,
            active: Arc::clone(active),
        }
    }
}

impl<T> Deref for DeferredOwnerDrop<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

impl<T> DerefMut for DeferredOwnerDrop<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

impl<T> Drop for DeferredOwnerDrop<T> {
    fn drop(&mut self) {
        // SAFETY: this is the only take of `value`; ManuallyDrop prevents a second destructor.
        let value = unsafe { ManuallyDrop::take(&mut self.value) };
        // A missing/full owner slot deliberately leaks the plugin instead of running COM teardown
        // on a possible audio thread. Dropping ManuallyDrop never drops its inner value.
        let _ = self.returned.push(ManuallyDrop::new(value));
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Retired values waiting out [`RELEASE_GRACE`] before their owner thread releases them.
///
/// Each value is released on the thread that retired it, as COM teardown has to be, and a value
/// whose thread never comes back is leaked rather than released elsewhere: dropping the queue
/// drops nothing it still holds.
struct Releasing<T> {
    waiting: VecDeque<Retired<T>>,
}

struct Retired<T> {
    value: ManuallyDrop<T>,
    owner: ThreadId,
    due: Instant,
}

impl<T> Releasing<T> {
    fn new() -> Self {
        Self {
            waiting: VecDeque::new(),
        }
    }

    /// Queues `value` for release on this thread once the grace after `now` has passed.
    ///
    /// When this thread already has [`MAX_RELEASING`] values waiting, the oldest is waited for
    /// and released first.
    fn retire(&mut self, value: T, now: Instant) {
        let owner = thread::current().id();
        while self.waiting_on(owner) >= MAX_RELEASING {
            self.release_oldest_of(owner);
        }
        self.waiting.push_back(Retired {
            value: ManuallyDrop::new(value),
            owner,
            due: now + RELEASE_GRACE,
        });
    }

    /// Releases this thread's values whose grace has passed by `now`.
    fn release_due(&mut self, now: Instant) {
        let owner = thread::current().id();
        let mut index = 0;
        while index < self.waiting.len() {
            let retired = &self.waiting[index];
            if retired.owner == owner && retired.due <= now {
                if let Some(retired) = self.waiting.remove(index) {
                    drop(ManuallyDrop::into_inner(retired.value));
                }
            } else {
                index += 1;
            }
        }
    }

    /// Waits out the grace of every value this thread retired, and releases them.
    fn release_all(&mut self) {
        let owner = thread::current().id();
        while self.waiting_on(owner) > 0 {
            self.release_oldest_of(owner);
        }
    }

    fn waiting_on(&self, owner: ThreadId) -> usize {
        self.waiting.iter().filter(|r| r.owner == owner).count()
    }

    fn release_oldest_of(&mut self, owner: ThreadId) {
        let Some(index) = self.waiting.iter().position(|r| r.owner == owner) else {
            return;
        };
        if let Some(retired) = self.waiting.remove(index) {
            sleep_until(retired.due);
            drop(ManuallyDrop::into_inner(retired.value));
        }
    }
}

/// Values kept for reuse, at most one per thread, each only ever handed back to its own thread.
///
/// As with [`Releasing`], dropping this drops nothing it still holds: a value whose thread never
/// comes back for it is leaked rather than destroyed elsewhere.
struct Spares<T> {
    kept: Vec<(ThreadId, ManuallyDrop<T>)>,
}

impl<T> Spares<T> {
    fn new() -> Self {
        Self { kept: Vec::new() }
    }

    /// Keeps `value` as this thread's spare, returning the one it displaces.
    ///
    /// The newest is kept: it is the one that was rendering most recently.
    fn keep(&mut self, value: T) -> Option<T> {
        let owner = thread::current().id();
        let displaced = self.take();
        self.kept.push((owner, ManuallyDrop::new(value)));
        displaced
    }

    /// Takes this thread's spare.
    fn take(&mut self) -> Option<T> {
        let owner = thread::current().id();
        let index = self.kept.iter().position(|(kept, _)| *kept == owner)?;
        Some(ManuallyDrop::into_inner(self.kept.swap_remove(index).1))
    }
}

fn sleep_until(deadline: Instant) {
    let now = Instant::now();
    if deadline > now {
        thread::sleep(deadline - now);
    }
}

impl std::fmt::Debug for Vst3Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst3Plugin")
            .field("info", &self.shared.info)
            .finish_non_exhaustive()
    }
}

impl Vst3Plugin {
    /// Names and exact addresses from the plugin's VST3 program lists.
    pub fn presets(&self) -> Result<Vec<(String, Vst3Preset)>, Vst3Error> {
        Ok(self
            .lock()?
            .get_units()?
            .into_iter()
            .flat_map(|unit| {
                unit.programs
                    .into_iter()
                    .enumerate()
                    .map(move |(index, name)| {
                        (
                            name,
                            Vst3Preset::Program {
                                unit: unit.id,
                                index: index as i32,
                            },
                        )
                    })
            })
            .collect())
    }

    /// Loads a discovered program or standard preset on an isolated instance.
    pub fn load_preset(&self, preset: &Vst3Preset) -> Result<(), Vst3Error> {
        let mut plugin = self.lock()?;
        match preset {
            Vst3Preset::Program { unit, index } => plugin.select_program(*unit, *index)?,
            Vst3Preset::File(path) => plugin.load_vstpreset(path)?,
        }
        // Renderers own independent plugin instances and replay this lock-free parameter
        // snapshot after restoring opaque state. Publish the preset's values before a renderer
        // can be built, or its first block would restore the pre-preset values over the newly
        // selected program.
        let values =
            self.capture_all_parameter_values(&plugin, "published after loading preset")?;
        drop(plugin);
        for (param, value) in values {
            self.shared.snapshot.publish(param.index(), value);
        }
        Ok(())
    }
    /// Loads and configures one VST3 audio class.
    pub fn load(path: &Path, class_id: &str, prepare: &PrepareContext) -> Result<Self, Vst3Error> {
        let (plugin, sidechain) = load_configured_plugin(path, class_id, prepare)?;
        let raw_parameters = plugin.get_parameters()?;
        let (parameters, parameter_ids) = describe_parameters(&raw_parameters);
        let initial_values: Vec<f32> = parameter_ids
            .iter()
            .zip(&parameters)
            .map(|(id, descriptor)| {
                plugin
                    .get_parameter(*id)
                    .map(|value| descriptor.clamp(value as f32))
            })
            .collect::<Result<_, _>>()?;
        let parameter_lookup = parameter_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index))
            .collect();
        let raw = plugin.info().clone();
        let kind = kind_of(&raw.category, raw.has_midi_input);
        let info = Vst3PluginInfo {
            class_id: raw.uid,
            name: raw.name,
            vendor: raw.vendor,
            version: raw.version,
            kind,
            category: category_of(&raw.category, kind),
            has_gui: raw.has_gui,
        };

        let render_class_id = info.class_id.clone();
        Ok(Self {
            shared: Arc::new(Shared {
                descriptor: info.descriptor(),
                info,
                plugin: Arc::new(Mutex::new(plugin)),
                path: path.to_path_buf(),
                class_id: render_class_id,
                parameters: Arc::new(parameters),
                parameter_ids: Arc::new(parameter_ids),
                parameter_lookup: Arc::new(parameter_lookup),
                snapshot: Arc::new(ParameterSnapshot::new(&initial_values)),
                active_renderers: Arc::new(AtomicUsize::new(0)),
                render_teardowns: Mutex::new(Vec::new()),
                releasing: Mutex::new(Releasing::new()),
                spares: Mutex::new(Spares::new()),
                render_loads: AtomicUsize::new(0),
                loaded_at: Instant::now(),
                render_failure: Arc::new(AtomicU32::new(Vst3RenderFailure::NONE)),
                full_refresh_required: AtomicBool::new(false),
                prepare: *prepare,
                sidechain,
            }),
            window: None,
        })
    }

    /// Discovery metadata for this instance.
    pub fn info(&self) -> &Vst3PluginInfo {
        &self.shared.info
    }
    /// Parameters in Auris runtime order.
    pub fn parameters(&self) -> &[ParamDescriptor] {
        &self.shared.parameters
    }
    /// Reads a normalized value from the plugin controller.
    pub fn value(&self, id: ParamId) -> Option<f32> {
        let vst_id = *self.shared.parameter_ids.get(id.index())?;
        self.lock()
            .ok()?
            .get_parameter(vst_id)
            .ok()
            .map(|v| v as f32)
    }
    /// Whether MIDI controller `number` reaches the plugin at all.
    ///
    /// VST3 has no event for a controller: a plugin that wants one maps it to a parameter of
    /// its own through `IMidiMapping`, and one that maps nothing never hears it. This asks the
    /// control instance, on the first bus and channel, which is where every controller is sent.
    pub fn maps_controller(&self, number: u8) -> bool {
        self.lock().is_ok_and(|plugin| {
            plugin
                .midi_cc_to_parameter(0, 0, u16::from(number))
                .is_some()
        })
    }
    /// Writes a normalized parameter value to the plugin controller and processor.
    pub fn set_param(&self, id: ParamId, value: f32) -> Result<(), Vst3Error> {
        let Some((&vst_id, descriptor)) = self
            .shared
            .parameter_ids
            .get(id.index())
            .zip(self.shared.parameters.get(id.index()))
        else {
            return Ok(());
        };
        let value = descriptor.clamp(value);
        self.lock()?.set_parameter(vst_id, value as f64)?;
        self.shared.snapshot.publish(id.index(), value);
        Ok(())
    }
    /// Serializes the plugin's opaque project state.
    pub fn save_state(&self) -> Result<Vec<u8>, Vst3Error> {
        Ok(self.lock()?.save_state()?)
    }

    /// Consumes native editor and preset changes and publishes their latest parameter values.
    ///
    /// The renderer reads the published snapshot without sharing the editor's mutex. A busy
    /// control instance is left alone, so its notifications remain queued for the next poll.
    pub fn take_source_changes(&self) -> Result<Vst3SourceChanges, Vst3Error> {
        self.service_teardowns();
        let mut plugin = match self.shared.plugin.try_lock() {
            Ok(plugin) => plugin,
            Err(std::sync::TryLockError::WouldBlock) => {
                return Ok(Vst3SourceChanges {
                    renderer_failure: self.take_renderer_failure(),
                    ..Vst3SourceChanges::default()
                });
            }
            Err(std::sync::TryLockError::Poisoned(_)) => return Err(Vst3Error::Busy),
        };
        let mut changes = self.take_source_changes_locked(&mut plugin, None)?;
        changes.renderer_failure = self.take_renderer_failure();
        Ok(changes)
    }

    /// Consumes editor changes while waiting for the control instance when saving.
    ///
    /// Audio rendering owns another instance and cannot be stalled by this control-thread wait.
    /// The blocking form lets a save persist the opaque state and matching normalized values as
    /// one ordered snapshot instead of allowing a busy editor poll to leave stale parameters.
    pub fn take_source_changes_for_save(&self) -> Result<(Vst3SourceChanges, Vec<u8>), Vst3Error> {
        self.service_teardowns();
        let mut plugin = self.lock()?;
        // Capture first: if serialization fails, notifications remain queued and a later poll or
        // save can retry without having lost the corresponding document parameter updates.
        let state = plugin.save_state().map_err(|source| Vst3Error::StateSync {
            plugin: self.shared.info.name.clone(),
            operation: "captured for saving",
            detail: source.to_string(),
        })?;
        // Project parameters are restored after the opaque state, so every value must come from
        // the same live control instance. Otherwise a stale document value would overwrite the
        // newer value embedded in `state` when the project is opened again.
        let values = self.capture_all_parameter_values(&plugin, "synchronized for saving")?;
        let mut changes = self.take_source_changes_locked(&mut plugin, Some(values))?;
        changes.renderer_failure = self.take_renderer_failure();
        Ok((changes, state))
    }

    fn take_renderer_failure(&self) -> Option<Vst3RenderFailure> {
        Vst3RenderFailure::decode(
            self.shared
                .render_failure
                .swap(Vst3RenderFailure::NONE, Ordering::AcqRel),
        )
    }

    fn take_source_changes_locked(
        &self,
        plugin: &mut Plugin,
        captured_values: Option<Vec<(ParamId, f32)>>,
    ) -> Result<Vst3SourceChanges, Vst3Error> {
        let edits = plugin.take_parameter_edits();
        let notifications = plugin.take_host_notifications();
        let restart = plugin.take_restart_flags();
        let dirty = notifications.iter().any(|notification| {
            matches!(
                notification,
                vst3_host::HostNotification::DirtyChanged(true)
            )
        });
        let program_changed = notifications.iter().any(|notification| {
            matches!(
                notification,
                vst3_host::HostNotification::ProgramListChanged { .. }
            )
        });
        let retry_refresh = self.shared.full_refresh_required.load(Ordering::Acquire);
        let opaque_changed = retry_refresh || dirty || program_changed || !restart.is_empty();
        let mut parameter_changed = false;
        let values = if let Some(values) = captured_values {
            for &(param, value) in &values {
                parameter_changed |= self.shared.snapshot.publish(param.index(), value);
            }
            self.shared
                .full_refresh_required
                .store(false, Ordering::Release);
            values
        } else if opaque_changed {
            let values = match self.capture_all_parameter_values(plugin, "synchronized") {
                Ok(values) => values,
                Err(error) => {
                    self.shared
                        .full_refresh_required
                        .store(true, Ordering::Release);
                    return Err(error);
                }
            };
            for &(param, value) in &values {
                parameter_changed |= self.shared.snapshot.publish(param.index(), value);
            }
            self.shared
                .full_refresh_required
                .store(false, Ordering::Release);
            values
        } else {
            let mut values = Vec::new();
            for edit in edits {
                if !matches!(edit.kind, vst3_host::ParameterEditKind::ValueChange) {
                    continue;
                }
                let (Some(value), Some(&index)) =
                    (edit.value, self.shared.parameter_lookup.get(&edit.id))
                else {
                    continue;
                };
                let value = value as f32;
                if !value.is_finite() {
                    // `take_parameter_edits` drained the complete gesture batch. Force a full
                    // controller snapshot on the next poll so valid edits that preceded this
                    // malformed value cannot be lost merely because this pass is rejected.
                    self.shared
                        .full_refresh_required
                        .store(true, Ordering::Release);
                    return Err(self.state_sync_error(
                        "synchronized",
                        "the editor reported a non-finite parameter value".into(),
                    ));
                }
                let value = self.shared.parameters[index].clamp(value);
                values.push((ParamId(index as u32), value));
            }
            // Validate the complete drained batch before publishing any part of it. Once all
            // values are known-good, retain only actual changes while preserving edit order.
            values.retain(|(param, value)| self.shared.snapshot.publish(param.index(), *value));
            parameter_changed = !values.is_empty();
            values
        };
        let source_changed = parameter_changed || opaque_changed;
        Ok(Vst3SourceChanges {
            values,
            source_changed,
            renderer_reload_required: opaque_changed,
            renderer_failure: None,
        })
    }

    fn capture_all_parameter_values(
        &self,
        plugin: &Plugin,
        operation: &'static str,
    ) -> Result<Vec<(ParamId, f32)>, Vst3Error> {
        let mut values = Vec::with_capacity(self.shared.parameter_ids.len());
        for (index, raw_id) in self.shared.parameter_ids.iter().enumerate() {
            let value = plugin
                .get_parameter(*raw_id)
                .map_err(|source| self.state_sync_error(operation, source.to_string()))?
                as f32;
            if !value.is_finite() {
                return Err(self.state_sync_error(
                    operation,
                    format!("parameter {raw_id} returned a non-finite value"),
                ));
            }
            values.push((
                ParamId(index as u32),
                self.shared.parameters[index].clamp(value),
            ));
        }
        Ok(values)
    }

    fn state_sync_error(&self, operation: &'static str, detail: String) -> Vst3Error {
        Vst3Error::StateSync {
            plugin: self.shared.info.name.clone(),
            operation,
            detail,
        }
    }

    /// Restores an opaque state blob previously produced by this class.
    pub fn load_state(&self, bytes: &[u8]) -> Result<(), Vst3Error> {
        let mut plugin = self.lock()?;
        plugin.load_state(bytes)?;
        let values = self.capture_all_parameter_values(&plugin, "published after restoring")?;
        drop(plugin);
        for (param, value) in values {
            self.shared.snapshot.publish(param.index(), value);
        }
        Ok(())
    }
    /// Creates an effect wrapper for the render graph.
    pub fn effect(&self) -> Result<Vst3Effect, Vst3Error> {
        self.service_teardowns();
        Vst3Effect::new(&self.shared, ProcessMode::Realtime)
    }
    /// Creates an effect wrapper for faster-than-realtime rendering.
    pub fn offline_effect(&self) -> Result<Vst3Effect, Vst3Error> {
        self.service_teardowns();
        Vst3Effect::new(&self.shared, ProcessMode::Offline)
    }
    /// Creates an instrument wrapper for the render graph.
    pub fn instrument(&self) -> Result<Vst3Instrument, Vst3Error> {
        self.service_teardowns();
        Vst3Instrument::new(&self.shared, ProcessMode::Realtime)
    }
    /// Creates an instrument wrapper for faster-than-realtime rendering.
    pub fn offline_instrument(&self) -> Result<Vst3Instrument, Vst3Error> {
        self.service_teardowns();
        Vst3Instrument::new(&self.shared, ProcessMode::Offline)
    }
    /// Whether the plugin has a secondary input bus.
    pub fn wants_sidechain(&self) -> bool {
        self.shared.sidechain
    }
    /// Whether the plugin advertises a native editor.
    pub fn has_gui(&self) -> bool {
        self.shared.info.has_gui
    }
    /// Whether this instance's native editor is currently visible.
    pub fn gui_is_open(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(vst3_host::PluginWindow::is_open)
    }

    /// Services native close, resize and DPI requests on the thread that opened the editor.
    ///
    /// Call periodically even when [`Self::gui_is_open`] is false: a title-bar close request
    /// clears that logical state before the editor is detached and its native window destroyed.
    pub fn service_gui(&mut self) -> Result<(), Vst3Error> {
        if self
            .window
            .as_ref()
            .is_some_and(vst3_host::PluginWindow::closed_by_user)
        {
            self.window = None;
        }
        if let Some(window) = &self.window {
            window.service_platform_events()?;
        }
        Ok(())
    }

    /// Opens or closes the plugin's native editor, raising an already-open one on request.
    pub fn set_gui_open(&mut self, open: bool) -> Result<(), Vst3Error> {
        if open {
            if self.gui_is_open() {
                if let Some(window) = &self.window {
                    window.bring_to_front();
                }
                return Ok(());
            }
            // A dismissed editor may still await the next poll. Detach it before attaching a
            // replacement to the same controller, rather than dropping it after the new open.
            self.window = None;
            let mut window = vst3_host::PluginWindow::new(Arc::clone(&self.shared.plugin));
            window.open()?;
            self.window = Some(window);
        } else {
            self.window = None;
        }
        Ok(())
    }
    /// Whether no render-graph wrapper still refers to this instance.
    pub fn is_idle(&self) -> bool {
        self.service_teardowns();
        self.shared.active_renderers.load(Ordering::Acquire) == 0
    }

    /// Takes back the render instances returned to this thread, and releases those whose
    /// [`RELEASE_GRACE`] has passed.
    ///
    /// A returned instance is deactivated at once. The newest healthy one is kept as this
    /// thread's spare for the next renderer; the rest are released only once the grace has
    /// passed.
    fn service_teardowns(&self) {
        self.shared.service_teardowns();
    }

    fn lock(&self) -> Result<MutexGuard<'_, Plugin>, Vst3Error> {
        self.shared.plugin.lock().map_err(|_| Vst3Error::Busy)
    }
}

impl Shared {
    fn service_teardowns(&self) {
        let Ok(mut releasing) = self.releasing.lock() else {
            return;
        };
        let now = Instant::now();
        if let Ok(mut teardowns) = self.render_teardowns.lock() {
            let current = thread::current().id();
            teardowns.retain_mut(|teardown| {
                if current != teardown.owner_thread {
                    return true;
                }
                let Some(instance) = teardown.returned.pop() else {
                    return true;
                };
                let mut instance = ManuallyDrop::into_inner(instance);
                if let Err(error) = instance.stop_processing() {
                    log::warn!("could not deactivate a retired VST3 instance: {error}");
                    instance.healthy = false;
                }
                let retired = match (instance.healthy, self.spares.lock()) {
                    (true, Ok(mut spares)) => spares.keep(instance),
                    _ => Some(instance),
                };
                if let Some(retired) = retired {
                    releasing.retire(retired, now);
                }
                false
            });
        }
        releasing.release_due(now);
    }

    /// A render instance for this thread: its spare when that fits `mode`, a new load otherwise.
    ///
    /// The spare is deactivated already; it is given the control instance's `state` here, and its
    /// renderer prepares it for realtime ownership again in `Bridge::prepare`.
    fn render_instance(
        &self,
        mode: ProcessMode,
        state: &[u8],
    ) -> Result<RenderInstance, Vst3Error> {
        let wanted = RenderConfig {
            sample_rate: self.prepare.sample_rate,
            block_size: self.prepare.max_block_frames.max(1),
            mode,
        };
        let spare = self.spares.lock().ok().and_then(|mut spares| spares.take());
        if let Some(mut spare) = spare {
            let reused = reusable(spare.config(), spare.healthy, wanted)
                && match spare.load_state(state) {
                    Ok(()) => true,
                    Err(error) => {
                        log::warn!("a spare VST3 instance refused its state: {error}");
                        false
                    }
                };
            if reused {
                return Ok(spare);
            }
            if let Ok(mut releasing) = self.releasing.lock() {
                releasing.retire(spare, Instant::now());
            }
        }
        let (mut plugin, _) = load_configured_plugin(&self.path, &self.class_id, &self.prepare)?;
        self.render_loads.fetch_add(1, Ordering::Relaxed);
        plugin.load_state(state)?;
        if mode == ProcessMode::Offline {
            plugin.set_process_mode(mode)?;
        }
        Ok(RenderInstance {
            plugin,
            mode,
            healthy: true,
        })
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        self.service_teardowns();
        if let Ok(mut releasing) = self.shared.releasing.lock() {
            let spare = self.shared.spares.lock().ok().and_then(|mut s| s.take());
            if let Some(spare) = spare {
                releasing.retire(spare, Instant::now());
            }
            releasing.release_all();
        }
        // The control instance goes with `shared`, and no sooner than the grace after its load.
        sleep_until(self.shared.loaded_at + RELEASE_GRACE);
    }
}

/// A VST3 audio effect as seen by the render graph.
pub struct Vst3Effect(Bridge);
impl std::fmt::Debug for Vst3Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Vst3Effect")
            .field(&self.0.descriptor.name)
            .finish()
    }
}
impl Vst3Effect {
    /// Whether parameter delivery or rendering failed for this instance.
    pub fn processing_failed(&self) -> bool {
        self.0.processing_failed
    }

    fn new(shared: &Arc<Shared>, mode: ProcessMode) -> Result<Self, Vst3Error> {
        Ok(Self(Bridge::new(shared, mode)?))
    }
}

/// A VST3 software instrument as seen by the render graph.
pub struct Vst3Instrument(Bridge);
impl std::fmt::Debug for Vst3Instrument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Vst3Instrument")
            .field(&self.0.descriptor.name)
            .finish()
    }
}
impl Vst3Instrument {
    /// Whether rendering, MIDI delivery or access to the processor failed for this instance.
    /// Offline measurement must distinguish failed processing from a silent sound.
    pub fn processing_failed(&self) -> bool {
        self.0.processing_failed
    }

    fn new(shared: &Arc<Shared>, mode: ProcessMode) -> Result<Self, Vst3Error> {
        Ok(Self(Bridge::new(shared, mode)?))
    }
}

struct Bridge {
    plugin: DeferredOwnerDrop<RenderInstance>,
    buffers: BusAudioBuffers,
    descriptor: PluginDescriptor,
    parameters: Arc<Vec<ParamDescriptor>>,
    parameter_ids: Arc<Vec<u32>>,
    midi_parameter_indices: [Option<usize>; 130],
    parameter_queue_capacity: usize,
    snapshot: Arc<ParameterSnapshot>,
    snapshot_revision: u64,
    render_failure: Arc<AtomicU32>,
    prepare: PrepareContext,
    sidechain: bool,
    values: Vec<f32>,
    /// The control snapshot as this renderer last read it. See [`adopt_changed_parameters`].
    seen: Vec<f32>,
    dirty_parameters: Vec<bool>,
    parameter_point_counts: Vec<u8>,
    /// The plugin key each Auris key's latest note went out on.
    ///
    /// A note is sent on the key nearest where it sounds, with the rest as the VST3 note-on's own
    /// tuning, so a key a tuning has moved goes out on another key — and its note-off has to name
    /// that one. A key's pitch is fixed by the tuning, so one entry per key is enough.
    sent_keys: [u8; 128],
    latency: usize,
    prepared: bool,
    fatal_failure: bool,
    processing_failed: bool,
}

impl Bridge {
    fn new(shared: &Arc<Shared>, mode: ProcessMode) -> Result<Self, Vst3Error> {
        let state = shared
            .plugin
            .lock()
            .map_err(|_| Vst3Error::Busy)?
            .save_state()?;
        let plugin = shared.render_instance(mode, &state)?;
        // Capture the revision before its values. A concurrent publication after this load will
        // then leave a larger revision for the first render block to observe; reading the
        // revision afterwards could incorrectly declare a partly old snapshot up to date.
        let snapshot_revision = shared.snapshot.revision();
        let values: Vec<f32> = (0..shared.parameters.len())
            .map(|index| {
                shared
                    .snapshot
                    .value(index)
                    .unwrap_or(shared.parameters[index].default)
            })
            .collect();
        let dirty_parameters: Vec<bool> = shared
            .parameter_ids
            .iter()
            .zip(shared.parameters.iter())
            .zip(&values)
            .map(|((raw_id, descriptor), value)| {
                plugin
                    .get_parameter(*raw_id)
                    .map(|current| descriptor.clamp(current as f32).to_bits() != value.to_bits())
            })
            .collect::<Result<_, _>>()?;
        let midi_parameter_indices = std::array::from_fn(|controller| {
            plugin
                .midi_cc_to_parameter(0, 0, controller as u16)
                .map(|raw_id| {
                    shared
                        .parameter_lookup
                        .get(&raw_id)
                        .copied()
                        .unwrap_or(usize::MAX)
                })
        });
        let mut reset_unknown_parameter_points = 0_usize;
        for channel in 0..16_i16 {
            for controller in [123_u16, 120, 121] {
                let Some(raw_id) = plugin.midi_cc_to_parameter(0, channel, controller) else {
                    continue;
                };
                if !shared.parameter_lookup.contains_key(&raw_id) {
                    reset_unknown_parameter_points += 1;
                }
            }
        }
        let buffers = plugin.create_bus_audio_buffers(shared.prepare.max_block_frames.max(1))?;
        let unknown_mapping_slots = midi_parameter_indices
            .iter()
            .filter(|index| **index == Some(usize::MAX))
            .count();
        let parameter_queue_capacity = shared
            .parameters
            .len()
            .saturating_add(unknown_mapping_slots)
            .saturating_add(reset_unknown_parameter_points)
            .min(vst3_host::plugin::REALTIME_PARAMETER_CAPACITY);
        let latency = plugin.latency_samples() as usize;
        let returned = Arc::new(ArrayQueue::new(1));
        shared
            .render_teardowns
            .lock()
            .map_err(|_| Vst3Error::Busy)?
            .push(RenderTeardown {
                returned: Arc::clone(&returned),
                owner_thread: thread::current().id(),
            });
        let plugin = DeferredOwnerDrop::new(plugin, returned, &shared.active_renderers);
        Ok(Self {
            plugin,
            buffers,
            descriptor: shared.descriptor.clone(),
            parameters: Arc::clone(&shared.parameters),
            parameter_ids: Arc::clone(&shared.parameter_ids),
            midi_parameter_indices,
            parameter_queue_capacity,
            snapshot: Arc::clone(&shared.snapshot),
            snapshot_revision,
            render_failure: Arc::clone(&shared.render_failure),
            prepare: shared.prepare,
            sidechain: shared.sidechain,
            parameter_point_counts: vec![0; values.len()],
            seen: values.clone(),
            values,
            dirty_parameters,
            sent_keys: std::array::from_fn(|key| key as u8),
            latency,
            prepared: false,
            fatal_failure: false,
            processing_failed: false,
        })
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        if self.prepared || self.fatal_failure {
            return;
        }
        let block_size = ctx.max_block_frames.max(1);
        if self.plugin.sample_rate().to_bits() != ctx.sample_rate.to_bits()
            || self.plugin.block_size() != block_size
        {
            let buffers = self
                .plugin
                .reconfigure(ctx.sample_rate, block_size)
                .and_then(|()| self.plugin.create_bus_audio_buffers(block_size));
            match buffers {
                Ok(buffers) => {
                    self.buffers = buffers;
                    self.latency = self.plugin.latency_samples() as usize;
                }
                Err(error) => {
                    self.fail(Vst3RenderFailure::from_host(&error));
                    return;
                }
            }
        }
        self.prepare = *ctx;
        if let Err(error) = self
            .plugin
            .prepare_realtime_bus_processing(self.parameter_queue_capacity, PARAMETER_POINTS_PER_ID)
            .and_then(|()| self.plugin.start_processing())
        {
            self.fail(Vst3RenderFailure::from_host(&error));
            return;
        }
        self.prepared = true;
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if !value.is_finite() {
            self.fail(Vst3RenderFailure::ProcessingRejected);
            return;
        }
        let Some(descriptor) = self.parameters.get(id.index()) else {
            return;
        };
        let value = descriptor.clamp(value);
        if self.values[id.index()].to_bits() != value.to_bits() {
            self.values[id.index()] = value;
            self.dirty_parameters[id.index()] = true;
        }
    }

    fn sync_control_parameters(&mut self) {
        let revision = self.snapshot.revision();
        if revision == self.snapshot_revision {
            return;
        }
        let snapshot = &self.snapshot;
        adopt_changed_parameters(
            |index| snapshot.value(index),
            &mut self.seen,
            &mut self.values,
            &mut self.dirty_parameters,
        );
        self.snapshot_revision = revision;
    }

    fn reset_voices(&mut self) {
        if !self.prepared || self.fatal_failure {
            return;
        }
        // The vendored host preflights the exact number of tracked voices (including duplicate
        // note-ons for one pitch) and mapped panic parameters before appending the first item.
        if let Err(error) = self.plugin.midi_panic() {
            self.fail(Vst3RenderFailure::from_host(&error));
            return;
        }
        // Flush releases on their own zero-sample process call. The next render block can then
        // chase notes at a seek destination without sharing the fixed event queue with panic.
        self.buffers.block_size = 0;
        self.buffers.clear();
        if let Err(error) = self.plugin.process_realtime_bus_audio(&mut self.buffers) {
            self.fail(Vst3RenderFailure::from_host(&error));
        }
    }

    fn reset_processing_state(&mut self) {
        if !self.prepared || self.fatal_failure {
            return;
        }
        // VST3 explicitly permits setProcessing on the processing thread and requires a plugin
        // to clear delay/reverb and other DSP history when processing starts again. The vendored
        // host performs only the false/true notification pair and fixed-capacity queue cleanup;
        // component activation remains on the control thread.
        if let Err(error) = self.plugin.reset_realtime_processing() {
            self.fail(Vst3RenderFailure::from_host(&error));
            return;
        }
        self.buffers.clear();
    }

    fn parameter_index_for_event(&self, event: NoteEvent) -> Option<usize> {
        let controller = match event {
            NoteEvent::PitchBend { .. } => 129,
            NoteEvent::Controller { number, .. } => usize::from(number),
            NoteEvent::NoteOn { .. }
            | NoteEvent::NoteOff { .. }
            | NoteEvent::AllNotesOff { .. }
            | NoteEvent::AllSoundOff { .. } => return None,
        };
        self.midi_parameter_indices
            .get(controller)
            .copied()
            .flatten()
    }

    fn batch_fits(&mut self, events: &[NoteEvent]) -> bool {
        self.parameter_point_counts.fill(0);
        let mut parameter_points = 0_usize;
        for (index, dirty) in self.dirty_parameters.iter().copied().enumerate() {
            if dirty {
                self.parameter_point_counts[index] = 1;
                parameter_points += 1;
            }
        }
        let event_points = events
            .iter()
            .filter(|event| matches!(event, NoteEvent::NoteOn { .. } | NoteEvent::NoteOff { .. }))
            .count();
        let new_voices = events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    NoteEvent::NoteOn { velocity, .. } if midi_velocity(*velocity) != 0
                )
            })
            .count();
        let mut unknown_parameter_points = 0_usize;
        for &event in events {
            let Some(index) = self.parameter_index_for_event(event) else {
                continue;
            };
            parameter_points += 1;
            if index == usize::MAX {
                unknown_parameter_points += 1;
                continue;
            }
            self.parameter_point_counts[index] =
                self.parameter_point_counts[index].saturating_add(1);
        }
        new_voices <= self.plugin.realtime_note_capacity_remaining()
            && realtime_batch_fits(
                event_points,
                parameter_points,
                unknown_parameter_points,
                &self.parameter_point_counts,
            )
    }

    fn apply_parameters(&mut self) -> Result<(), vst3_host::Error> {
        for index in 0..self.dirty_parameters.len() {
            if !self.dirty_parameters[index] {
                continue;
            }
            self.plugin.set_parameter_at(
                self.parameter_ids[index],
                self.values[index] as f64,
                0,
            )?;
            self.dirty_parameters[index] = false;
        }
        Ok(())
    }

    fn fail(&mut self, failure: Vst3RenderFailure) {
        self.processing_failed = true;
        self.fatal_failure = true;
        self.plugin.healthy = false;
        let _ = self.render_failure.compare_exchange(
            Vst3RenderFailure::NONE,
            failure.encode(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    fn render(
        &mut self,
        buffer: &mut AudioBuffer,
        events: &[NoteEvent],
        overwrite: bool,
        sidechain: Option<&AudioBuffer>,
        ctx: &ProcessContext,
    ) {
        let frames = buffer.frame_count();
        if frames == 0 {
            return;
        }
        if !self.prepared || self.fatal_failure {
            if overwrite {
                buffer.clear();
            }
            return;
        }
        self.sync_control_parameters();
        if !process_context_is_valid(ctx, frames, &self.prepare)
            || !events
                .iter()
                .all(|event| note_event_is_valid(event, frames))
        {
            // Validate the whole block before queueing the first item. A malformed context or
            // late event must not leave earlier parameters/note-ons delivered without their
            // corresponding releases.
            self.reset_voices();
            if !self.fatal_failure {
                self.fail(Vst3RenderFailure::ProcessingRejected);
            }
            if overwrite {
                buffer.clear();
            }
            return;
        }
        if events.iter().any(|event| {
            matches!(
                event,
                NoteEvent::AllNotesOff { .. } | NoteEvent::AllSoundOff { .. }
            )
        }) {
            // VST3 has no generic input-CC event. IMidiMapping is optional, so translating a
            // discontinuity to CC 123/120 can be a successful no-op. Auris emits these panic
            // markers at block offset zero; flush the exact host-tracked voices instead.
            self.reset_voices();
            if self.fatal_failure {
                if overwrite {
                    buffer.clear();
                }
                return;
            }
        }
        if !self.batch_fits(events) {
            // The rejected batch has not touched either realtime queue. Release voices left by
            // the preceding successful block before stopping this renderer, so a queue-capacity
            // failure cannot leave a synth voice alive until eventual graph teardown.
            self.reset_voices();
            if !self.fatal_failure {
                self.fail(Vst3RenderFailure::RealtimeCapacityExceeded);
            }
            if overwrite {
                buffer.clear();
            }
            return;
        }
        let control_result = self
            .apply_parameters()
            .and_then(|()| self.plugin.set_tempo(ctx.bpm))
            .and_then(|()| self.plugin.set_playing(ctx.is_playing));
        if let Err(error) = control_result {
            self.fail(Vst3RenderFailure::from_host(&error));
            if overwrite {
                buffer.clear();
            }
            return;
        }
        for event in events {
            if matches!(
                event,
                NoteEvent::AllNotesOff { .. } | NoteEvent::AllSoundOff { .. }
            ) {
                continue;
            }
            let at = event.frame() as i32;
            let sent = match routed_event(*event, &mut self.sent_keys) {
                Routed::Midi(midi) => self.plugin.send_midi_event_at(midi, at),
                Routed::Tuned {
                    note,
                    velocity,
                    cents,
                } => self
                    .plugin
                    .send_tuned_note_on_at(MidiChannel::Ch1, note, velocity, cents, at),
            };
            if let Err(error) = sent {
                self.fail(Vst3RenderFailure::from_host(&error));
                if overwrite {
                    buffer.clear();
                }
                return;
            }
        }
        self.buffers.block_size = frames;
        self.buffers.sample_rate = ctx.sample_rate;
        self.buffers.clear();
        if let Some(main) = self.buffers.inputs.first_mut() {
            copy_into_bus(main.channels.as_mut_slice(), Some(buffer), frames);
        }
        if let Some(key) = self.buffers.inputs.get_mut(1) {
            copy_into_bus(key.channels.as_mut_slice(), sidechain, frames);
        }
        if let Err(error) = self.plugin.process_realtime_bus_audio(&mut self.buffers) {
            self.fail(Vst3RenderFailure::from_host(&error));
            if overwrite {
                buffer.clear();
            }
            return;
        }
        let Some(main) = self.buffers.outputs.iter().find(|bus| bus.active) else {
            self.fail(Vst3RenderFailure::ProcessingRejected);
            if overwrite {
                buffer.clear();
            }
            return;
        };
        deliver(main.channels.as_slice(), buffer, frames, overwrite);
    }
}

/// Takes into a renderer only the control values that changed since it last looked.
///
/// The snapshot holds every parameter, and a knob turned in the editor bumps its revision once
/// for all of them. Copying the whole snapshot then overwrote whatever automation had written
/// this block with the editor's stale view of it — a jump on every automated parameter whenever
/// any other one was touched. `seen` is the snapshot as this renderer last read it.
fn adopt_changed_parameters(
    snapshot: impl Fn(usize) -> Option<f32>,
    seen: &mut [f32],
    values: &mut [f32],
    dirty: &mut [bool],
) {
    for index in 0..values.len() {
        let Some(value) = snapshot(index) else {
            continue;
        };
        if value.to_bits() == seen[index].to_bits() {
            continue;
        }
        seen[index] = value;
        if value.to_bits() != values[index].to_bits() {
            values[index] = value;
            dirty[index] = true;
        }
    }
}

fn realtime_batch_fits(
    events: usize,
    parameter_points: usize,
    unknown_parameter_points: usize,
    points_per_parameter: &[u8],
) -> bool {
    events <= vst3_host::plugin::REALTIME_EVENT_CAPACITY
        && parameter_points <= vst3_host::plugin::REALTIME_PARAMETER_CAPACITY
        && unknown_parameter_points <= PARAMETER_POINTS_PER_ID
        && points_per_parameter
            .iter()
            .all(|&count| usize::from(count) <= PARAMETER_POINTS_PER_ID)
}

fn process_context_is_valid(
    context: &ProcessContext,
    buffer_frames: usize,
    prepare: &PrepareContext,
) -> bool {
    context.sample_rate.is_finite()
        && context.sample_rate > 0.0
        && context.sample_rate.to_bits() == prepare.sample_rate.to_bits()
        && context.bpm.is_finite()
        && context.bpm > 0.0
        && context.block_frames == buffer_frames
        && buffer_frames <= prepare.max_block_frames
}

impl Parameterized for Vst3Effect {
    fn parameters(&self) -> &[ParamDescriptor] {
        &self.0.parameters
    }
    fn param(&self, id: ParamId) -> f32 {
        self.0.values.get(id.index()).copied().unwrap_or(0.0)
    }
    fn set_param(&mut self, id: ParamId, value: f32) {
        self.0.set_param(id, value);
    }
}
impl Effect for Vst3Effect {
    /// VST3 marks `process` as called on "the processing thread" without promising which OS
    /// thread that is: `setProcessing` may come on the UI thread or the processing one, and a
    /// host's prefetch mode runs `process` on threads other than the realtime one. Nothing on
    /// this side of the call minds either: teardown already waits for the owning thread, and
    /// the realtime path checks no thread. Vital, DDSP Synth, SNAP and DDSP Effect rendered
    /// bit for bit the same on Rayon workers as on the caller's thread.
    fn bound_to_one_thread(&self) -> bool {
        false
    }

    fn descriptor(&self) -> PluginDescriptor {
        self.0.descriptor.clone()
    }
    fn prepare(&mut self, ctx: &PrepareContext) {
        self.0.prepare(ctx);
    }
    fn reset(&mut self) {
        self.0.reset_processing_state();
    }
    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        self.0.render(buffer, &[], false, None, ctx);
    }
    fn wants_sidechain(&self) -> bool {
        self.0.sidechain
    }
    fn process_with_sidechain(
        &mut self,
        buffer: &mut AudioBuffer,
        sidechain: &AudioBuffer,
        ctx: &ProcessContext,
    ) {
        self.0.render(buffer, &[], false, Some(sidechain), ctx);
    }
    fn latency_frames(&self) -> usize {
        self.0.latency
    }
}
impl Parameterized for Vst3Instrument {
    fn parameters(&self) -> &[ParamDescriptor] {
        &self.0.parameters
    }
    fn param(&self, id: ParamId) -> f32 {
        self.0.values.get(id.index()).copied().unwrap_or(0.0)
    }
    fn set_param(&mut self, id: ParamId, value: f32) {
        self.0.set_param(id, value);
    }
}
impl Instrument for Vst3Instrument {
    /// VST3 marks `process` as called on "the processing thread" without promising which OS
    /// thread that is: `setProcessing` may come on the UI thread or the processing one, and a
    /// host's prefetch mode runs `process` on threads other than the realtime one. Nothing on
    /// this side of the call minds either: teardown already waits for the owning thread, and
    /// the realtime path checks no thread. Vital, DDSP Synth, SNAP and DDSP Effect rendered
    /// bit for bit the same on Rayon workers as on the caller's thread.
    fn bound_to_one_thread(&self) -> bool {
        false
    }

    fn descriptor(&self) -> PluginDescriptor {
        self.0.descriptor.clone()
    }
    fn prepare(&mut self, ctx: &PrepareContext) {
        self.0.prepare(ctx);
    }
    fn reset(&mut self) {
        self.0.reset_voices();
    }
    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        self.0.render(out, events, true, None, ctx);
    }
}

fn describe_parameters(raw: &[Parameter]) -> (Vec<ParamDescriptor>, Vec<u32>) {
    let mut descriptions = Vec::with_capacity(raw.len());
    let mut ids = Vec::with_capacity(raw.len());
    for parameter in raw {
        let index = descriptions.len() as u32;
        let mut descriptor = ParamDescriptor {
            id: ParamId(index),
            key: Cow::Owned(format!("vst3.{}", parameter.id)),
            name: Cow::Owned(parameter.name.clone()),
            min: 0.0,
            max: 1.0,
            default: parameter.default.clamp(0.0, 1.0) as f32,
            unit: unit_of(parameter),
            curve: auris_core::param::ParamValueCurve::Linear,
            steps: (parameter.step_count > 0).then_some(parameter.step_count as u32 + 1),
            choices: Cow::Owned(Vec::new()),
            read_only: parameter.is_read_only,
            description: Cow::Borrowed(""),
        };
        if parameter.is_boolean() {
            descriptor.unit = ParamUnit::Toggle;
        }
        descriptions.push(descriptor);
        ids.push(parameter.id);
    }
    (descriptions, ids)
}

fn unit_of(parameter: &Parameter) -> ParamUnit {
    if parameter.is_boolean() {
        return ParamUnit::Toggle;
    }
    match parameter.unit.trim().to_ascii_lowercase().as_str() {
        "db" => ParamUnit::Decibels,
        "hz" | "khz" => ParamUnit::Hertz,
        "s" | "sec" => ParamUnit::Seconds,
        "ms" => ParamUnit::Milliseconds,
        "%" => ParamUnit::Percent,
        "bpm" => ParamUnit::Bpm,
        _ => ParamUnit::Plain,
    }
}

/// One class's kind and browser group, from its own sub-categories when the factory gave them.
///
/// A bundle can export instruments and effects side by side, and `bundle_category` and
/// `bundle_midi_input` describe only its first audio class. A class that names itself is taken at
/// its word, without the MIDI-input guess, which also belongs to that first class.
fn class_kind(
    sub_categories: &str,
    bundle_category: &str,
    bundle_midi_input: bool,
) -> (PluginKind, PluginCategory) {
    let (category, midi_input) = match sub_categories.trim().is_empty() {
        true => (bundle_category, bundle_midi_input),
        false => (sub_categories, false),
    };
    let kind = kind_of(category, midi_input);
    (kind, category_of(category, kind))
}

fn kind_of(category: &str, midi_input: bool) -> PluginKind {
    let lower = category.to_ascii_lowercase();
    if lower.contains("instrument")
        || lower.contains("synth")
        || (midi_input && !lower.contains("fx"))
    {
        PluginKind::Instrument
    } else {
        PluginKind::Effect
    }
}

fn category_of(category: &str, kind: PluginKind) -> PluginCategory {
    let value = category.to_ascii_lowercase();
    for (needle, category) in [
        ("reverb", PluginCategory::Reverb),
        ("delay", PluginCategory::Delay),
        ("dynamics", PluginCategory::Dynamics),
        ("compress", PluginCategory::Dynamics),
        ("eq", PluginCategory::Equalizer),
        ("filter", PluginCategory::Equalizer),
        ("distortion", PluginCategory::Distortion),
        ("modulation", PluginCategory::Modulation),
        ("analyzer", PluginCategory::Utility),
        ("drum", PluginCategory::Drum),
        ("sampler", PluginCategory::Sampler),
        ("synth", PluginCategory::Synth),
    ] {
        if value.contains(needle) {
            return category;
        }
    }
    if kind == PluginKind::Instrument {
        PluginCategory::Synth
    } else {
        PluginCategory::Other
    }
}

/// What one Auris event is sent to a VST3 plugin as.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Routed {
    /// An ordinary MIDI-shaped event.
    Midi(MidiEvent),
    /// A note-on `cents` away from `note`, the VST3 note-on's own tuning.
    Tuned {
        /// The plugin key: the one nearest where the note sounds.
        note: u8,
        /// MIDI velocity.
        velocity: u8,
        /// Cents from `note` to where the note sounds.
        cents: f32,
    },
}

/// Cents smaller than this are none: a note on its key goes as an ordinary note-on.
const ON_THE_KEY_CENTS: f32 = 0.01;

/// How `event` is sent, remembering in `sent_keys` which plugin key a note-on went out on so its
/// note-off can name the same one.
///
/// A note goes out on the key nearest where it sounds: a plugin then picks the samples and the
/// keyboard tracking of that pitch, and one that ignores the VST3 tuning field still plays the
/// nearest semitone. A velocity of zero is a release, so it is sent as one, by the key's last
/// plugin key, like any other.
fn routed_event(event: NoteEvent, sent_keys: &mut [u8; 128]) -> Routed {
    match event {
        NoteEvent::NoteOn {
            key,
            pitch,
            velocity,
            ..
        } => {
            let key = key.min(127);
            let velocity = midi_velocity(velocity);
            if velocity == 0 {
                return Routed::Midi(translate_event(
                    NoteEvent::NoteOff { frame: 0, key },
                    sent_keys,
                ));
            }
            let pitch = if pitch.is_finite() {
                pitch
            } else {
                f32::from(key)
            };
            let note = pitch.round().clamp(0.0, 127.0) as u8;
            sent_keys[usize::from(key)] = note;
            let cents = (pitch - f32::from(note)) * 100.0;
            match cents.abs() < ON_THE_KEY_CENTS {
                true => Routed::Midi(MidiEvent::NoteOn {
                    channel: MidiChannel::Ch1,
                    note,
                    velocity,
                }),
                false => Routed::Tuned {
                    note,
                    velocity,
                    cents,
                },
            }
        }
        other => Routed::Midi(translate_event(other, sent_keys)),
    }
}

fn translate_event(event: NoteEvent, sent_keys: &[u8; 128]) -> MidiEvent {
    let channel = MidiChannel::Ch1;
    match event {
        NoteEvent::NoteOn {
            key: pitch,
            velocity,
            ..
        } => MidiEvent::NoteOn {
            channel,
            note: pitch,
            velocity: midi_velocity(velocity),
        },
        NoteEvent::NoteOff { key, .. } => MidiEvent::NoteOff {
            channel,
            note: sent_keys[usize::from(key.min(127))],
            velocity: 0,
        },
        NoteEvent::AllNotesOff { .. } => MidiEvent::ControlChange {
            channel,
            controller: 123,
            value: 0,
        },
        NoteEvent::AllSoundOff { .. } => MidiEvent::ControlChange {
            channel,
            controller: 120,
            value: 0,
        },
        NoteEvent::PitchBend { semitones, .. } => MidiEvent::PitchBend {
            channel,
            value: (8192.0 + semitones.clamp(-2.0, 2.0) * 4096.0)
                .round()
                .clamp(0.0, 16383.0) as u16,
        },
        NoteEvent::Controller { number, value, .. } => MidiEvent::ControlChange {
            channel,
            controller: number,
            value: (value.clamp(0.0, 1.0) * 127.0).round() as u8,
        },
    }
}

fn midi_velocity(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 127.0).round() as u8
}

fn note_event_is_valid(event: &NoteEvent, frames: usize) -> bool {
    if event.frame() as usize >= frames {
        return false;
    }
    match *event {
        NoteEvent::NoteOn {
            key: pitch,
            velocity,
            ..
        } => pitch <= 127 && velocity.is_finite(),
        NoteEvent::NoteOff { key: pitch, .. } => pitch <= 127,
        NoteEvent::Controller { number, value, .. } => number <= 127 && value.is_finite(),
        NoteEvent::AllNotesOff { frame } | NoteEvent::AllSoundOff { frame } => frame == 0,
        NoteEvent::PitchBend { semitones, .. } => semitones.is_finite(),
    }
}

fn copy_into_bus(channels: &mut [Vec<f32>], source: Option<&AudioBuffer>, frames: usize) {
    for (index, channel) in channels.iter_mut().enumerate() {
        let copied = source.and_then(|b| b.try_channel(index)).map_or(0, |src| {
            let count = frames.min(src.len()).min(channel.len());
            channel[..count].copy_from_slice(&src[..count]);
            count
        });
        let end = frames.min(channel.len());
        channel[copied.min(end)..end].fill(0.0);
    }
}

fn deliver(channels: &[Vec<f32>], target: &mut AudioBuffer, frames: usize, overwrite: bool) {
    if channels.is_empty() {
        if overwrite {
            target.clear();
        }
        return;
    }
    // A mono insert replaces the entire signal. Leaving the other side dry would mix the
    // original voice back into a singer strip when the engine folds its channels to mono.
    for index in 0..target.channel_count() {
        let source = &channels[index % channels.len()];
        let count = frames.min(source.len());
        target.channel_mut(index)[..count].copy_from_slice(&source[..count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_searches_the_per_user_vst3_install_location() {
        let local = std::env::var_os("LOCALAPPDATA").expect("Windows local app data directory");
        let user_plugins = PathBuf::from(local)
            .join("Programs")
            .join("Common")
            .join("VST3");
        assert!(vst3_search_paths(&[]).contains(&user_plugins));
    }

    #[test]
    fn a_mono_effect_replaces_both_channels_without_leaking_dry_audio() {
        let wet = vec![vec![0.25; 8]];
        let mut buffer = AudioBuffer::from_planar(vec![vec![0.9; 8]; 2], 48_000.0).unwrap();
        deliver(&wet, &mut buffer, 8, false);
        for channel in buffer.channels() {
            assert_eq!(channel, &[0.25; 8], "only the wet signal remains");
        }
    }

    #[test]
    fn a_silent_mono_effect_silences_both_channels() {
        let wet = vec![vec![0.0; 8]];
        let mut buffer = AudioBuffer::from_planar(vec![vec![0.9; 8]; 2], 48_000.0).unwrap();
        deliver(&wet, &mut buffer, 8, false);
        assert_eq!(buffer.peak(), 0.0, "dry audio must not bypass the insert");
    }

    #[test]
    fn a_stereo_effect_preserves_both_processed_channels() {
        let wet = vec![vec![0.25; 8], vec![-0.5; 8]];
        let mut buffer = AudioBuffer::from_planar(vec![vec![0.9; 8]; 2], 48_000.0).unwrap();
        deliver(&wet, &mut buffer, 8, false);
        assert_eq!(buffer.channels(), wet.as_slice());
    }

    #[test]
    fn an_empty_output_silences_instruments_and_passes_effects_through() {
        for overwrite in [false, true] {
            let mut buffer = AudioBuffer::from_planar(vec![vec![0.9; 8]; 2], 48_000.0).unwrap();
            deliver(&[], &mut buffer, 8, overwrite);
            let expected = if overwrite { 0.0 } else { 0.9 };
            for channel in buffer.channels() {
                assert_eq!(channel, &[expected; 8]);
            }
        }
    }

    #[test]
    fn parameter_descriptors_preserve_read_only_and_discrete_metadata() {
        let raw = Parameter {
            id: 99,
            name: "Meter".into(),
            value: 0.5,
            min: 0.0,
            max: 1.0,
            default: 0.5,
            unit: "dB".into(),
            step_count: 4,
            can_automate: false,
            is_read_only: true,
            is_bypass: false,
            flags: 0,
        };
        let (descriptors, ids) = describe_parameters(&[raw]);
        assert_eq!(ids, [99]);
        assert!(descriptors[0].read_only);
        assert_eq!(descriptors[0].steps, Some(5));
        assert_eq!(descriptors[0].min, 0.0);
        assert_eq!(descriptors[0].max, 1.0);
    }

    #[test]
    fn an_editor_change_moves_only_the_parameter_it_changed() {
        // Automation has written parameter 0 this block; the editor then turned parameter 1.
        let snapshot = [0.2f32, 0.9, 0.5];
        let mut seen = vec![0.2f32, 0.4, 0.5];
        let mut values = vec![0.75f32, 0.4, 0.5];
        let mut dirty = vec![true, false, false];
        adopt_changed_parameters(
            |index| snapshot.get(index).copied(),
            &mut seen,
            &mut values,
            &mut dirty,
        );
        assert_eq!(values, [0.75, 0.9, 0.5], "the automated value stands");
        assert_eq!(dirty, [true, true, false]);
        assert_eq!(seen, snapshot);

        // When the editor moves the automated parameter itself, the editor wins until the lane
        // writes again.
        let snapshot = [0.3f32, 0.9, 0.5];
        adopt_changed_parameters(
            |index| snapshot.get(index).copied(),
            &mut seen,
            &mut values,
            &mut dirty,
        );
        assert_eq!(values[0], 0.3);
    }

    #[test]
    fn each_class_of_a_shell_bundle_is_classified_by_its_own_sub_categories() {
        // The bundle-level category is the first class's: an instrument, with MIDI input.
        let bundle = ("Instrument|Synth", true);
        assert_eq!(
            class_kind("Fx|Delay", bundle.0, bundle.1),
            (PluginKind::Effect, PluginCategory::Delay)
        );
        assert_eq!(
            class_kind("Fx|Analyzer", bundle.0, bundle.1),
            (PluginKind::Effect, PluginCategory::Utility)
        );
        assert_eq!(
            class_kind("Instrument|Sampler", "Fx|Dynamics", false),
            (PluginKind::Instrument, PluginCategory::Sampler)
        );
        // A class that says nothing still falls back to what the bundle says.
        assert_eq!(
            class_kind("", bundle.0, bundle.1),
            (PluginKind::Instrument, PluginCategory::Synth)
        );
    }
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[test]
    fn ids_are_namespaced() {
        let info = Vst3PluginInfo {
            class_id: "00112233445566778899aabbccddeeff".into(),
            name: "Test".into(),
            vendor: String::new(),
            version: String::new(),
            kind: PluginKind::Effect,
            category: PluginCategory::Other,
            has_gui: false,
        };
        assert_eq!(info.auris_id(), "vst3:00112233445566778899aabbccddeeff");
    }
    #[test]
    fn vst_categories_are_classified_conservatively() {
        assert_eq!(kind_of("Instrument|Synth", true), PluginKind::Instrument);
        assert_eq!(kind_of("Fx|Reverb", false), PluginKind::Effect);
        assert_eq!(
            category_of("Fx|Reverb", PluginKind::Effect),
            PluginCategory::Reverb
        );
    }

    #[test]
    fn oversized_realtime_batches_are_rejected_before_partial_delivery() {
        let event_limit = vst3_host::plugin::REALTIME_EVENT_CAPACITY;
        let parameter_limit = vst3_host::plugin::REALTIME_PARAMETER_CAPACITY;

        assert!(realtime_batch_fits(
            event_limit,
            parameter_limit,
            PARAMETER_POINTS_PER_ID,
            &[PARAMETER_POINTS_PER_ID as u8],
        ));
        assert!(!realtime_batch_fits(event_limit + 1, 0, 0, &[],));
        assert!(!realtime_batch_fits(0, parameter_limit + 1, 0, &[],));
        assert!(!realtime_batch_fits(
            0,
            PARAMETER_POINTS_PER_ID + 1,
            PARAMETER_POINTS_PER_ID + 1,
            &[],
        ));
        assert!(!realtime_batch_fits(
            0,
            PARAMETER_POINTS_PER_ID + 1,
            0,
            &[PARAMETER_POINTS_PER_ID as u8 + 1],
        ));
    }

    #[test]
    fn event_validation_and_note_tracking_match_the_midi_conversion() {
        assert!(note_event_is_valid(&NoteEvent::note_on(0, 127, 1.0), 64,));
        assert!(!note_event_is_valid(
            &NoteEvent::NoteOff { frame: 0, key: 128 },
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::Controller {
                frame: 0,
                number: 128,
                value: 0.5,
            },
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::AllNotesOff { frame: 1 },
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::NoteOff { frame: 64, key: 60 },
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::note_on(0, 60, f32::NAN),
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::Controller {
                frame: 0,
                number: 1,
                value: f32::INFINITY,
            },
            64,
        ));
        assert!(!note_event_is_valid(
            &NoteEvent::PitchBend {
                frame: 0,
                semitones: f32::NAN,
            },
            64,
        ));
        assert_eq!(midi_velocity(0.0), 0);
        assert_eq!(midi_velocity(f32::NAN), 0);
        assert_eq!(midi_velocity(1.0), 127);
    }

    fn retuned(key: u8, pitch: f32) -> NoteEvent {
        NoteEvent::NoteOn {
            frame: 0,
            key,
            pitch,
            velocity: 1.0,
        }
    }

    #[test]
    fn a_retuned_note_goes_out_on_the_nearest_key_with_the_rest_in_cents() {
        let mut sent = std::array::from_fn(|key| key as u8);
        // 31-tone equal temperament's key 61, 38.7 cents above middle C.
        let Routed::Tuned {
            note,
            velocity,
            cents,
        } = routed_event(retuned(61, 60.387), &mut sent)
        else {
            panic!("a note between the keys carries its tuning");
        };
        assert_eq!((note, velocity), (60, 127));
        assert!((cents - 38.7).abs() < 0.01, "{cents}");
        // Its release names the key it went out on, which is how the plugin finds it.
        assert_eq!(
            routed_event(NoteEvent::NoteOff { frame: 0, key: 61 }, &mut sent),
            Routed::Midi(MidiEvent::NoteOff {
                channel: MidiChannel::Ch1,
                note: 60,
                velocity: 0
            })
        );
        // A velocity of zero is that release too.
        assert_eq!(
            routed_event(
                NoteEvent::NoteOn {
                    frame: 0,
                    key: 61,
                    pitch: 60.387,
                    velocity: 0.0
                },
                &mut sent
            ),
            routed_event(NoteEvent::NoteOff { frame: 0, key: 61 }, &mut sent)
        );
    }

    #[test]
    fn a_note_on_its_key_is_the_ordinary_note_on_it_always_was() {
        let mut sent = std::array::from_fn(|key| key as u8);
        assert_eq!(
            routed_event(NoteEvent::note_on(0, 64, 1.0), &mut sent),
            Routed::Midi(MidiEvent::NoteOn {
                channel: MidiChannel::Ch1,
                note: 64,
                velocity: 127
            })
        );
        // And a key moved a whole number of semitones is an ordinary note-on at the key it
        // moved to.
        assert_eq!(
            routed_event(retuned(91, 72.0), &mut sent),
            Routed::Midi(MidiEvent::NoteOn {
                channel: MidiChannel::Ch1,
                note: 72,
                velocity: 127
            })
        );
        assert_eq!(
            routed_event(NoteEvent::NoteOff { frame: 0, key: 91 }, &mut sent),
            Routed::Midi(MidiEvent::NoteOff {
                channel: MidiChannel::Ch1,
                note: 72,
                velocity: 0
            })
        );
    }

    #[test]
    fn process_context_is_preflighted_before_realtime_queues_are_touched() {
        let prepare = PrepareContext::new(48_000.0, 512, 2);
        let valid = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
        assert!(process_context_is_valid(&valid, 256, &prepare));

        let mut invalid = valid;
        invalid.bpm = f64::NAN;
        assert!(!process_context_is_valid(&invalid, 256, &prepare));
        invalid = valid;
        invalid.sample_rate = 44_100.0;
        assert!(!process_context_is_valid(&invalid, 256, &prepare));
        invalid = valid;
        invalid.block_frames = 128;
        assert!(!process_context_is_valid(&invalid, 256, &prepare));
        let oversized = ProcessContext::realtime(48_000.0, 513, 0, 120.0, true);
        assert!(!process_context_is_valid(&oversized, 513, &prepare));
    }

    #[test]
    fn parameter_snapshot_publishes_the_latest_value_without_a_mutex() {
        let snapshot = ParameterSnapshot::new(&[0.25]);
        let before = snapshot.revision();

        assert!(snapshot.publish(0, 0.75));
        assert_eq!(snapshot.value(0), Some(0.75));
        assert_ne!(snapshot.revision(), before);
        let unchanged = snapshot.revision();
        assert!(!snapshot.publish(0, 0.75));
        assert_eq!(snapshot.revision(), unchanged);
    }

    #[test]
    fn parameter_snapshot_release_publishes_to_a_concurrent_renderer() {
        const WRITES: u64 = 10_000;
        let snapshot = Arc::new(ParameterSnapshot::new(&[0.0]));
        let target_revision = snapshot.revision() + WRITES;
        let writer_snapshot = Arc::clone(&snapshot);
        let writer = std::thread::spawn(move || {
            for index in 1..=WRITES {
                assert!(writer_snapshot.publish(0, index as f32));
            }
        });

        while snapshot.revision() < target_revision {
            std::hint::spin_loop();
        }
        assert_eq!(snapshot.value(0), Some(WRITES as f32));
        writer.join().unwrap();
    }

    #[test]
    fn renderer_failure_preserves_the_first_reason_until_the_ui_takes_it() {
        let failure = AtomicU32::new(Vst3RenderFailure::NONE);
        assert!(
            failure
                .compare_exchange(
                    Vst3RenderFailure::NONE,
                    Vst3RenderFailure::CAPACITY,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
        );
        let _ = failure.compare_exchange(
            Vst3RenderFailure::NONE,
            Vst3RenderFailure::PROCESSING,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        assert_eq!(
            Vst3RenderFailure::decode(failure.swap(Vst3RenderFailure::NONE, Ordering::AcqRel)),
            Some(Vst3RenderFailure::RealtimeCapacityExceeded)
        );
        assert_eq!(
            Vst3RenderFailure::decode(failure.load(Ordering::Acquire)),
            None
        );
    }

    #[test]
    fn render_owned_values_are_destroyed_only_after_owner_thread_service() {
        struct DropProbe(Arc<AtomicUsize>);
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let drops = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let returned = Arc::new(ArrayQueue::new(1));
        let deferred = DeferredOwnerDrop::new(
            DropProbe(Arc::clone(&drops)),
            Arc::clone(&returned),
            &active,
        );

        std::thread::spawn(move || drop(deferred)).join().unwrap();
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        assert_eq!(active.load(Ordering::Relaxed), 0);

        let returned = returned.pop().expect("render value returns to its owner");
        drop(ManuallyDrop::into_inner(returned));
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    struct CountedDrop(Arc<AtomicUsize>);
    impl Drop for CountedDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn counted() -> (Arc<AtomicUsize>, impl Fn() -> CountedDrop) {
        let drops = Arc::new(AtomicUsize::new(0));
        let make = {
            let drops = Arc::clone(&drops);
            move || CountedDrop(Arc::clone(&drops))
        };
        (drops, make)
    }

    #[test]
    fn a_retired_instance_is_released_only_once_its_grace_has_passed() {
        let (drops, make) = counted();
        let mut releasing = Releasing::new();
        let retired_at = Instant::now();
        releasing.retire(make(), retired_at);

        releasing.release_due(retired_at);
        releasing.release_due(retired_at + RELEASE_GRACE - Duration::from_millis(1));
        assert_eq!(drops.load(Ordering::Relaxed), 0, "still inside its grace");

        releasing.release_due(retired_at + RELEASE_GRACE);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn retiring_past_the_limit_releases_the_oldest_first() {
        let (drops, make) = counted();
        let mut releasing = Releasing::new();
        // Retired long enough ago that releasing them does not have to wait.
        let long_ago = Instant::now() - RELEASE_GRACE;
        for _ in 0..MAX_RELEASING {
            releasing.retire(make(), long_ago);
        }
        assert_eq!(drops.load(Ordering::Relaxed), 0);

        releasing.retire(make(), Instant::now());
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(releasing.waiting_on(thread::current().id()), MAX_RELEASING);
    }

    #[test]
    fn releasing_everything_waits_out_the_grace() {
        let (drops, make) = counted();
        let mut releasing = Releasing::new();
        let retired_at = Instant::now();
        releasing.retire(make(), retired_at);
        releasing.retire(make(), retired_at);

        releasing.release_all();
        assert!(retired_at.elapsed() >= RELEASE_GRACE);
        assert_eq!(drops.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_spare_is_reused_only_by_a_healthy_renderer_of_the_same_setup() {
        let wanted = RenderConfig {
            sample_rate: 48_000.0,
            block_size: 512,
            mode: ProcessMode::Realtime,
        };
        assert!(reusable(wanted, true, wanted));
        assert!(
            !reusable(wanted, false, wanted),
            "a failed renderer's instance"
        );
        for spare in [
            RenderConfig {
                sample_rate: 44_100.0,
                ..wanted
            },
            RenderConfig {
                block_size: 256,
                ..wanted
            },
            RenderConfig {
                mode: ProcessMode::Offline,
                ..wanted
            },
        ] {
            assert!(!reusable(spare, true, wanted), "{spare:?}");
        }
    }

    #[test]
    fn a_thread_keeps_one_spare_the_newest_and_only_for_itself() {
        let mut spares = Spares::new();
        assert_eq!(spares.keep(1), None);
        assert_eq!(spares.keep(2), Some(1), "the older one is displaced");

        let spares = Arc::new(Mutex::new(spares));
        let elsewhere = Arc::clone(&spares);
        std::thread::spawn(move || {
            let mut spares = elsewhere.lock().unwrap();
            assert_eq!(
                spares.take(),
                None,
                "another thread's spare is not handed out"
            );
            assert_eq!(spares.keep(3), None);
        })
        .join()
        .unwrap();

        let mut spares = spares.lock().unwrap();
        assert_eq!(spares.take(), Some(2));
        assert_eq!(spares.take(), None);
    }

    /// Set `AURIS_VST3_SMOKE_PLUGIN` to an installed VST3 instrument's bundle to run this.
    #[test]
    #[ignore = "requires AURIS_VST3_SMOKE_PLUGIN to name an installed VST3 instrument"]
    fn renderers_built_one_after_another_load_the_plugin_once() {
        let path = PathBuf::from(
            std::env::var_os("AURIS_VST3_SMOKE_PLUGIN")
                .expect("AURIS_VST3_SMOKE_PLUGIN must name a VST3 bundle"),
        );
        let info = plugins_in(&path)
            .unwrap()
            .into_iter()
            .find(|info| info.kind == PluginKind::Instrument)
            .expect("the bundle must expose an instrument");
        let prepare = PrepareContext::new(48_000.0, 512, 2);
        let control = Vst3Plugin::load(&path, &info.class_id, &prepare).unwrap();
        let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
        let mut peak = 0.0_f32;
        for edit in 0..24 {
            let mut instrument = control.instrument().unwrap();
            Instrument::prepare(&mut instrument, &prepare);
            let mut out = AudioBuffer::from_planar(vec![vec![0.0; 512]; 2], 48_000.0).unwrap();
            let struck = [NoteEvent::note_on(0, 60 + (edit % 12) as u8, 0.9)];
            for block in 0..16 {
                let events: &[NoteEvent] = if block == 0 { &struck } else { &[] };
                instrument.process(events, &mut out, &context);
                peak = peak.max(out.peak());
            }
            assert!(!instrument.processing_failed(), "edit {edit}");
            // The engine drops a replaced graph on a thread of its own.
            std::thread::spawn(move || drop(instrument)).join().unwrap();
        }
        assert_eq!(control.shared.render_loads.load(Ordering::Relaxed), 1);
        assert!(peak > 0.0, "a reused instance must still sound");
    }

    #[test]
    fn an_instance_is_released_only_by_the_thread_that_retired_it() {
        let (drops, make) = counted();
        let releasing = Arc::new(Mutex::new(Releasing::new()));
        let long_ago = Instant::now() - RELEASE_GRACE;
        {
            let releasing = Arc::clone(&releasing);
            let value = make();
            std::thread::spawn(move || releasing.lock().unwrap().retire(value, long_ago))
                .join()
                .unwrap();
        }

        let mut releasing = Arc::into_inner(releasing).unwrap().into_inner().unwrap();
        releasing.release_due(Instant::now());
        releasing.release_all();
        drop(releasing);
        assert_eq!(
            drops.load(Ordering::Relaxed),
            0,
            "an instance whose thread is gone is leaked, never released elsewhere"
        );
    }
}
