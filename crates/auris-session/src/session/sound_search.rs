//! Bounded text discovery and reusable acoustic search over exact library preset addresses.

use super::{Session, SoundEnvelope, TimbreMapControl, TimbreSound};
use crate::prelude::*;
use crate::{EnvelopeTargets, SoundAxes, TimbreCharacter, TimbreTargets};
use auris_core::plugin::{Instrument, PluginState, PrepareContext};
use auris_dsp::timbre::{NOTE_FEATURE_COUNT, TimbreStandardization};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub(crate) mod native;

/// One bounded sound search shared by saved-file and live-session frontends.
///
/// With only `name` (or nothing) it pages through the catalogue by name. Any of `like`, `audio`,
/// `targets` or `envelope` ranks measured sounds acoustically instead; the first such request
/// starts a background measurement and answers `status: indexing` until it finishes.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SoundSearch {
    /// Case-insensitive words that must all occur in the name, library, vendor or provider
    /// tags, e.g. `saw lead` or `Surge bass`. Omit to browse.
    #[serde(default)]
    pub name: String,
    /// A sound ID returned by search_instruments: rank by acoustic resemblance to it over the
    /// full measured feature set. The reference itself is left out of the results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
    /// Path to a monophonic instrument audio file (workspace-relative such as `samples/flute.wav`
    /// or an absolute local file path): rank measured sounds by acoustic resemblance to its
    /// timbre. Cannot be combined with `like`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    /// Targets on the sound map's axes, each 0..1. Translate impressions into them yourself:
    /// a soft pad is roughly `{"brightness":0.3,"attack":0.3,"sustain":0.8}`, a pluck
    /// `{"attack":1,"sustain":0.1}`.
    #[serde(default)]
    pub targets: TimbreTargets,
    /// Measured envelope ranges in ms and dB, e.g. `{"attack_ms":{"max":10},"release_ms":{"min":800}}`.
    #[serde(default)]
    pub envelope: Box<EnvelopeTargets>,
    /// Maximum results, 1..50; defaults to 10.
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = 50))]
    pub limit: usize,
    /// Zero-based offset into the matching results; defaults to zero.
    #[serde(default)]
    pub offset: usize,
    /// Optional source and library constraints.
    #[serde(default, flatten)]
    pub filter: SoundFilter,
}

impl Default for SoundSearch {
    fn default() -> Self {
        Self {
            name: String::new(),
            like: None,
            audio: None,
            targets: TimbreTargets::default(),
            envelope: Box::default(),
            limit: default_limit(),
            offset: 0,
            filter: SoundFilter::default(),
        }
    }
}

impl SoundSearch {
    /// Whether the request ranks measured sounds rather than paging by name.
    fn is_acoustic(&self) -> bool {
        self.like.is_some()
            || self.audio.is_some()
            || !self.targets.is_empty()
            || !self.envelope.is_empty()
    }
}
/// Sound origins available to discovery clients.
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SoundSource {
    /// Internal synthesizers.
    Builtin,
    /// Loaded SoundFont presets.
    Soundfont,
    /// CLAP instruments and presets.
    Clap,
    /// VST3 instruments and presets.
    Vst3,
    /// Sounds the user saved: an instrument with its insert chain.
    User,
    /// Sounds shipped with the application: an instrument with its insert chain.
    Factory,
}
/// Constraints applied before pagination or selecting nearest neighbors.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
pub struct SoundFilter {
    /// Restrict results to this source; omit for all sources.
    pub source: Option<SoundSource>,
    /// Case-insensitive library name substring; omit for all libraries.
    pub library: Option<String>,
}
impl SoundFilter {
    fn matches(&self, sound: &Sound) -> bool {
        let source = match self.source {
            None => true,
            Some(SoundSource::Builtin) => matches!(
                sound.source,
                Source::Builtin(_) | Source::BuiltinChoice { .. }
            ),
            Some(SoundSource::Soundfont) => matches!(sound.source, Source::Font(_)),
            Some(SoundSource::Clap) => matches!(sound.source, Source::Clap { .. }),
            Some(SoundSource::Vst3) => matches!(sound.source, Source::Vst3 { .. }),
            Some(SoundSource::User) => matches!(
                sound.source,
                Source::Patch {
                    origin: super::PatchOrigin::User,
                    ..
                }
            ),
            Some(SoundSource::Factory) => matches!(
                sound.source,
                Source::Patch {
                    origin: super::PatchOrigin::Factory,
                    ..
                }
            ),
        };
        source
            && self
                .library
                .as_ref()
                .is_none_or(|name| sound.library.to_lowercase().contains(&name.to_lowercase()))
    }
}
fn default_limit() -> usize {
    10
}

use super::TimbreSource as Source;

#[derive(Clone, Debug)]
struct Sound {
    id: String,
    name: String,
    library: String,
    tags: String,
    source: Source,
    /// The plugin and preset files' metadata when the sound was listed; empty for a sound that
    /// lives in no file. Selection compares it, so a plugin replaced since is refused.
    stamp: String,
}
impl Sound {
    fn new(name: String, library: String, tags: String, source: Source) -> Self {
        Self::stamped(name, library, tags, source, String::new())
    }
    fn stamped(name: String, library: String, tags: String, source: Source, stamp: String) -> Self {
        Self {
            id: format!(
                "sound:{}",
                hex::encode(Sha256::digest(format!("{source:?}|{stamp}")))
            ),
            name,
            library,
            tags,
            source,
            stamp,
        }
    }
    fn value(&self) -> serde_json::Value {
        let source = match &self.source {
            Source::Builtin(_) | Source::BuiltinChoice { .. } => "builtin",
            Source::Font(_) => "soundfont",
            Source::Clap { .. } => "clap",
            Source::Vst3 { .. } => "vst3",
            Source::Patch {
                origin: super::PatchOrigin::User,
                ..
            } => "user",
            Source::Patch {
                origin: super::PatchOrigin::Factory,
                ..
            } => "factory",
        };
        serde_json::json!({"id":self.id,"name":short_text(&self.name,160),"library":short_text(&self.library,160),"source":source})
    }
    fn matches(&self, words: &[String]) -> bool {
        let text = format!("{} {} {}", self.name, self.library, self.tags).to_lowercase();
        words.iter().all(|word| text.contains(word))
    }

    fn retained_bytes(&self) -> usize {
        let bytes = std::mem::size_of::<Self>()
            .saturating_add(self.id.len())
            .saturating_add(self.name.len())
            .saturating_add(self.library.len())
            .saturating_add(self.tags.len())
            .saturating_add(self.stamp.len());
        let source_bytes = match &self.source {
            Source::Builtin(id) | Source::BuiltinChoice { id, .. } => id.len(),
            Source::Font(_) => 0,
            Source::Clap { file, id, preset } => {
                let mut bytes = file.as_os_str().len().saturating_add(id.len());
                if let Some(preset) = preset {
                    bytes = bytes
                        .saturating_add(preset.name.len())
                        .saturating_add(strings_bytes(&preset.plugin_ids))
                        .saturating_add(preset.location.as_ref().map_or(0, String::len))
                        .saturating_add(preset.load_key.as_ref().map_or(0, String::len))
                        .saturating_add(strings_bytes(&preset.features));
                }
                bytes
            }
            Source::Vst3 { file, id, preset } => file
                .as_os_str()
                .len()
                .saturating_add(id.len())
                .saturating_add(match preset {
                    Some(auris_vst3::Vst3Preset::File(path)) => path.as_os_str().len(),
                    _ => 0,
                }),
            // A patch's opaque plugin state can be large; count it as stored.
            Source::Patch { sound, .. } => {
                serde_json::to_vec(sound.as_ref()).map_or(0, |v| v.len())
            }
        };
        bytes.saturating_add(source_bytes)
    }
}

fn strings_bytes(strings: &[String]) -> usize {
    strings
        .len()
        .saturating_mul(std::mem::size_of::<String>())
        .saturating_add(
            strings
                .iter()
                .map(String::len)
                .fold(0usize, usize::saturating_add),
        )
}

/// Every measured sound of one catalog, shared by the agent's acoustic search and the map.
pub(crate) struct AcousticIndex {
    /// Catalog positions, in row order.
    sounds: Vec<usize>,
    /// Standardized full feature rows, for distances.
    rows: Vec<Vec<f64>>,
    /// The rows as measured, for the map's clustering.
    raw_rows: Vec<Vec<f64>>,
    characters: Vec<TimbreCharacter>,
    envelopes: Vec<Option<SoundEnvelope>>,
    skipped: Vec<String>,
    limited: bool,
}
impl AcousticIndex {
    /// Each measured sound's place on the sound map, in row order.
    fn axes(&self) -> Vec<SoundAxes> {
        self.characters
            .iter()
            .zip(&self.envelopes)
            .map(|(c, e)| SoundAxes::new(*c, e.as_ref().map(|e| &e.summary)))
            .collect()
    }
}
#[derive(Default)]
struct IndexState {
    started: bool,
    reference: Option<usize>,
    /// Cancels this measuring run only; a later run gets a fresh one.
    run: TimbreMapControl,
    result: Option<Result<Arc<AcousticIndex>, String>>,
}

impl IndexState {
    fn reset(&mut self) {
        self.run.cancel();
        *self = Self::default();
    }

    fn reset_if_reference_missing(&mut self, reference: usize) -> bool {
        let reusable = match &self.result {
            Some(Ok(index)) => index.sounds.contains(&reference),
            Some(Err(_)) => self.reference == Some(reference),
            None => true,
        };
        if self.result.is_some() && !reusable {
            self.reset();
            true
        } else {
            false
        }
    }
}
struct Catalog {
    key: String,
    fingerprint: String,
    generation: String,
    sounds: Vec<Sound>,
    errors: Vec<String>,
    /// Fonts the document names but could not load, each with its reason; repeated in every
    /// search page so a model looking for one of their sounds learns why it is not there.
    unloaded_fonts: Vec<String>,
    inventory: Vec<serde_json::Value>,
    index: Mutex<IndexState>,
    completed: AtomicUsize,
    /// How many sounds the current measuring run will measure.
    measuring_total: AtomicUsize,
    control: TimbreMapControl,
    native_status: Option<NativePluginStatus>,
    /// The user library file's metadata when it was read; a change rebuilds the catalog.
    user_sounds_stamp: Option<String>,
    program_banks: Vec<(PathBuf, String, Option<String>)>,
    sample_rate: f64,
    registry: Arc<PluginRegistry>,
    font_paths: Vec<(SoundFontId, PathBuf)>,
}
static CATALOGS: OnceLock<Mutex<Vec<Arc<Catalog>>>> = OnceLock::new();
static CATALOG_BUILD: Mutex<()> = Mutex::new(());
const CATALOG_LIMIT: usize = 4;
const CATALOG_SOUND_LIMIT: usize = 16_384;
const CATALOG_SOUND_BYTE_LIMIT: usize = 32 * 1024 * 1024;
const CATALOG_ERROR_LIMIT: usize = 1_024;
const CATALOG_ERROR_CHARACTER_LIMIT: usize = 512;
const ACOUSTIC_WORKER_LIMIT: usize = 4;
/// Most sounds one index measures. Built-ins, saved patches and SoundFont presets come first,
/// so a plugin with thousands of presets cannot push the application's own sounds out.
///
/// The map groups the same index, so this is the grouping's own limit: two numbers that must agree
/// once disagreed, and every map with more than 512 sounds failed to draw.
const ACOUSTIC_SOUND_LIMIT: usize = auris_dsp::timbre::MAX_GROUPED_TIMBRES;
const ACOUSTIC_INDEX_BYTE_LIMIT: usize = 32 * 1024 * 1024;
/// Threads measuring third-party plugin batches at once. Each batch holds one of the plugin
/// worker's four slots while its sounds are measured.
const MEASURING_THREADS: usize = 3;
/// Most presets measured inside one plugin worker process before recycling it.
const WORKER_BATCH_SIZE: usize = 32;

/// Threads for CPU-bound in-process sound measurement (built-in instruments and SoundFonts).
pub(super) fn in_process_measuring_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).clamp(2, 16))
        .unwrap_or(4)
}
const DISCOVERY_FILE_LIMIT: usize = 16_384;
const DISCOVERY_PATH_BYTE_LIMIT: usize = 16 * 1024 * 1024;
const DISCOVERY_ENTRY_LIMIT: usize = 65_536;
const DISCOVERY_DEPTH_LIMIT: usize = 64;
const PLUGIN_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(10);
static ACOUSTIC_WORKERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug, Default)]
struct NativePluginStatus {
    discovered_files: usize,
    listed_files: usize,
    cached_files: usize,
    failed_files: usize,
    truncated: bool,
}

impl NativePluginStatus {
    fn value(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": "worker_process",
            "discovered_files": self.discovered_files,
            "listed_files": self.listed_files,
            "cached_listings": self.cached_files,
            "failed_files": self.failed_files,
            "truncated": self.truncated,
        })
    }
}

/// Native plugin sounds listed for one catalog, with what the listing found out on the way.
#[derive(Clone, Debug, Default)]
struct NativeCatalog {
    program_banks: Vec<(PathBuf, String, Option<String>)>,
    sounds: Vec<Sound>,
    diagnostics: Vec<String>,
    inventory: Vec<serde_json::Value>,
    stamps: Vec<String>,
    status: NativePluginStatus,
}

fn try_discovery_lock(lock: &Mutex<()>) -> Result<MutexGuard<'_, ()>, String> {
    match lock.try_lock() {
        Ok(guard) => Ok(guard),
        Err(std::sync::TryLockError::WouldBlock) => {
            Err("Sound discovery is busy; retry after the current scan finishes".into())
        }
        Err(std::sync::TryLockError::Poisoned(error)) => {
            // The admission mutex carries no catalog state. A panicking builder may leave a
            // reserved cache slot empty, but the cache and handle registries have their own
            // mutexes and invariants, so retaining this poison would only make every future miss
            // fail permanently.
            lock.clear_poison();
            Ok(error.into_inner())
        }
    }
}

/// How long a search waits for another one's scan before it gives up and says the scan is busy.
///
/// Concurrent searches are the ordinary case, not a fault: a composer asks for several sounds at
/// once, and workshop candidates write side by side. Refusing at once cost those composers 52
/// failed calls across 14 logs, retried by hand until the first scan was done — after 3 to 52
/// seconds in all but one. A waiter takes the finished catalog from the cache instead.
const DISCOVERY_WAIT: Duration = Duration::from_secs(60);
/// How often a waiting search looks at the build lock again.
const DISCOVERY_POLL: Duration = Duration::from_millis(100);

/// [`try_discovery_lock`], retried for up to `wait` while nobody cancels.
///
/// Polls rather than blocks, so a scan that hangs holds a waiter for `wait` at most and a
/// cancelled search stops within one poll.
fn wait_for_discovery_lock<'a>(
    lock: &'a Mutex<()>,
    cancelled: Option<&AtomicBool>,
    wait: Duration,
) -> Result<MutexGuard<'a, ()>, String> {
    let deadline = Instant::now() + wait;
    loop {
        match try_discovery_lock(lock) {
            Ok(guard) => return Ok(guard),
            Err(_) => {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "Sound discovery is still busy after waiting {} seconds for another scan; continue other work and search again later",
                        wait.as_secs()
                    ));
                }
                if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err("Sound search was cancelled".into());
                }
                std::thread::sleep(DISCOVERY_POLL);
            }
        }
    }
}

struct AcousticWorkerPermit {
    counter: &'static AtomicUsize,
}

impl AcousticWorkerPermit {
    fn acquire() -> Option<Self> {
        Self::acquire_from(&ACOUSTIC_WORKERS)
    }

    // Keep the atomic API supported by the workspace's minimum Rust version.
    #[allow(deprecated)]
    fn acquire_from(counter: &'static AtomicUsize) -> Option<Self> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |active| {
                (active < ACOUSTIC_WORKER_LIMIT).then_some(active + 1)
            })
            .ok()
            .map(|_| Self { counter })
    }
}

impl Drop for AcousticWorkerPermit {
    fn drop(&mut self) {
        let previous = self.counter.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous > 0);
    }
}

fn reserve_catalog_slot(entries: &mut Vec<Arc<Catalog>>) -> Result<(), String> {
    if entries.len() < CATALOG_LIMIT {
        return Ok(());
    }
    let Some(index) = entries
        .iter()
        .position(|cached| Arc::strong_count(cached) == 1)
    else {
        return Err("Sound discovery is busy; retry after another search finishes".into());
    };
    entries.remove(index).cancel();
    Ok(())
}

#[derive(Default)]
struct CatalogBudget {
    sound_bytes: usize,
    seen: HashSet<String>,
    sounds_truncated: bool,
    errors_truncated: bool,
}

impl CatalogBudget {
    fn push_sound(&mut self, sounds: &mut Vec<Sound>, sound: Sound) -> bool {
        if self.seen.contains(&sound.id) {
            return true;
        }
        let bytes = sound.retained_bytes();
        if sounds.len() >= CATALOG_SOUND_LIMIT
            || self.sound_bytes.saturating_add(bytes) > CATALOG_SOUND_BYTE_LIMIT
        {
            self.sounds_truncated = true;
            return false;
        }
        self.seen.insert(sound.id.clone());
        self.sound_bytes += bytes;
        sounds.push(sound);
        true
    }

    fn push_error(&mut self, errors: &mut Vec<String>, error: impl AsRef<str>) {
        if errors.len() < CATALOG_ERROR_LIMIT {
            errors.push(short_text(error.as_ref(), CATALOG_ERROR_CHARACTER_LIMIT));
        } else if !self.errors_truncated {
            if let Some(last) = errors.last_mut() {
                *last = "Additional sound discovery diagnostics were omitted".into();
            }
            self.errors_truncated = true;
        }
    }

    fn report_sound_limit(&mut self, errors: &mut Vec<String>) {
        if self.sounds_truncated {
            self.push_error(
                errors,
                "The sound catalog reached its bounded metadata limit; narrow the configured plugin paths",
            );
        }
    }
}

fn record_inventory(entries: &mut Vec<serde_json::Value>, entry: serde_json::Value) {
    if entries.len() < CATALOG_ERROR_LIMIT {
        entries.push(entry);
    } else {
        entries[CATALOG_ERROR_LIMIT - 1] = serde_json::json!({
            "kind":"inventory", "status":"truncated", "message":"Additional plugin inventory entries were omitted"
        });
    }
}

/// The plugin search roots, as this catalog will hand them to the discovery worker.
///
/// Nothing here touches the filesystem: a root on a disconnected network volume can block
/// whoever asks about it, and the worker process is the one that should be blocked.
fn root_inventory(extra_paths: &[PathBuf]) -> Vec<serde_json::Value> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for (format, paths) in [
        (
            "clap",
            super::hosted::clap_search_paths()
                .into_iter()
                .chain(extra_paths.iter().cloned())
                .collect::<Vec<_>>(),
        ),
        ("vst3", auris_vst3::vst3_search_paths(extra_paths)),
    ] {
        for path in paths {
            if !seen.insert((format, path.clone())) {
                continue;
            }
            if entries.len() >= CATALOG_ERROR_LIMIT {
                record_inventory(&mut entries, serde_json::json!({}));
                return entries;
            }
            record_inventory(
                &mut entries,
                serde_json::json!({
                    "kind":"root", "format":format, "path":short_text(&path.to_string_lossy(),512),
                    "status":"worker_scan"
                }),
            );
        }
    }
    entries
}

/// Generations and issued handles outlive the four heavyweight catalogs so ordinary cache
/// eviction cannot invalidate an ID between search and selection. This registry is bounded
/// independently because it holds no provider instances or acoustic measurements.
const CATALOG_GENERATION_LIMIT: usize = 256;
const ISSUED_SOUND_LIMIT: usize = 4_096;
const ISSUED_SOUND_BYTE_LIMIT: usize = 8 * 1024 * 1024;

struct IssuedSound {
    sound: Arc<Sound>,
    bytes: usize,
}

struct CatalogGeneration {
    key: String,
    fingerprint: Option<String>,
    token: String,
    sounds: VecDeque<IssuedSound>,
}

#[derive(Default)]
struct IssuedSounds {
    generations: VecDeque<CatalogGeneration>,
    sound_count: usize,
    byte_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IssueStatus {
    Issued,
    Stale,
    TooLarge,
}

impl IssuedSounds {
    fn evict_oldest_generation(&mut self) {
        if let Some(expired) = self.generations.pop_front() {
            self.sound_count -= expired.sounds.len();
            self.byte_count -= expired
                .sounds
                .iter()
                .map(|sound| sound.bytes)
                .sum::<usize>();
        }
    }

    fn generation(&mut self, key: &str, fingerprint: Option<&str>, refresh: bool) -> String {
        if let Some(index) = self.generations.iter().position(|entry| entry.key == key) {
            let mut entry = self
                .generations
                .remove(index)
                .expect("the generation index exists");
            let same_snapshot = match (entry.fingerprint.as_deref(), fingerprint) {
                (_, None) | (None, Some(_)) => true,
                (Some(current), Some(next)) => current == next,
            };
            if !refresh && same_snapshot {
                if entry.fingerprint.is_none() {
                    entry.fingerprint = fingerprint.map(str::to_owned);
                }
                let generation = entry.token.clone();
                self.generations.push_back(entry);
                return generation;
            }
            self.sound_count -= entry.sounds.len();
            self.byte_count -= entry.sounds.iter().map(|sound| sound.bytes).sum::<usize>();
        }
        let generation = crate::transient_id::transient_id("g");
        while self.generations.len() >= CATALOG_GENERATION_LIMIT {
            self.evict_oldest_generation();
        }
        self.generations.push_back(CatalogGeneration {
            key: key.to_string(),
            fingerprint: fingerprint.map(str::to_owned),
            token: generation.clone(),
            sounds: VecDeque::new(),
        });
        generation
    }

    fn restore_generation(&mut self, key: &str, generation: &str, fingerprint: &str) -> bool {
        if let Some(index) = self.generations.iter().position(|entry| entry.key == key) {
            if self.generations[index].token != generation
                || self.generations[index]
                    .fingerprint
                    .as_deref()
                    .is_some_and(|current| current != fingerprint)
            {
                return false;
            }
            let mut entry = self
                .generations
                .remove(index)
                .expect("the generation index exists");
            if entry.fingerprint.is_none() {
                entry.fingerprint = Some(fingerprint.to_owned());
            }
            self.generations.push_back(entry);
            return true;
        }
        while self.generations.len() >= CATALOG_GENERATION_LIMIT {
            self.evict_oldest_generation();
        }
        self.generations.push_back(CatalogGeneration {
            key: key.to_owned(),
            fingerprint: Some(fingerprint.to_owned()),
            token: generation.to_owned(),
            sounds: VecDeque::new(),
        });
        true
    }

    fn issue(&mut self, key: &str, generation: &str, sounds: Vec<IssuedSound>) -> IssueStatus {
        let incoming_bytes = sounds
            .iter()
            .map(|sound| sound.bytes)
            .fold(0usize, usize::saturating_add);
        if sounds.len() > ISSUED_SOUND_LIMIT || incoming_bytes > ISSUED_SOUND_BYTE_LIMIT {
            return IssueStatus::TooLarge;
        }
        let Some(index) = self.generations.iter().position(|entry| entry.key == key) else {
            return IssueStatus::Stale;
        };
        let mut entry = self
            .generations
            .remove(index)
            .expect("the generation index exists");
        if entry.token != generation {
            self.generations.insert(index, entry);
            return IssueStatus::Stale;
        }
        for sound in sounds {
            if let Some(index) = entry
                .sounds
                .iter()
                .position(|issued| issued.sound.id == sound.sound.id)
            {
                let previous = entry
                    .sounds
                    .remove(index)
                    .expect("the issued sound index exists");
                self.sound_count -= 1;
                self.byte_count -= previous.bytes;
            }
            self.byte_count += sound.bytes;
            entry.sounds.push_back(sound);
            self.sound_count += 1;
        }
        self.generations.push_back(entry);
        while self.sound_count > ISSUED_SOUND_LIMIT || self.byte_count > ISSUED_SOUND_BYTE_LIMIT {
            let removed = self
                .generations
                .iter_mut()
                .find_map(|entry| entry.sounds.pop_front());
            let Some(removed) = removed else {
                break;
            };
            self.sound_count -= 1;
            self.byte_count -= removed.bytes;
        }
        IssueStatus::Issued
    }

    fn resolve(&mut self, key: &str, id: &str) -> Option<Arc<Sound>> {
        let index = self.generations.iter().position(|entry| entry.key == key)?;
        let mut entry = self
            .generations
            .remove(index)
            .expect("the generation index exists");
        let Some(sound_index) = entry.sounds.iter().position(|sound| sound.sound.id == id) else {
            self.generations.insert(index, entry);
            return None;
        };
        let sound = entry
            .sounds
            .remove(sound_index)
            .expect("the issued sound index exists");
        let result = Arc::clone(&sound.sound);
        entry.sounds.push_back(sound);
        self.generations.push_back(entry);
        Some(result)
    }
}

static ISSUED_SOUNDS: OnceLock<Mutex<IssuedSounds>> = OnceLock::new();

fn catalog_generation(
    key: &str,
    fingerprint: Option<&str>,
    refresh: bool,
) -> Result<String, String> {
    Ok(ISSUED_SOUNDS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Sound handle lock failed")?
        .generation(key, fingerprint, refresh))
}

fn restore_catalog_generation(catalog: &Catalog) -> Result<bool, String> {
    Ok(ISSUED_SOUNDS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Sound handle lock failed")?
        .restore_generation(&catalog.key, &catalog.generation, &catalog.fingerprint))
}

fn issue_sounds<'a>(
    key: &str,
    generation: &str,
    sounds: impl IntoIterator<Item = &'a Sound>,
) -> Result<(), String> {
    let sounds = sounds.into_iter().collect::<Vec<_>>();
    let bytes = sounds
        .iter()
        .map(|sound| sound.retained_bytes())
        .collect::<Vec<_>>();
    let byte_count = bytes.iter().copied().fold(0usize, usize::saturating_add);
    if sounds.len() > ISSUED_SOUND_LIMIT || byte_count > ISSUED_SOUND_BYTE_LIMIT {
        return Err("Sound selection metadata exceeds the handle budget".into());
    }
    let sounds = sounds
        .into_iter()
        .zip(bytes)
        .map(|(sound, bytes)| IssuedSound {
            bytes,
            sound: Arc::new(sound.clone()),
        })
        .collect();
    match ISSUED_SOUNDS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Sound handle lock failed")?
        .issue(key, generation, sounds)
    {
        IssueStatus::Issued => Ok(()),
        IssueStatus::Stale => Err("Sound search was refreshed; retry the search".into()),
        IssueStatus::TooLarge => Err("Sound selection metadata exceeds the handle budget".into()),
    }
}

fn issued_sound(key: &str, id: &str) -> Result<Arc<Sound>, String> {
    let sound = ISSUED_SOUNDS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Sound handle lock failed")?
        .resolve(key, id)
        .ok_or_else(|| {
            String::from(
                "Unknown or expired sound ID; call search_instruments for this project/session again",
            )
        })?;
    Ok(sound)
}

fn reuse_cached_catalog(
    entries: &mut Vec<Arc<Catalog>>,
    key: &str,
) -> Result<Option<Arc<Catalog>>, String> {
    let Some(index) = entries.iter().position(|catalog| catalog.key == key) else {
        return Ok(None);
    };
    // The caller holds CATALOGS while the issued generation is restored. Keeping this lock order
    // makes the catalog token and its registry entry observable as one cache-hit operation.
    if !restore_catalog_generation(&entries[index])? {
        // A different token belongs to a newer snapshot. Preserve that registry entry and remove
        // this stale heavyweight catalog so the caller rebuilds it under the current generation.
        entries.remove(index).cancel();
        return Ok(None);
    }
    let catalog = entries.remove(index);
    let result = Arc::clone(&catalog);
    entries.push(catalog);
    Ok(Some(result))
}

fn resolve_sound(key: &str, id: &str) -> Result<Sound, String> {
    let sound = issued_sound(key, id)?;
    Ok(sound.as_ref().clone())
}

/// Resolves a handle under the first of `keys` that issued it.
fn resolve_library_sound(keys: &[String], id: &str) -> Result<Sound, String> {
    let mut error = String::from("No sound library scope to resolve in");
    for key in keys {
        match resolve_sound(key, id) {
            Ok(sound) => return Ok(sound),
            Err(failed) => error = failed,
        }
    }
    Err(error)
}

fn generated_sound_id(generation: &str, source_id: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(generation.as_bytes());
    digest.update([0]);
    digest.update(source_id.as_bytes());
    let digest = digest.finalize();
    // Fifteen bytes encode to twenty URL-safe characters. Including `s:` keeps the complete
    // opaque handle at 22 characters, below the public 23-character contract.
    format!(
        "s:{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&digest[..15])
    )
}

/// Immutable snapshot; run discovery on an ordinary worker, never the UI or audio thread.
pub struct SoundLibraryJob {
    key: String,
    registry: Arc<PluginRegistry>,
    sounds: Vec<Sound>,
    sound_bytes: usize,
    base_truncated: bool,
    font_paths: Vec<(SoundFontId, PathBuf)>,
    /// Fonts the document names whose samples are not loaded, each with the reason.
    font_errors: Vec<String>,
    extra_paths: Vec<PathBuf>,
    scan_plugins: bool,
    /// A listing to use instead of asking the worker process; tests only.
    native_snapshot: Option<NativeCatalog>,
    /// The user library file, read on the worker; `None` leaves user sounds out.
    user_sounds: Option<PathBuf>,
    /// Project workspace folder used to resolve workspace-relative audio query paths.
    workspace_folder: PathBuf,
    sample_rate: f64,
}

fn lexical_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn path_identity(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| lexical_path(path))
        .to_string_lossy()
        .into_owned()
}

fn lexical_path_identity(path: &Path) -> String {
    // Preserve case, prefixes, and `..`: resolving any of them without filesystem I/O can merge
    // distinct paths across case-sensitive directories, symlinks, or junctions.
    lexical_path(path).to_string_lossy().into_owned()
}

fn hash_scope_part(digest: &mut Sha256, value: &str) {
    digest.update((value.len() as u64).to_le_bytes());
    digest.update(value.as_bytes());
}

/// What a sound library scope names the document by: its file when it has one, so sessions
/// opening the same file share a snapshot, and otherwise this session's own token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DocumentScope {
    Saved(String),
    Live(String),
}

/// The most earlier identities one document keeps its handles under.
const EARLIER_SCOPE_LIMIT: usize = 4;

impl Session {
    fn document_scope(&self) -> DocumentScope {
        match self.path() {
            Some(path) => DocumentScope::Saved(path_identity(path)),
            None => DocumentScope::Live(self.sound_scope.clone()),
        }
    }

    /// Keeps handles issued before this document moves to `next` usable afterwards.
    ///
    /// The scope names a saved document by its file, so the first Save As would otherwise expire
    /// every sound found before it. A workshop candidate saves a checkpoint after its first edit,
    /// which turned "search, add a track, choose the sound" into a refusal.
    pub(super) fn remember_sound_scope_before_saving_to(&mut self, next: &Path) {
        let current = self.document_scope();
        if current == DocumentScope::Saved(path_identity(next)) {
            return;
        }
        self.earlier_sound_scopes.retain(|scope| *scope != current);
        self.earlier_sound_scopes.push(current);
        if self.earlier_sound_scopes.len() > EARLIER_SCOPE_LIMIT {
            self.earlier_sound_scopes.remove(0);
        }
    }

    pub(super) fn sound_library_scope(&self, extra_paths: &[PathBuf]) -> String {
        self.sound_library_scope_of(&self.document_scope(), extra_paths)
    }

    /// The current scope first, then the ones this same document had before it was saved
    /// elsewhere — the scopes a selection may resolve a handle under.
    fn sound_library_scopes(&self, extra_paths: &[PathBuf]) -> Vec<String> {
        std::iter::once(self.document_scope())
            .chain(self.earlier_sound_scopes.iter().rev().cloned())
            .map(|scope| self.sound_library_scope_of(&scope, extra_paths))
            .collect()
    }

    fn sound_library_scope_of(&self, document: &DocumentScope, extra_paths: &[PathBuf]) -> String {
        let mut digest = Sha256::new();
        digest.update(b"auris-sound-library-scope-v1");
        match document {
            DocumentScope::Saved(path) => {
                digest.update(b"saved");
                hash_scope_part(&mut digest, path);
            }
            DocumentScope::Live(token) => {
                digest.update(b"live");
                hash_scope_part(&mut digest, token);
            }
        }
        digest.update(self.sample_rate().to_bits().to_le_bytes());
        for reference in self.soundfonts() {
            digest.update(reference.id.0.to_le_bytes());
            hash_scope_part(&mut digest, &reference.name);
            hash_scope_part(&mut digest, &format!("{:?}", reference.path));
            digest.update(reference.byte_size.to_le_bytes());
            digest.update([u8::from(self.soundfont_is_loaded(reference.id))]);
        }
        // A successful import must invalidate an already cached search, even for a live song.
        for (info, file) in self.hosted.bundled_instruments() {
            hash_scope_part(&mut digest, "registered-clap");
            hash_scope_part(&mut digest, &info.clap_id);
            hash_scope_part(&mut digest, &lexical_path_identity(file));
        }
        let mut paths = extra_paths
            .iter()
            // Extra roots may name disconnected or network volumes. Their lexical identity is
            // sufficient for scoping and avoids touching every root on the UI thread.
            .map(|path| lexical_path_identity(path))
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        for path in paths {
            hash_scope_part(&mut digest, &path);
        }
        hex::encode(digest.finalize())
    }

    /// Search built-ins, factory sounds, loaded SoundFonts and registered CLAP instruments.
    /// Keep a distinct cache and handle scope from provider scans and user
    /// patches, which may reference arbitrary external plugins or assets.
    pub fn portable_sound_library_job(&self) -> SoundLibraryJob {
        let mut job = self.sound_library_job(&[]).without_plugins();
        job.user_sounds = None;
        job.key = format!("portable:{}", job.key);
        job
    }

    fn portable_sound_scopes(&self) -> Vec<String> {
        self.sound_library_scopes(&[])
            .into_iter()
            .map(|key| format!("portable:{key}"))
            .collect()
    }

    /// Resolve an issued portable search result for an approval card without
    /// opening files. Never resolve native plugin handles from another catalog.
    pub fn portable_sound_label(&self, id: &str) -> Result<String, String> {
        let sound = resolve_library_sound(&self.portable_sound_scopes(), id)?;
        Ok(format!("{} / {}", sound.library, sound.name))
    }

    /// Snapshots loaded libraries and plugin search roots without loading or walking plugins.
    pub fn sound_library_job(&self, extra_paths: &[PathBuf]) -> SoundLibraryJob {
        let key = self.sound_library_scope(extra_paths);
        let fonts = auris_sampler::SoundFontBank::shared();
        let mut sounds = Vec::new();
        let mut budget = CatalogBudget::default();
        for descriptor in self
            .registry()
            .instruments()
            .filter(|descriptor| !auris_sampler::needs_asset(&descriptor.id))
        {
            if let Some(model) = auris_synth::Model::from_id(&descriptor.id)
                && let Some(selector) = model.instrument_selector()
            {
                // Sharing the family description here would match every sibling for "cello".
                for (index, label) in selector.choices.iter().enumerate() {
                    let name = match (model, index) {
                        (auris_synth::Model::TinWhistle, 0) => "Tin Whistle",
                        (auris_synth::Model::TinWhistle, 1) => "Concert Flute",
                        (auris_synth::Model::Violin, 1) => "Solo Violin",
                        (auris_synth::Model::ElectricPiano, 0) => "Tine Piano",
                        (auris_synth::Model::ElectricPiano, 1) => "Reed Piano",
                        (auris_synth::Model::Saxophone, 0) => "Alto Saxophone",
                        (auris_synth::Model::Saxophone, 1) => "Tenor Saxophone",
                        (auris_synth::Model::Saxophone, 2) => "Soprano Saxophone",
                        (auris_synth::Model::Saxophone, 3) => "Baritone Saxophone",
                        _ => label.as_ref(),
                    };
                    let source = if index as f32 == selector.default {
                        Source::Builtin(model.id().into())
                    } else {
                        Source::BuiltinChoice {
                            id: model.id().into(),
                            choice: index as u8,
                        }
                    };
                    let _ = budget.push_sound(
                        &mut sounds,
                        Sound::new(
                            format!("{} / {name}", descriptor.name),
                            "Auris".into(),
                            if index as f32 == selector.default {
                                model.id().into()
                            } else {
                                String::new()
                            },
                            source,
                        ),
                    );
                }
                continue;
            }
            let _ = budget.push_sound(
                &mut sounds,
                Sound::new(
                    descriptor.name.to_string(),
                    "Auris".into(),
                    format!("{} {}", descriptor.id, descriptor.description),
                    Source::Builtin(descriptor.id.to_string()),
                ),
            );
        }
        // Imported instruments are already open. Never scan storage or load a provider here.
        for (info, file) in self.hosted.bundled_instruments() {
            if !budget.push_sound(
                &mut sounds,
                Sound::new(
                    info.name.clone(),
                    format!("CLAP / {}", info.vendor),
                    format!("{} {}", info.clap_id, info.description),
                    Source::Clap {
                        file: file.clone(),
                        id: info.clap_id.clone(),
                        preset: None,
                    },
                ),
            ) {
                break;
            }
        }
        let mut font_paths = Vec::new();
        let font_errors = self
            .soundfonts()
            .filter_map(|reference| self.soundfont_load_error(reference.id))
            .collect();
        for reference in self.soundfonts() {
            if let Some(font) = self.fonts.get(reference.id) {
                fonts.insert(reference.id, font);
                if let Some(path) = reference.path.resolve(self.project_folder()) {
                    font_paths.push((reference.id, path));
                }
                if budget.sounds_truncated {
                    continue;
                }
                for preset in self.soundfont_presets(reference.id) {
                    let tags = if matches!(preset.bank, 0 | 128) && (0..128).contains(&preset.patch)
                    {
                        gm::Program(preset.patch as u8)
                            .label(preset.bank == 128)
                            .to_string()
                    } else {
                        String::new()
                    };
                    if !budget.push_sound(
                        &mut sounds,
                        Sound::new(
                            preset.name,
                            reference.name.clone(),
                            tags,
                            Source::Font(PresetRef {
                                font: reference.id,
                                bank: preset.bank,
                                patch: preset.patch,
                            }),
                        ),
                    ) {
                        break;
                    }
                }
            }
        }
        for patch in crate::factory_sounds() {
            if budget.sounds_truncated {
                break;
            }
            let _ = budget.push_sound(&mut sounds, patch_sound(super::PatchOrigin::Factory, patch));
        }
        SoundLibraryJob {
            key,
            registry: crate::default_registry(fonts),
            sounds,
            sound_bytes: budget.sound_bytes,
            base_truncated: budget.sounds_truncated,
            font_paths,
            font_errors,
            extra_paths: extra_paths.to_vec(),
            // Workshop sessions use registered instruments. Keep explicit provider
            // scans for the timbre map and the normal desktop search paths.
            scan_plugins: !cfg!(target_os = "android") || !extra_paths.is_empty(),
            native_snapshot: None,
            // A unit test must never read the developer's own library.
            user_sounds: (!cfg!(test)).then(crate::SoundBook::path),
            workspace_folder: self.workspace_folder(),
            sample_rate: self.sample_rate(),
        }
    }

    /// Applies a previously discovered exact sound, including native preset state, in one undo step.
    pub fn use_library_sound(
        &mut self,
        track: TrackId,
        id: &str,
        paths: &[PathBuf],
    ) -> Result<(), String> {
        self.require_track(track).map_err(|e| e.to_string())?;
        if !self
            .project
            .track(track)
            .is_some_and(|t| t.kind.is_instrument())
        {
            return Err("Choose an instrument or drum track".into());
        }
        let mut keys = self.sound_library_scopes(paths);
        if paths.is_empty() {
            keys.extend(self.portable_sound_scopes());
        }
        // Selection can run on the UI thread. Resolve only metadata previously issued by a worker;
        // rebuilding a heavy catalog here would synchronously invoke every native provider.
        let source = resolve_library_sound(&keys, id)?;
        if !source.stamp.is_empty() && selection_stamp(&source.source) != source.stamp {
            return Err(
                "The selected plugin, preset or saved sound changed after discovery; refresh the sound search"
                    .into(),
            );
        }
        // Unstamped CLAP entries refer only to the session's registered libraries.
        // Use the same host as manual selection, never a path supplied by the model.
        if let Source::Clap {
            id,
            file,
            preset: None,
        } = &source.source
            && source.stamp.is_empty()
        {
            if !self
                .hosted
                .bundled_instruments()
                .any(|(info, path)| &info.clap_id == id && path == file)
            {
                return Err("The imported instrument is no longer available".into());
            }
            self.set_bundled_clap_instrument(track, id)
                .map_err(|e| e.to_string())?;
        } else {
            self.adopt_library_source(track, &source.name, &source.source)?;
        }
        self.adopt_source_drum_map(track).map_err(|e| e.to_string())
    }

    /// Puts an exactly identified library sound on an instrument track, as one undo step.
    ///
    /// Shared by the agent's search handles and the map's sounds, so both adopt a sound the
    /// same way. A hosted plugin is loaded here, in this process: the track is going to play
    /// it, and from here on it is an ordinary hosted instrument.
    pub(super) fn adopt_library_source(
        &mut self,
        track: TrackId,
        name: &str,
        source: &Source,
    ) -> Result<(), String> {
        let prepare = PrepareContext::new(self.sample_rate(), 512, 2);
        match source.clone() {
            Source::Builtin(_) | Source::BuiltinChoice { .. } => self
                .use_timbre_sound(
                    track,
                    &TimbreSound {
                        name: name.into(),
                        source: source.clone(),
                    },
                )
                .map_err(|e| e.to_string()),
            Source::Font(preset) => self
                .set_track_preset(track, preset)
                .map_err(|e| e.to_string()),
            Source::Patch { sound, .. } => {
                let result = if self.transaction.is_some() {
                    self.apply_sound_in_transaction(track, &sound)
                } else {
                    self.apply_sound(track, &sound)
                };
                result.map_err(|e| e.to_string())
            }
            Source::Clap { file, id, preset } => {
                // SAFETY: the selected ID was discovered from the user's configured plugin library.
                let library =
                    unsafe { auris_clap::ClapLibrary::load(&file) }.map_err(|e| e.to_string())?;
                let mut plugin = library.instantiate(&id).map_err(|e| e.to_string())?;
                if let Some(preset) = preset {
                    plugin.load_preset(&preset)?;
                }
                let audio = plugin
                    .activate_instrument(&prepare)
                    .map_err(|e| e.to_string())?;
                plugin.deactivate_instrument(audio);
                let bytes = plugin.save_state().map_err(|e| e.to_string())?;
                self.collect_hosted_state().map_err(|e| e.to_string())?;
                self.record(crate::Edit::ChangeInstrument);
                self.project.set_hosted_instrument(
                    track,
                    format!("clap:{id}"),
                    auris_core::asset::AssetPath::external(&file),
                );
                self.store_sound_state(track, &bytes);
                self.hosted
                    .install_composed_instrument(track, file, id, plugin);
                self.invalidate_graph();
                Ok(())
            }
            Source::Vst3 { file, id, preset } => {
                let plugin = auris_vst3::Vst3Plugin::load(&file, &id, &prepare)
                    .map_err(|e| e.to_string())?;
                if let Some(preset) = preset {
                    plugin.load_preset(&preset).map_err(|e| e.to_string())?;
                }
                let bytes = plugin.save_state().map_err(|e| e.to_string())?;
                self.collect_hosted_state().map_err(|e| e.to_string())?;
                self.record(crate::Edit::ChangeInstrument);
                self.project.set_hosted_instrument(
                    track,
                    format!("vst3:{id}"),
                    auris_core::asset::AssetPath::external(&file),
                );
                self.store_sound_state(track, &bytes);
                self.vst3
                    .install_composed_instrument(track, file, id, plugin);
                self.invalidate_graph();
                Ok(())
            }
        }
    }
    fn store_sound_state(&mut self, track: TrackId, bytes: &[u8]) {
        if let Some(inner) = self
            .project
            .track_mut(track)
            .and_then(|t| t.kind.as_instrument_mut())
        {
            inner.instrument_state.set_hosted_bytes(bytes);
        }
        self.project.remove_instrument_automation(track);
    }
}

/// The measured sounds a map is drawn from: the same index the agent's acoustic search ranks.
pub(super) struct MapIndex {
    /// Measured sounds, in row order.
    pub(super) sounds: Vec<TimbreSound>,
    /// Their features as measured.
    pub(super) rows: Vec<Vec<f64>>,
    /// Coordinates shared with similarity search.
    pub(super) scaled: Vec<Vec<f64>>,
    pub(super) characters: Vec<TimbreCharacter>,
    pub(super) envelopes: Vec<Option<SoundEnvelope>>,
    /// Sounds that could not be measured, each with why.
    pub(super) skipped: Vec<String>,
    /// Whether measurable sounds were left out to stay within the index's bounds.
    pub(super) limited: bool,
    /// How many measured sounds played in the plugin worker process.
    pub(super) worker_sounds: usize,
    pub(super) registry: Arc<PluginRegistry>,
}

pub(super) struct DrumCatalogSnapshot {
    pub(super) entries: Vec<DrumCatalogEntry>,
    pub(super) registry: Arc<PluginRegistry>,
    pub(super) sample_rate: f64,
    pub(super) font_paths: Vec<(SoundFontId, PathBuf)>,
}

impl SoundLibraryJob {
    /// Whether this job will list installed CLAP and VST3 plugins; tests turn it off.
    pub(super) fn without_plugins(mut self) -> Self {
        self.scan_plugins = false;
        self
    }

    /// The sample rate the job measures at.
    pub(super) fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Builds or reuses the catalog and its acoustic index, waiting for the measurement, and
    /// reports progress through `control`. Cancelling `control` stops the measuring run.
    ///
    /// `refresh` lists plugins again and invalidates cached plugin measurements,
    /// including failures and programs whose contents live outside the plugin file.
    pub(super) fn map_index(
        self,
        control: &TimbreMapControl,
        refresh: bool,
    ) -> Result<MapIndex, String> {
        let started = Instant::now();
        let catalog = loop {
            match self.catalog_with_cancel(refresh, Some(control.flag())) {
                // Every slot of the catalog cache is held by a scan still measuring, or the scan
                // a rescan replaces still holds its catalog for a moment after it was cancelled:
                // a person waiting for the map waits for a slot rather than reading "retry".
                Err(error)
                    if error.contains("retry")
                        && started.elapsed() < DISCOVERY_WAIT
                        && control.check().is_ok() =>
                {
                    std::thread::sleep(DISCOVERY_POLL);
                }
                result => break result?,
            }
        };
        loop {
            {
                let mut state = catalog
                    .index
                    .lock()
                    .map_err(|_| "Acoustic index lock failed")?;
                if matches!(&state.result, Some(Err(error)) if error.contains("cancelled"))
                    || (state.reference.is_some() && matches!(state.result, Some(Err(_))))
                {
                    state.reset();
                }
                if let Some(result) = &state.result {
                    let index = Arc::clone(result.as_ref().map_err(Clone::clone)?);
                    control.report(index.sounds.len(), index.sounds.len());
                    let sounds: Vec<TimbreSound> = index
                        .sounds
                        .iter()
                        .map(|&i| {
                            let sound = &catalog.sounds[i];
                            TimbreSound {
                                name: match &sound.source {
                                    Source::Builtin(_)
                                    | Source::BuiltinChoice { .. }
                                    | Source::Patch { .. } => sound.name.clone(),
                                    _ => format!("{} / {}", sound.library, sound.name),
                                },
                                source: sound.source.clone(),
                            }
                        })
                        .collect();
                    return Ok(MapIndex {
                        worker_sounds: sounds.iter().filter(|s| s.plays_in_worker()).count(),
                        sounds,
                        rows: index.raw_rows.clone(),
                        scaled: index.rows.clone(),
                        characters: index.characters.clone(),
                        envelopes: index.envelopes.clone(),
                        skipped: index.skipped.clone(),
                        limited: index.limited,
                        registry: Arc::clone(&catalog.registry),
                    });
                }
                if control.check().is_err() {
                    state.run.cancel();
                    return Err("cancelled".into());
                }
                if !state.started {
                    let candidates =
                        measurement_candidates(&catalog.sounds, None, ACOUSTIC_SOUND_LIMIT);
                    control.set_worker_sounds(
                        candidates
                            .iter()
                            .filter(|&&i| worker_sound(&catalog.sounds[i].source).is_some())
                            .count(),
                    );
                    match start_index(&catalog, &mut state, None) {
                        Ok(()) => {}
                        // Four indexes are already measuring; wait for a slot like a queue.
                        Err(error) if error.contains("busy") => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            control.report(
                catalog.completed.load(Ordering::Relaxed),
                catalog.measuring_total.load(Ordering::Relaxed),
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Lists every drum kit in the catalog, reusing or refreshing the shared snapshot.
    ///
    /// Returns the catalog entries (with their stable `sound:...` IDs so search results can be
    /// passed directly to `set_instrument` or `setup_tracks`), the prepared registry and the
    /// sample rate.
    pub(super) fn drum_catalog(
        self,
        control: &TimbreMapControl,
        refresh: bool,
    ) -> Result<DrumCatalogSnapshot, String> {
        let sample_rate = self.sample_rate;
        let started = Instant::now();
        let catalog = loop {
            match self.catalog_with_cancel(refresh, Some(control.flag())) {
                Err(error)
                    if error.contains("retry")
                        && started.elapsed() < DISCOVERY_WAIT
                        && control.check().is_ok() =>
                {
                    std::thread::sleep(DISCOVERY_POLL);
                }
                result => break result?,
            }
        };
        let mut entries: Vec<DrumCatalogEntry> = catalog
            .sounds
            .iter()
            .filter(|sound| is_drum_kit_source(&sound.source))
            .map(|sound| {
                let source_kind = match &sound.source {
                    Source::Builtin(_) | Source::BuiltinChoice { .. } => "builtin",
                    Source::Font(_) => "soundfont",
                    Source::Clap { .. } => "clap",
                    Source::Vst3 { .. } => "vst3",
                    Source::Patch {
                        origin: super::PatchOrigin::User,
                        ..
                    } => "user",
                    Source::Patch {
                        origin: super::PatchOrigin::Factory,
                        ..
                    } => "factory",
                };
                DrumCatalogEntry {
                    id: sound.id.clone(),
                    name: match &sound.source {
                        Source::Builtin(_)
                        | Source::BuiltinChoice { .. }
                        | Source::Patch { .. } => sound.name.clone(),
                        _ => format!("{} / {}", sound.library, sound.name),
                    },
                    library: sound.library.clone(),
                    tags: sound.tags.clone(),
                    source_kind,
                    source: sound.source.clone(),
                }
            })
            .collect();
        entries.sort_by_key(|entry| match &entry.source {
            Source::Builtin(_) | Source::BuiltinChoice { .. } => 0u8,
            Source::Patch { .. } => 1,
            Source::Font(_) => 2,
            Source::Clap { .. } | Source::Vst3 { .. } => 3,
        });
        Ok(DrumCatalogSnapshot {
            entries,
            registry: Arc::clone(&catalog.registry),
            sample_rate,
            font_paths: catalog.font_paths.clone(),
        })
    }

    /// Reads bounded scan or measurement diagnostics from the existing snapshot only.
    pub fn diagnostics(&self, offset: usize, limit: usize) -> Result<String, String> {
        if !(1..=16).contains(&limit) {
            return Err("limit must be 1..16".into());
        }
        let catalog = CATALOGS
            .get_or_init(Default::default)
            .lock()
            .map_err(|_| "Sound catalog lock failed")?
            .iter()
            .rev()
            .find(|c| c.key == self.key)
            .cloned()
            .ok_or("No sound snapshot; search_instruments first")?;
        let state = catalog
            .index
            .lock()
            .map_err(|_| "Acoustic index lock failed")?;
        let mut errors = catalog
            .errors
            .iter()
            .map(|error| ("scan", error))
            .collect::<Vec<_>>();
        if let Some(Ok(index)) = &state.result {
            errors.extend(index.skipped.iter().map(|error| ("measurement", error)));
        }
        if let Some(Err(error)) = &state.result {
            errors.push(("index", error));
        }
        let entries = errors
            .iter()
            .map(|(kind, error)| serde_json::json!({"kind":kind,"message":short_text(error,240)}))
            .chain(catalog.inventory.iter().cloned())
            .skip(offset)
            .take(limit)
            .collect::<Vec<_>>();
        let total = errors.len() + catalog.inventory.len();
        if offset > total {
            return Err("offset exceeds diagnostic count".into());
        }
        let next = offset + entries.len();
        Ok(serde_json::json!({"entries":entries,"total":total,"error_count":errors.len(),"next_offset":(next<total).then_some(next)}).to_string())
    }
    /// Returns a bounded search response. First acoustic use starts a background index and
    /// returns `status: indexing`; subsequent calls report progress or completed neighbors.
    pub fn run(self, request: SoundSearch, refresh: bool) -> Result<String, String> {
        self.run_inner(request, refresh, None)
    }

    /// [`Self::run`], stopping early once `cancelled` is set — for a frontend whose user can
    /// close what asked.
    pub fn run_cancellable(
        self,
        request: SoundSearch,
        refresh: bool,
        cancelled: &AtomicBool,
    ) -> Result<String, String> {
        self.run_inner(request, refresh, Some(cancelled))
    }

    /// Run up to eight searches on this snapshot in request order. Only the first
    /// search refreshes the catalog so earlier sound handles remain usable.
    pub fn run_batch(
        &self,
        requests: Vec<SoundSearch>,
        refresh: bool,
        cancelled: Option<&AtomicBool>,
    ) -> Result<String, String> {
        if !(1..=8).contains(&requests.len()) {
            return Err("requests must contain 1..8 search entries".into());
        }
        let mut results = Vec::with_capacity(requests.len());
        for (index, request) in requests.into_iter().enumerate() {
            let raw = self.run_inner(request, refresh && index == 0, cancelled)?;
            let parsed: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!(raw));
            results.push(parsed);
        }
        Ok(serde_json::json!({"results":results,"count":results.len()}).to_string())
    }

    fn run_inner(
        &self,
        request: SoundSearch,
        refresh: bool,
        cancelled: Option<&AtomicBool>,
    ) -> Result<String, String> {
        if cancelled.is_some_and(|cancelled| cancelled.load(Ordering::Relaxed)) {
            return Err("Sound search cancelled".into());
        }
        if !(1..=50).contains(&request.limit) {
            return Err("limit must be between 1 and 50".into());
        }
        request.targets.validate()?;
        request.envelope.validate()?;
        if refresh && request.offset != 0 {
            return Err("Refresh only with offset 0".into());
        }
        if request.like.is_some() && request.audio.is_some() {
            return Err("Use either 'like' or 'audio', not both".into());
        }
        if let Some(id) = &request.like {
            issued_sound(&self.key, id)
                .map_err(|_| "Unknown or expired sound ID; search_instruments first")?;
        }
        let audio_query = request
            .audio
            .as_deref()
            .map(|value| {
                let path =
                    super::workspace::resolve_read_file_path_in(&self.workspace_folder, value)?;
                super::AudioTimbreQuery::from_file(&path, None, cancelled)
            })
            .transpose()?;
        let catalog = self.catalog_with_cancel(refresh, cancelled)?;
        if request.is_acoustic() {
            return self.search_acoustic(catalog, &request, audio_query);
        }
        let SoundSearch {
            name,
            limit,
            offset,
            filter,
            ..
        } = request;
        let words = name
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let mut matches = catalog
            .sounds
            .iter()
            .filter(|s| s.matches(&words) && filter.matches(s))
            .collect::<Vec<_>>();
        // Prefer an exact member or bare instrument name ("Harp", "Concert Flute") over a
        // compound cousin ("Glass Harp", "Pan Flute"), and any named member over a family-only
        // match ("Whistle" vs "Physical Whistles").
        if !words.is_empty() {
            let query = words.join(" ");
            matches.sort_by_key(|s| {
                if !matches!(s.source, Source::Builtin(_) | Source::BuiltinChoice { .. }) {
                    return 4_u8;
                }
                let own = match s.name.rsplit_once(" / ") {
                    Some((_, label)) => label.to_lowercase(),
                    None => s
                        .name
                        .strip_prefix("Physical ")
                        .unwrap_or(&s.name)
                        .to_lowercase(),
                };
                if own == query {
                    0
                } else if own
                    .strip_prefix("concert ")
                    .or_else(|| own.strip_prefix("solo "))
                    == Some(query.as_str())
                {
                    1
                } else if s.name.rsplit_once(" / ").is_some_and(|(_, label)| {
                    let label = label.to_lowercase();
                    words.iter().all(|word| label.contains(word))
                }) {
                    2
                } else {
                    3
                }
            });
        }
        if offset > matches.len() {
            return Err("offset exceeds matching sound count".into());
        }
        let page = matches
            .iter()
            .skip(offset)
            .take(limit)
            .copied()
            .collect::<Vec<_>>();
        let next = offset + page.len();
        issue_sounds(&self.key, &catalog.generation, page.iter().copied())?;
        let page = page.into_iter().map(Sound::value).collect::<Vec<_>>();
        Ok(sound_page(with_native_status(
            serde_json::json!({"status":"ready","sounds":page,"total":matches.len(),"next_offset":(next<matches.len()).then_some(next),
            "scan_error_count":catalog.errors.len(),
            "source_sound_count":catalog.sounds.iter().filter(|sound| filter.matches(sound)).count(),
            "diagnostics":(matches.is_empty() || !catalog.errors.is_empty()).then_some("Use instrument_diagnostics to inspect search roots, detected files and load outcomes.")}),
            &catalog,
        )))
    }

    /// Ranks measured sounds by map-axis targets, envelope ranges and resemblance to `like` or
    /// `audio`. With `like` alone the order is pure full-feature distance; with `audio` alone it
    /// ranks by pitch-aligned monophonic timbre mismatch.
    fn search_acoustic(
        &self,
        catalog: Arc<Catalog>,
        request: &SoundSearch,
        audio_query: Option<super::AudioTimbreQuery>,
    ) -> Result<String, String> {
        let SoundSearch {
            name,
            like,
            audio: _,
            targets,
            envelope,
            limit,
            offset,
            filter,
        } = request;
        let reference = like
            .as_deref()
            .map(|id| {
                catalog
                    .sounds
                    .iter()
                    .position(|s| s.id == id)
                    .ok_or("Unknown sound ID; search_instruments first")
            })
            .transpose()?;
        if let Some(reference) = reference
            && !measurable(&catalog.sounds[reference])
        {
            return Err("Drum kits are searchable by name but are not comparable with the melodic timbre reference".into());
        }
        let mut state = catalog
            .index
            .lock()
            .map_err(|_| "Acoustic index lock failed")?;
        if reference.is_none() && state.reference.is_some() && matches!(state.result, Some(Err(_)))
        {
            // A failed similarity reference must not prevent target discovery of other sounds.
            state.reset();
        }
        if matches!(&state.result, Some(Err(error)) if error.contains("cancelled")) {
            // A run somebody stopped — the map closed — is not an answer; measure again.
            state.reset();
        }
        if let Some(reference) = reference {
            state.reset_if_reference_missing(reference);
        }
        if let Some(result) = &state.result {
            let index = Arc::clone(result.as_ref().map_err(Clone::clone)?);
            let reference_row = reference
                .map(|reference| {
                    index.sounds.iter().position(|i| *i == reference).ok_or(
                        "The reference is outside this bounded acoustic index or could not be measured; choose a returned sound or refresh and start with this one",
                    )
                })
                .transpose()?;
            let words: Vec<_> = name.split_whitespace().map(str::to_lowercase).collect();
            let axes = index.axes();
            let audio_distances = audio_query
                .as_ref()
                .map(|query| {
                    let axes_arr: Vec<[f64; 4]> = axes
                        .iter()
                        .zip(&index.characters)
                        .map(|(a, c)| [a.brightness, a.attack, c.sustain.clamp(0.0, 1.0), a.noise])
                        .collect();
                    auris_dsp::timbre::audio_query_distances(
                        &index.raw_rows,
                        &axes_arr,
                        &query.observations,
                        query.observed_attack_axis(),
                        query.observed_sustain_ratio(),
                    )
                    .map_err(str::to_string)
                })
                .transpose()?;
            let ranks_by_target = !targets.is_empty() || !envelope.is_empty();
            let mut ranked: Vec<_> = axes
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    Some(*i) != reference_row
                        && filter.matches(&catalog.sounds[index.sounds[*i]])
                        && catalog.sounds[index.sounds[*i]].matches(&words)
                })
                .map(|(i, axes)| {
                    let target_distance = targets.distance(*axes)
                        + if envelope.is_empty() {
                            0.
                        } else {
                            // An unmeasured envelope ranks after every measured one.
                            index.envelopes[i]
                                .as_ref()
                                .map_or(1., |e| envelope.distance(&e.summary))
                        };
                    let distance = match (reference_row, audio_distances.as_deref()) {
                        (Some(row), _) => {
                            let squared = index.rows[i]
                                .iter()
                                .zip(&index.rows[row])
                                .map(|(a, b)| (a - b).powi(2))
                                .sum::<f64>();
                            if ranks_by_target {
                                let d = squared / index.rows[i].len().max(1) as f64;
                                0.7 * target_distance + 0.3 * d / (1. + d)
                            } else {
                                squared.sqrt()
                            }
                        }
                        (None, Some(distances)) => {
                            let mismatch = distances[i];
                            if ranks_by_target {
                                let d = mismatch.powi(2);
                                0.7 * target_distance + 0.3 * d / (1. + d)
                            } else {
                                mismatch
                            }
                        }
                        (None, None) => target_distance,
                    };
                    (i, distance)
                })
                .collect();
            ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            let total = ranked.len();
            if *offset > total {
                return Err("offset exceeds matching sound count".into());
            }
            let ranked: Vec<_> = ranked.into_iter().skip(*offset).take(*limit).collect();
            let next = offset + ranked.len();
            issue_sounds(
                &self.key,
                &catalog.generation,
                ranked
                    .iter()
                    .map(|(i, _)| &catalog.sounds[index.sounds[*i]]),
            )?;
            let sounds: Vec<_> = ranked
                .into_iter()
                .map(|(i, distance)| {
                    let mut value = catalog.sounds[index.sounds[i]].value();
                    value["distance"] = distance.into();
                    value["axes"] = serde_json::json!(axes[i]);
                    if let Some(measured) = &index.envelopes[i] {
                        value["envelope"] = measured.value();
                    }
                    value
                })
                .collect();
            let mut response = serde_json::json!({
                "status":"ready", "sounds":sounds, "total":total, "next_offset":(next<total).then_some(next),
                "reference":like, "reference_axes":reference_row.map(|row| axes[row]),
                "targets":targets, "envelope_targets":envelope,
                "indexed":index.sounds.len(), "skipped_count":index.skipped.len(), "limited":index.limited,
                "unmeasurable_count":catalog.sounds.iter().filter(|s| !measurable(s)).count(),
                "measurement":"axes are the sound map's: brightness and noise from six reference notes' spectra; attack (1 = 1 ms, 0 = 10 s, log scale) and sustain (held level, 1 = the peak, 0 = -60 dB) from the measured envelope. Envelope: C2/C4/C6 at velocity 100, held until settled (max 4 s), tail to -60 dB (max 4 s); attack to peak -1 dB, decay to sustain (or to -60 dB when decaying), sustain dB below peak, release RT60; *_estimated values are extrapolated. With `like` alone, distance is full-feature Euclidean distance; with `audio` alone, distance is pitch-aligned monophonic timbre mismatch. Distance is relative mismatch, not probability or listening assessment. Render a musical phrase before adopting."
            });
            if let Some(query) = &audio_query {
                response["query_audio"] = query.summary_value();
            }
            return Ok(sound_page(with_native_status(response, &catalog)));
        }
        start_index(&catalog, &mut state, reference)?;
        let measurable_count = catalog.sounds.iter().filter(|s| measurable(s)).count();
        let mut indexing = serde_json::json!({"status":"indexing", "targets":targets,
            "completed":catalog.completed.load(Ordering::Relaxed),
            "total":measurable_count.min(ACOUSTIC_SOUND_LIMIT), "limited":measurable_count>ACOUSTIC_SOUND_LIMIT,
            "retry_after_seconds":5, "usage":"Acoustic analysis runs in the background once per library snapshot. Continue other work and retry the same request later; do not refresh while indexing."});
        if let Some(query) = &audio_query {
            indexing["query_audio"] = query.summary_value();
        }
        Ok(with_native_status(indexing, &catalog).to_string())
    }

    #[cfg(test)]
    fn catalog(&self, refresh: bool) -> Result<Arc<Catalog>, String> {
        self.catalog_with_cancel(refresh, None)
    }

    fn catalog_with_cancel(
        &self,
        refresh: bool,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Arc<Catalog>, String> {
        let cache = CATALOGS.get_or_init(Default::default);
        // A sound saved, renamed or removed since the cached catalog was built makes it stale.
        // Snapshot paths under the lock, but never enumerate bank files under it.
        let refresh = refresh || {
            let current = self.user_sounds.as_deref().map(stamp);
            let cached = cache
                .lock()
                .map_err(|_| "Sound catalog lock failed")?
                .iter()
                .find(|catalog| catalog.key == self.key)
                .cloned();
            cached.is_some_and(|catalog| {
                catalog.user_sounds_stamp != current
                    || catalog
                        .program_banks
                        .iter()
                        .any(|(path, id, old)| program_bank(path, id).map(|(_, s)| s) != *old)
            })
        };
        if !refresh {
            let mut entries = cache.lock().map_err(|_| "Sound catalog lock failed")?;
            if let Some(catalog) = reuse_cached_catalog(&mut entries, &self.key)? {
                return Ok(catalog);
            }
        }
        // Native discovery can hang. Never queue caller threads behind it unboundedly: cached
        // reads bypass this permit, while misses and refreshes wait a bounded, cancellable while
        // for another build and then take its catalog from the cache below.
        let _build = wait_for_discovery_lock(&CATALOG_BUILD, cancelled, DISCOVERY_WAIT)?;
        let refreshed_generation = {
            let mut entries = cache.lock().map_err(|_| "Sound catalog lock failed")?;
            // Another builder may have populated this scope before this caller acquired the
            // non-blocking build permit.
            if !refresh && let Some(catalog) = reuse_cached_catalog(&mut entries, &self.key)? {
                return Ok(catalog);
            }
            if refresh
                && let Some(active) = entries
                    .iter()
                    .find(|catalog| catalog.key == self.key && Arc::strong_count(catalog) > 1)
            {
                active.cancel();
                return Err(
                    "Sound discovery cancellation was requested; retry after the current search finishes"
                        .into(),
                );
            }
            if refresh
                && entries.len() >= CATALOG_LIMIT
                && !entries
                    .iter()
                    .any(|catalog| catalog.key == self.key || Arc::strong_count(catalog) == 1)
            {
                return Err("Sound discovery is busy; retry after another search finishes".into());
            }
            let generation = if refresh {
                // Rotate handles before a provider scan can block. A late result from the
                // cancelled catalog then fails its generation check instead of reviving stale
                // selections.
                Some(catalog_generation(&self.key, None, true)?)
            } else {
                None
            };
            if refresh {
                entries.retain(|c| {
                    if c.key == self.key {
                        c.cancel();
                        false
                    } else {
                        true
                    }
                });
            }
            reserve_catalog_slot(&mut entries)?;
            generation
        };
        // Filesystem discovery and stamps belong to this worker-only method. Constructing a job,
        // resolving an issued handle, and reading diagnostics never recursively walk plugin roots.
        let mut sounds = self.sounds.clone();
        let mut budget = CatalogBudget {
            sound_bytes: self.sound_bytes,
            seen: self.sounds.iter().map(|sound| sound.id.clone()).collect(),
            sounds_truncated: self.base_truncated,
            errors_truncated: false,
        };
        let mut errors = Vec::new();
        for error in &self.font_errors {
            budget.push_error(&mut errors, error);
        }
        let mut inventory = if self.scan_plugins {
            root_inventory(&self.extra_paths)
        } else {
            Vec::new()
        };
        let mut stamps = self
            .font_paths
            .iter()
            .map(|(_, path)| stamp(path))
            .collect::<Vec<_>>();
        let user_sounds_stamp = self.user_sounds.as_deref().map(stamp);
        if let Some(path) = &self.user_sounds {
            match crate::SoundBook::read(path) {
                Ok(book) => {
                    for patch in book.entries() {
                        if !budget.push_sound(
                            &mut sounds,
                            patch_sound(super::PatchOrigin::User, patch.clone()),
                        ) {
                            break;
                        }
                    }
                }
                Err(error) => budget.push_error(
                    &mut errors,
                    format!("The user sound library could not be read: {error}"),
                ),
            }
        }
        let mut program_banks = Vec::new();
        let mut native_status = None;
        if self.scan_plugins {
            let native = match &self.native_snapshot {
                Some(snapshot) => snapshot.clone(),
                None => native_catalog(&self.extra_paths, self.sample_rate, refresh, cancelled)?,
            };
            for diagnostic in &native.diagnostics {
                budget.push_error(&mut errors, diagnostic);
            }
            for entry in native.inventory {
                record_inventory(&mut inventory, entry);
            }
            program_banks = native.program_banks;
            stamps.extend(native.stamps);
            for sound in native.sounds {
                if !budget.push_sound(&mut sounds, sound) {
                    break;
                }
            }
            native_status = Some(native.status);
        }
        budget.report_sound_limit(&mut errors);
        let fingerprint = hex::encode(Sha256::digest(format!(
            "{}{:?}{:?}{}",
            self.key, stamps, self.sounds, self.sample_rate
        )));
        sounds.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        let generation = catalog_generation(&self.key, Some(&fingerprint), false)?;
        if refreshed_generation
            .as_ref()
            .is_some_and(|reserved| reserved != &generation)
        {
            return Err("Sound search refresh was superseded; retry the search".into());
        }
        for sound in &mut sounds {
            sound.id = generated_sound_id(&generation, &sound.id);
        }
        let catalog = Arc::new(Catalog {
            key: self.key.clone(),
            fingerprint,
            generation,
            sounds,
            errors,
            unloaded_fonts: self.font_errors.clone(),
            inventory,
            index: Mutex::new(IndexState::default()),
            completed: AtomicUsize::new(0),
            measuring_total: AtomicUsize::new(0),
            control: TimbreMapControl::default(),
            native_status,
            user_sounds_stamp,
            program_banks,
            sample_rate: self.sample_rate,
            registry: Arc::clone(&self.registry),
            font_paths: self.font_paths.clone(),
        });
        let mut entries = cache.lock().map_err(|_| "Sound catalog lock failed")?;
        if let Some(existing) = reuse_cached_catalog(&mut entries, &self.key)? {
            return Ok(existing);
        }
        if !restore_catalog_generation(&catalog)? {
            return Err("Sound search generation was superseded; retry the search".into());
        }
        debug_assert!(entries.len() < CATALOG_LIMIT);
        entries.push(catalog.clone());
        Ok(catalog)
    }
}

fn sound_page(mut value: serde_json::Value) -> String {
    let mut libraries = Vec::new();
    if let Some(sounds) = value["sounds"].as_array_mut() {
        for sound in sounds {
            let metadata = serde_json::json!({"name":sound["library"],"source":sound["source"]});
            let index = libraries
                .iter()
                .position(|entry| *entry == metadata)
                .unwrap_or_else(|| {
                    libraries.push(metadata);
                    libraries.len() - 1
                });
            sound["library"] = index.into();
            sound.as_object_mut().unwrap().remove("source");
        }
    }
    value["libraries"] = libraries.into();
    value.to_string()
}

fn with_native_status(mut value: serde_json::Value, catalog: &Catalog) -> serde_json::Value {
    if let Some(status) = &catalog.native_status {
        value["native_plugins"] = status.value();
    }
    if !catalog.unloaded_fonts.is_empty() {
        value["unloaded_soundfonts"] = catalog.unloaded_fonts.clone().into();
    }
    value
}

impl Catalog {
    /// Stops whatever is still working for this catalog: its listing and its measuring run.
    fn cancel(&self) {
        self.control.cancel();
        if let Ok(state) = self.index.lock() {
            state.run.cancel();
        }
    }
}

/// One drum kit listed in the shared sound catalog.
#[derive(Clone, Debug)]
pub(super) struct DrumCatalogEntry {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) library: String,
    pub(super) tags: String,
    pub(super) source_kind: &'static str,
    pub(super) source: Source,
}

/// Whether a library sound is a drum kit eligible for acoustic drum-kit mapping.
pub(super) fn is_drum_kit_source(source: &Source) -> bool {
    match source {
        Source::Font(p) => p.bank == 128,
        Source::Builtin(id) | Source::BuiltinChoice { id, .. } => auris_synth::is_drum_kit(id),
        Source::Patch { sound, .. } => {
            auris_synth::is_drum_kit(&sound.instrument_id)
                || sound
                    .soundfont
                    .as_ref()
                    .is_some_and(|font| font.bank == 128)
        }
        Source::Clap { .. } | Source::Vst3 { .. } => false,
    }
}

/// Whether the acoustic index measures this sound. Drum kits are searchable by name but are
/// not comparable with melodic timbres.
fn measurable(sound: &Sound) -> bool {
    match &sound.source {
        Source::Font(p) => p.bank != 128,
        Source::Builtin(id) | Source::BuiltinChoice { id, .. } => !auris_synth::is_drum_kit(id),
        Source::Patch { sound, .. } => {
            !auris_synth::is_drum_kit(&sound.instrument_id)
                && sound.soundfont.as_ref().is_none_or(|font| font.bank != 128)
        }
        // Imported instruments have no isolated measurement worker.
        Source::Clap { .. } => !sound.stamp.is_empty(),
        Source::Vst3 { .. } => true,
    }
}

/// Share slots across libraries, recycling unused shares from smaller banks.
fn measurement_candidates(sounds: &[Sound], reference: Option<usize>, limit: usize) -> Vec<usize> {
    let mut banks = std::collections::BTreeMap::new();
    let mut selected: Vec<_> = reference.into_iter().take(limit).collect();
    let pinned = selected.len();
    for (i, sound) in sounds.iter().enumerate() {
        if Some(i) == reference || !measurable(sound) {
            continue;
        }
        let rank = measuring_rank(sound);
        let library = if rank < 2 { "" } else { sound.library.as_str() };
        banks
            .entry((rank, library))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut remaining = limit - pinned;
    let mut banks: Vec<_> = banks.into_values().collect();
    banks.sort_by_key(Vec::len);
    for (i, bank) in banks.iter().enumerate() {
        let count = bank.len().min(remaining.div_ceil(banks.len() - i));
        // Sample stratum midpoints across the entire alphabetical range.
        selected.extend((0..count).map(|j| bank[(2 * j + 1) * bank.len() / (2 * count)]));
        remaining -= count;
    }
    selected[pinned..].sort_unstable_by_key(|&i| (measuring_rank(&sounds[i]), i));
    selected
}

/// Measure in-process sounds before isolated workers.
fn measuring_rank(sound: &Sound) -> u8 {
    match &sound.source {
        Source::Builtin(_) | Source::BuiltinChoice { .. } => 0,
        Source::Patch { .. } => 1,
        Source::Font(_) => 2,
        Source::Clap { .. } | Source::Vst3 { .. } => 3,
    }
}

fn short_text(text: &str, limit: usize) -> String {
    let mut characters = text.chars();
    let mut result = characters.by_ref().take(limit).collect::<String>();
    if characters.next().is_some() {
        result.push('…');
    }
    result
}

/// A saved patch as a catalog sound.
fn patch_sound(origin: super::PatchOrigin, patch: crate::SoundPreset) -> Sound {
    let library = match origin {
        super::PatchOrigin::User => "User sounds",
        super::PatchOrigin::Factory => "Auris factory sounds",
    };
    let extra = match origin {
        super::PatchOrigin::Factory => crate::sounds::factory_sound_tags(&patch.name),
        super::PatchOrigin::User => "",
    };
    let tags = std::iter::once(patch.instrument_id.as_str())
        .chain(patch.effects.iter().map(|effect| effect.effect_id.as_str()))
        .chain((!extra.is_empty()).then_some(extra))
        .collect::<Vec<_>>()
        .join(" ");
    let stamp = patch_stamp(&patch);
    Sound::stamped(
        patch.name.clone(),
        library.into(),
        tags,
        Source::Patch {
            origin,
            sound: Arc::new(patch),
        },
        stamp,
    )
}

/// The metadata of every file a patch needs; empty for one made only of built-in parts, which
/// therefore never touches the filesystem.
fn patch_stamp(patch: &crate::SoundPreset) -> String {
    let files: Vec<&Path> = patch
        .file
        .as_deref()
        .into_iter()
        .chain(patch.soundfont.as_ref().map(|font| font.path.as_path()))
        .chain(
            patch
                .effects
                .iter()
                .filter_map(|effect| effect.file.as_deref()),
        )
        .collect();
    files
        .iter()
        .map(|path| stamp(path))
        .collect::<Vec<_>>()
        .join("|")
}

/// What a sound's files look like now, in the form [`Sound::stamp`] recorded at listing.
fn selection_stamp(source: &Source) -> String {
    match source {
        Source::Clap { file, preset, .. } => clap_selection_stamp(file, preset.as_ref()),
        Source::Vst3 { file, preset, id } if is_slot_plugin(id) => {
            let mut value = vst3_selection_stamp(file, preset.as_ref());
            if let Some((_, bank)) = program_bank(file, id) {
                value.push_str(&bank);
            }
            value
        }
        Source::Vst3 { file, preset, .. } => vst3_selection_stamp(file, preset.as_ref()),
        Source::Patch { sound, .. } => patch_stamp(sound),
        Source::Builtin(_) | Source::BuiltinChoice { .. } | Source::Font(_) => String::new(),
    }
}

/// The disk cache kind holding plugin listings.
const LISTING_CACHE: &str = "sound-plugins";
/// Bumped whenever a listing would come out differently from the same plugin file.
const LISTING_VERSION: u32 = 2;
/// The disk cache kind holding measured sounds.
const MEASUREMENT_CACHE: &str = "sound-measurements";
/// The disk cache kind holding why a sound could not be measured in the worker process.
const MEASUREMENT_FAILURE_CACHE: &str = "sound-measurement-failures";
/// Bumped whenever the measurement changes, so results measured by another rule are ignored.
/// 2: a CLAP instrument is reactivated between notes rather than built again.
/// 3: so is a VST3 instrument's render half.
/// 4: peak-relative MFCC gating and centered frame times.
/// 5: partial roughness, peak motion and attack texture.
/// 6: held periodicity and active frame ratio.
const MEASUREMENT_VERSION: u32 = 6;

/// Lists every installed instrument plugin and its presets through the worker process.
///
/// A plugin file whose metadata is unchanged answers from the disk cache without being loaded
/// at all; `refresh` lists every file again. A file that fails or times out is reported and
/// left out — the rest of the catalog is unaffected.
fn native_catalog(
    extra_paths: &[PathBuf],
    sample_rate: f64,
    refresh: bool,
    cancelled: Option<&AtomicBool>,
) -> Result<NativeCatalog, String> {
    let never_cancelled = AtomicBool::new(false);
    let cancelled = cancelled.unwrap_or(&never_cancelled);
    let is_cancelled = || cancelled.load(Ordering::Relaxed);
    let mut catalog = NativeCatalog::default();
    let inventory = match crate::PluginDiscoveryJob::new(extra_paths)
        .run(cancelled, PLUGIN_DISCOVERY_TIMEOUT)
    {
        Ok(inventory) => inventory,
        Err(_) if is_cancelled() => return Err("Sound search cancelled".into()),
        Err(error) => {
            catalog.status.truncated = true;
            catalog.diagnostics.push(format!(
                "Native plugin inventory failed; built-in, SoundFont and saved sounds remain available: {error}"
            ));
            return Ok(catalog);
        }
    };
    catalog.status.discovered_files = inventory.clap.len().saturating_add(inventory.vst3.len());
    catalog.status.truncated = inventory.truncated;
    if inventory.truncated {
        catalog.diagnostics.push(
            "Native plugin inventory reached its path or traversal limit; additional files were omitted"
                .into(),
        );
    }
    let (preset_files, presets_truncated) = if inventory.vst3.is_empty() {
        (Vec::new(), false)
    } else {
        vst_preset_files()
    };
    if presets_truncated {
        catalog
            .diagnostics
            .push("VST3 preset discovery reached its bounded path or traversal limit".into());
    }
    catalog
        .stamps
        .extend(vst_preset_roots().iter().map(|path| stamp(path)));
    let files: Vec<(PathBuf, crate::PluginFormat)> = inventory
        .clap
        .into_iter()
        .map(|path| (path, crate::PluginFormat::Clap))
        .chain(
            inventory
                .vst3
                .into_iter()
                .map(|path| (path, crate::PluginFormat::Vst3)),
        )
        .collect();
    let prepared: Vec<_> = files
        .into_iter()
        .map(|(path, format)| {
            let format_name = match format {
                crate::PluginFormat::Clap => "clap",
                crate::PluginFormat::Vst3 => "vst3",
            };
            let file_stamp = stamp(&path);
            let key = format!("v{LISTING_VERSION}|{format_name}|{file_stamp}");
            let cached = if refresh {
                None
            } else {
                super::disk_cache::read::<native::PluginListing>(LISTING_CACHE, &key)
            };
            (path, format, format_name, file_stamp, key, cached)
        })
        .collect();
    let uncached_indices: Vec<usize> = prepared
        .iter()
        .enumerate()
        .filter_map(|(i, (_, _, _, _, _, cached))| cached.is_none().then_some(i))
        .collect();
    let fetched: Vec<Mutex<Option<Result<native::PluginListing, SessionError>>>> =
        (0..prepared.len()).map(|_| Mutex::new(None)).collect();
    if !uncached_indices.is_empty() {
        let next_uncached = AtomicUsize::new(0);
        let workers = MEASURING_THREADS.min(uncached_indices.len()).max(1);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        if is_cancelled() {
                            break;
                        }
                        let pos = next_uncached.fetch_add(1, Ordering::Relaxed);
                        if pos >= uncached_indices.len() {
                            break;
                        }
                        let idx = uncached_indices[pos];
                        let (ref path, format, _, _, ref key, _) = prepared[idx];
                        let result = crate::plugin_worker::list_plugin_isolated(
                            format,
                            path.clone(),
                            sample_rate,
                            cancelled,
                        );
                        if let Ok(ref listing) = result {
                            super::disk_cache::write(LISTING_CACHE, key, listing);
                        }
                        if let Ok(mut cell) = fetched[idx].lock() {
                            *cell = Some(result);
                        }
                    }
                });
            }
        });
    }
    if is_cancelled() {
        return Err("Sound search cancelled".into());
    }
    for ((path, _format, format_name, file_stamp, _key, cached), fetched_cell) in
        prepared.into_iter().zip(fetched)
    {
        if is_cancelled() {
            return Err("Sound search cancelled".into());
        }
        catalog.stamps.push(file_stamp);
        let from_cache = cached.is_some();
        let listing = match cached {
            Some(listing) => {
                catalog.status.cached_files += 1;
                listing
            }
            None => match fetched_cell.into_inner().ok().flatten() {
                Some(Ok(listing)) => {
                    catalog.status.listed_files += 1;
                    listing
                }
                Some(Err(_)) if is_cancelled() => return Err("Sound search cancelled".into()),
                Some(Err(error)) => {
                    catalog.status.failed_files += 1;
                    catalog
                        .diagnostics
                        .push(format!("{}: {error}", path.display()));
                    record_inventory(
                        &mut catalog.inventory,
                        serde_json::json!({
                            "kind":"plugin", "format":format_name,
                            "path":short_text(&path.to_string_lossy(),512), "status":"load_failed"
                        }),
                    );
                    continue;
                }
                None => return Err("Sound search cancelled".into()),
            },
        };
        for error in &listing.errors {
            catalog
                .diagnostics
                .push(format!("{}: {error}", path.display()));
        }
        if listing.truncated {
            catalog.diagnostics.push(format!(
                "{}: additional plugin sounds were omitted",
                path.display()
            ));
        }
        let before = catalog.sounds.len();
        let mut found = Vec::new();
        let bank = listing
            .vst3_classes
            .iter()
            .find(|(id, _)| is_slot_plugin(id))
            .and_then(|(id, _)| {
                let bank = program_bank(&path, id);
                catalog.program_banks.push((
                    path.clone(),
                    id.clone(),
                    bank.as_ref().map(|(_, s)| s.clone()),
                ));
                bank
            });
        if let Some((_, stamp)) = &bank {
            catalog.stamps.push(stamp.clone());
        }
        for listed in listing.sounds {
            if let Some((count, _)) = &bank
                && unassigned(&listed, *count)
            {
                continue;
            }
            let sound = listed_sound(listed, bank.as_ref().map(|(_, s)| s.as_str()));
            found.push(sound);
        }
        for (class, library) in &listing.vst3_classes {
            for (preset_path, _) in preset_files
                .iter()
                .filter(|(_, preset_class)| preset_class.eq_ignore_ascii_case(class))
            {
                let preset = auris_vst3::Vst3Preset::File(preset_path.clone());
                let mut stamp = vst3_selection_stamp(&path, Some(&preset));
                if is_slot_plugin(class)
                    && let Some((_, fingerprint)) = &bank
                {
                    stamp.push_str(fingerprint);
                }
                found.push(Sound::stamped(
                    preset_path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    library.clone(),
                    String::new(),
                    Source::Vst3 {
                        file: path.clone(),
                        id: class.clone(),
                        preset: Some(preset),
                    },
                    stamp,
                ));
            }
        }
        for sound in found {
            if refresh
                && matches!(&sound.source, Source::Vst3 { .. } | Source::Clap { .. })
                && let Some(key) = measurement_key(&sound.source, &sound.stamp, &[])
            {
                for kind in [MEASUREMENT_CACHE, MEASUREMENT_FAILURE_CACHE] {
                    super::disk_cache::invalidate(kind, &key);
                }
            }
            if catalog.sounds.len() < CATALOG_SOUND_LIMIT {
                catalog.sounds.push(sound);
            } else {
                catalog.status.truncated = true;
            }
        }
        let found = catalog.sounds.len() - before;
        record_inventory(
            &mut catalog.inventory,
            serde_json::json!({
                "kind":"plugin", "format":format_name,
                "path":short_text(&path.to_string_lossy(),512),
                "status":if found > 0 {"loaded"} else {"no_instrument"},
                "sounds_found":found, "cached":from_cache
            }),
        );
    }
    Ok(catalog)
}

// OB-Xf publishes MIDI slots even when no patches are assigned. Its VST3
// controller keeps the same program names and indices when the bank changes.
const OBXF_ID: &str = "ABCDEF019182FAEB535354784F425846";

const SURGE_ID: &str = "ABCDEF019182FAEB566D624153675854";

fn is_slot_plugin(id: &str) -> bool {
    matches!(id, OBXF_ID | SURGE_ID)
}

fn program_bank(file: &Path, id: &str) -> Option<(usize, String)> {
    if id == SURGE_ID {
        // Only infer slots when the user bank can be located unambiguously.
        for root in [dirs::data_local_dir(), dirs::data_dir(), dirs::config_dir()]
            .into_iter()
            .flatten()
        {
            if root
                .join("Surge Synth Team/Surge XT/surgeUserDirectoryLocation.xml")
                .exists()
            {
                return None;
            }
        }
        let root = file
            .ancestors()
            .take(5)
            .map(|p| p.join("SurgeXTUserData"))
            .find(|p| p.is_dir())
            .or_else(|| dirs::document_dir().map(|p| p.join("Surge Synth Team/Surge XT")))?;
        let folder = root.join("Patches/MIDI Programs");
        return folder.is_dir().then(|| bank_snapshot(&folder)).flatten();
    }
    let root = std::env::var_os("OBXF_DOCUMENT_FOLDER")
        .map(PathBuf::from)
        .or_else(dirs::document_dir)?;
    bank_snapshot(&root.join("Surge Synth Team/OB-Xf/Patches/MIDI Programs"))
}

fn bank_snapshot(root: &Path) -> Option<(usize, String)> {
    let mut entries = Vec::new();
    match std::fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
        Ok(files) => {
            for file in files {
                let path = file.ok()?.path();
                if path.is_dir() {
                    return None;
                }
                if path
                    .extension()
                    .is_some_and(|v| v.eq_ignore_ascii_case("fxp"))
                {
                    entries.push(stamp(&path));
                    if entries.len() > 1024 {
                        return None;
                    }
                }
            }
        }
    }
    entries.sort();
    Some((
        entries.len(),
        hex::encode(Sha256::digest(entries.join("|"))),
    ))
}

fn unassigned(listed: &native::ListedSound, count: usize) -> bool {
    let native::WorkerSound::Vst3 {
        id,
        preset: Some(native::Vst3PresetWire::Program { index, .. }),
        ..
    } = &listed.sound
    else {
        return false;
    };
    is_slot_plugin(id)
        && (0..128).contains(index)
        && *index as usize >= count
        && listed.name == format!("Program {index}")
}

/// A worker's listing entry as a catalog sound, stamped with its files as they are now.
fn listed_sound(listed: native::ListedSound, bank: Option<&str>) -> Sound {
    let source = match listed.sound {
        native::WorkerSound::Clap { file, id, preset } => Source::Clap {
            file,
            id,
            preset: preset.map(Into::into),
        },
        native::WorkerSound::Vst3 { file, id, preset } => Source::Vst3 {
            file,
            id,
            preset: preset.map(Into::into),
        },
        native::WorkerSound::Patch(patch) => Source::Patch {
            origin: super::PatchOrigin::User,
            sound: Arc::new(patch),
        },
    };
    let stamp = match &source {
        Source::Vst3 { file, id, preset } if is_slot_plugin(id) => {
            vst3_selection_stamp(file, preset.as_ref()) + bank.unwrap_or_default()
        }
        _ => selection_stamp(&source),
    };
    Sound::stamped(listed.name, listed.library, listed.tags, source, stamp)
}

/// What the worker process is asked to play for `source`; `None` for a sound this process
/// plays itself because nothing in it is a file or somebody else's code.
pub(super) fn worker_sound(source: &Source) -> Option<native::WorkerSound> {
    match source {
        Source::Builtin(_) | Source::BuiltinChoice { .. } | Source::Font(_) => None,
        Source::Patch { sound, .. } if native::patch_is_builtin(sound) => None,
        Source::Patch { sound, .. } => Some(native::WorkerSound::Patch(sound.as_ref().clone())),
        Source::Clap { file, id, preset } => Some(native::WorkerSound::Clap {
            file: file.clone(),
            id: id.clone(),
            preset: preset.as_ref().map(Into::into),
        }),
        Source::Vst3 { file, id, preset } => Some(native::WorkerSound::Vst3 {
            file: file.clone(),
            id: id.clone(),
            preset: preset.as_ref().map(Into::into),
        }),
    }
}

/// A fresh, prepared instance of a sound this process plays itself.
pub(super) fn in_process_instrument(
    source: &Source,
    registry: &PluginRegistry,
    prepare: &PrepareContext,
) -> Result<Box<dyn Instrument>, String> {
    match source {
        Source::Builtin(id) | Source::BuiltinChoice { id, .. } => {
            let mut instrument = registry.create_instrument(id).map_err(|e| e.to_string())?;
            if let Source::BuiltinChoice { choice, .. } = source {
                instrument.load_state(
                    &super::timbre::choice_state(id, *choice).map_err(|e| e.to_string())?,
                );
            }
            instrument.prepare(prepare);
            Ok(instrument)
        }
        Source::Font(preset) => {
            let mut instrument = registry
                .create_instrument(SAMPLER_ID)
                .map_err(|e| e.to_string())?;
            let mut state = PluginState::default();
            auris_sampler::store_preset(&mut state, *preset);
            instrument.load_state(&state);
            instrument.prepare(prepare);
            Ok(instrument)
        }
        Source::Patch { sound, .. } if native::patch_is_builtin(sound) => Ok(Box::new(
            native::build_builtin_patch(sound, registry, prepare)?,
        )),
        _ => Err("this sound plays only in the plugin worker process".into()),
    }
}

/// The cache key for a sound whose measurement is worth keeping: one that lives in a file.
/// Built-in instruments and patches made of them are code, which improves between builds, and
/// are cheap; they are measured every time. Reads file metadata, so call it from a worker.
pub(super) fn measurement_key(
    source: &Source,
    sound_stamp: &str,
    fonts: &[(SoundFontId, PathBuf)],
) -> Option<String> {
    let identity = match source {
        Source::Builtin(_) | Source::BuiltinChoice { .. } => return None,
        Source::Patch { sound: patch, .. } if native::patch_is_builtin(patch) => return None,
        Source::Font(preset) => {
            let (_, path) = fonts.iter().find(|(id, _)| *id == preset.font)?;
            format!("font|{}|{}|{}", stamp(path), preset.bank, preset.patch)
        }
        source => format!("{source:?}|{sound_stamp}"),
    };
    Some(format!("v{MEASUREMENT_VERSION}|{identity}"))
}

/// Measures one sound, from the disk cache when `key` names a stored result. A sound that loads
/// a file or third-party code is measured in the worker process; anything else here.
pub(super) fn measure_source(
    source: &Source,
    key: Option<&str>,
    registry: &PluginRegistry,
    sample_rate: f64,
    control: &TimbreMapControl,
) -> Result<native::Measurement, String> {
    if let Some(measured) = key.and_then(|key| super::disk_cache::read(MEASUREMENT_CACHE, key)) {
        return Ok(measured);
    }
    if let Some(error) =
        key.and_then(|key| super::disk_cache::read::<String>(MEASUREMENT_FAILURE_CACHE, key))
    {
        return Err(error);
    }
    let measured = match worker_sound(source) {
        Some(sound) => {
            match crate::plugin_worker::measure_isolated(sound, sample_rate, control.flag()) {
                Ok(measured) => measured,
                Err(error) => {
                    let error = error.to_string();
                    // A preset that crashes its worker or refuses to load does so every time:
                    // remember it, so each scan does not wait on it again. A timeout or a
                    // cancellation says nothing about the sound and is tried again next time.
                    if let Some(key) = key
                        && control.check().is_ok()
                        && !error.contains("timed out")
                        && !error.contains("cancelled")
                    {
                        super::disk_cache::write(MEASUREMENT_FAILURE_CACHE, key, &error);
                    }
                    return Err(error);
                }
            }
        }
        None => {
            let prepare = PrepareContext::new(sample_rate, 512, 2);
            native::measure(sample_rate, control, &mut |play| {
                let mut instrument = in_process_instrument(source, registry, &prepare)?;
                play(instrument.as_mut())
            })?
        }
    };
    if let Some(key) = key {
        super::disk_cache::write(MEASUREMENT_CACHE, key, &measured);
    }
    Ok(measured)
}

/// Starts measuring `catalog` on a background thread unless a run is already under way.
fn start_index(
    catalog: &Arc<Catalog>,
    state: &mut IndexState,
    reference: Option<usize>,
) -> Result<(), String> {
    if state.started {
        return Ok(());
    }
    let permit = AcousticWorkerPermit::acquire()
        .ok_or("Sound acoustic analysis is busy; retry after another index finishes")?;
    let run = TimbreMapControl::default();
    let worker_catalog = Arc::clone(catalog);
    let worker_run = run.clone();
    catalog.completed.store(0, Ordering::Relaxed);
    std::thread::Builder::new()
        .name("auris-sound-index".into())
        .spawn(move || {
            let _permit = permit;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                build_index(&worker_catalog, &worker_run, reference)
            }))
            .unwrap_or_else(|_| Err("Sound index worker panicked".into()));
            if let Ok(mut state) = worker_catalog.index.lock()
                && state.started
                && state.run.same_run(&worker_run)
            {
                state.result = Some(result.map(Arc::new));
            }
        })
        .map_err(|e| e.to_string())?;
    state.started = true;
    state.reference = reference;
    state.run = run;
    Ok(())
}

/// Measures up to [`ACOUSTIC_SOUND_LIMIT`] of the catalog's sounds, a few at a time.
fn build_index(
    catalog: &Catalog,
    run: &TimbreMapControl,
    reference: Option<usize>,
) -> Result<AcousticIndex, String> {
    let check = || -> Result<(), String> {
        catalog.control.check().map_err(|e| e.to_string())?;
        run.check().map_err(|e| e.to_string())
    };
    let measurable_count = catalog
        .sounds
        .iter()
        .filter(|sound| measurable(sound))
        .count();
    let candidates = measurement_candidates(&catalog.sounds, reference, ACOUSTIC_SOUND_LIMIT);
    catalog
        .measuring_total
        .store(candidates.len(), Ordering::Relaxed);
    let results: Vec<Mutex<Option<Result<native::Measurement, String>>>> =
        candidates.iter().map(|_| Mutex::new(None)).collect();

    // Separate CPU-bound in-process sounds (built-ins, SoundFonts, built-in patches) from
    // third-party worker sounds so they do not contend for the same small thread pool, and group
    // worker sounds by plugin binary/id so one worker process reuses its plugin instance across
    // presets.
    type WorkerBatchItem = (usize, native::WorkerSound, Option<String>);
    type PluginGroupEntry = (usize, native::WorkerSound, Option<String>, bool);
    type PluginGroups =
        std::collections::BTreeMap<(&'static str, PathBuf, String), Vec<PluginGroupEntry>>;

    let mut in_process_slots = Vec::new();
    let mut plugin_groups: PluginGroups = std::collections::BTreeMap::new();
    let mut patch_batches: Vec<Vec<WorkerBatchItem>> = Vec::new();

    for (slot, &candidate_idx) in candidates.iter().enumerate() {
        let sound = &catalog.sounds[candidate_idx];
        match worker_sound(&sound.source) {
            None => in_process_slots.push(slot),
            Some(ws) => {
                let key = measurement_key(&sound.source, &sound.stamp, &catalog.font_paths);
                if let Some(measured) = key.as_deref().and_then(|k| {
                    super::disk_cache::read::<native::Measurement>(MEASUREMENT_CACHE, k)
                }) {
                    if let Ok(mut cell) = results[slot].lock() {
                        *cell = Some(Ok(measured));
                    }
                    catalog.completed.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                if let Some(error) = key
                    .as_deref()
                    .and_then(|k| super::disk_cache::read::<String>(MEASUREMENT_FAILURE_CACHE, k))
                {
                    if let Ok(mut cell) = results[slot].lock() {
                        *cell = Some(Err(error));
                    }
                    catalog.completed.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                match &ws {
                    native::WorkerSound::Clap { file, id, preset } => {
                        let group_key = ("clap", file.clone(), id.clone());
                        let is_default = preset.is_none();
                        plugin_groups
                            .entry(group_key)
                            .or_default()
                            .push((slot, ws, key, is_default));
                    }
                    native::WorkerSound::Vst3 { file, id, preset } => {
                        let group_key = ("vst3", file.clone(), id.clone());
                        let is_default = preset.is_none();
                        plugin_groups
                            .entry(group_key)
                            .or_default()
                            .push((slot, ws, key, is_default));
                    }
                    native::WorkerSound::Patch(_) => {
                        patch_batches.push(vec![(slot, ws, key)]);
                    }
                }
            }
        }
    }

    let mut worker_batches: Vec<Vec<WorkerBatchItem>> = Vec::new();
    for (_, mut items) in plugin_groups {
        // Measure default state (preset = None) first so subsequent presets can reuse the instance.
        items.sort_by_key(|(_, _, _, is_default)| !*is_default);
        let items: Vec<_> = items
            .into_iter()
            .map(|(slot, ws, key, _)| (slot, ws, key))
            .collect();
        for chunk in items.chunks(WORKER_BATCH_SIZE) {
            worker_batches.push(chunk.to_vec());
        }
    }
    worker_batches.extend(patch_batches);

    let next_in_process = AtomicUsize::new(0);
    let next_worker_batch = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let in_process_workers = in_process_measuring_threads().min(in_process_slots.len());
        for _ in 0..in_process_workers {
            scope.spawn(|| {
                loop {
                    let pos = next_in_process.fetch_add(1, Ordering::Relaxed);
                    if pos >= in_process_slots.len() || check().is_err() {
                        break;
                    }
                    let slot = in_process_slots[pos];
                    let sound = &catalog.sounds[candidates[slot]];
                    let key = measurement_key(&sound.source, &sound.stamp, &catalog.font_paths);
                    let result = measure_source(
                        &sound.source,
                        key.as_deref(),
                        &catalog.registry,
                        catalog.sample_rate,
                        run,
                    );
                    if let Ok(mut cell) = results[slot].lock() {
                        *cell = Some(result);
                    }
                    catalog.completed.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        let plugin_workers = MEASURING_THREADS.min(worker_batches.len());
        for _ in 0..plugin_workers {
            scope.spawn(|| {
                loop {
                    let batch_idx = next_worker_batch.fetch_add(1, Ordering::Relaxed);
                    if batch_idx >= worker_batches.len() || check().is_err() {
                        break;
                    }
                    let batch = &worker_batches[batch_idx];
                    let batch_sounds: Vec<native::WorkerSound> =
                        batch.iter().map(|(_, ws, _)| ws.clone()).collect();
                    let batch_result = crate::plugin_worker::measure_batch_isolated(
                        &batch_sounds,
                        catalog.sample_rate,
                        run.flag(),
                        |local_idx, result| {
                            let (slot, _, ref key) = batch[local_idx];
                            match &result {
                                Ok(measured) => {
                                    if let Some(key) = key.as_deref() {
                                        super::disk_cache::write(MEASUREMENT_CACHE, key, measured);
                                    }
                                }
                                Err(error) => {
                                    if let Some(key) = key.as_deref()
                                        && run.check().is_ok()
                                        && !error.contains("timed out")
                                        && !error.contains("cancelled")
                                    {
                                        super::disk_cache::write(
                                            MEASUREMENT_FAILURE_CACHE,
                                            key,
                                            error,
                                        );
                                    }
                                }
                            }
                            if let Ok(mut cell) = results[slot].lock() {
                                *cell = Some(result);
                            }
                            catalog.completed.fetch_add(1, Ordering::Relaxed);
                        },
                    );
                    if let Err(error) = batch_result {
                        let msg = error.to_string();
                        for (slot, _, _) in batch {
                            let mut filled = false;
                            if let Ok(mut cell) = results[*slot].lock()
                                && cell.is_none()
                            {
                                *cell = Some(Err(msg.clone()));
                                filled = true;
                            }
                            if filled {
                                catalog.completed.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
            });
        }
    });
    check()?;
    let mut sounds = Vec::new();
    let mut raw_rows = Vec::new();
    let mut characters = Vec::new();
    let mut envelopes = Vec::new();
    let mut skipped = Vec::new();
    let mut skipped_truncated = false;
    let mut row_bytes = 0usize;
    let mut index_bytes_limited = false;
    for (index, result) in candidates.iter().zip(results) {
        let sound = &catalog.sounds[*index];
        let result = result
            .into_inner()
            .ok()
            .flatten()
            .unwrap_or_else(|| Err("not measured".into()));
        // One sound whose measurement is not finite must not take the whole index with it.
        let result = result.and_then(|measured| {
            let finite = measured.features.iter().all(|v| v.is_finite())
                && [
                    measured.character.brightness,
                    measured.character.attack,
                    measured.character.sustain,
                    measured.character.release,
                    measured.character.noise,
                ]
                .iter()
                .all(|v| v.is_finite());
            if finite {
                Ok(measured)
            } else {
                Err("the measurement was not finite".into())
            }
        });
        match result {
            Ok(measured) => {
                let bytes = measured
                    .features
                    .len()
                    .saturating_mul(2 * std::mem::size_of::<f64>())
                    .saturating_add(
                        (5 + measured.features.len() / NOTE_FEATURE_COUNT * 24)
                            * std::mem::size_of::<f64>(),
                    )
                    .saturating_add(std::mem::size_of::<TimbreCharacter>());
                if row_bytes.saturating_add(bytes) > ACOUSTIC_INDEX_BYTE_LIMIT {
                    if Some(*index) == reference {
                        return Err("Reference acoustic features exceed the index budget".into());
                    }
                    index_bytes_limited = true;
                    break;
                }
                row_bytes += bytes;
                sounds.push(*index);
                raw_rows.push(measured.features);
                characters.push(measured.character);
                envelopes.push(measured.envelope);
            }
            Err(error) => {
                if Some(*index) == reference {
                    return Err(format!(
                        "Reference {} could not be measured: {}",
                        short_text(&sound.name, 160),
                        short_text(&error, 240)
                    ));
                }
                if skipped.len() < CATALOG_ERROR_LIMIT {
                    skipped.push(short_text(
                        &format!("{}: {error}", sound.name),
                        CATALOG_ERROR_CHARACTER_LIMIT,
                    ));
                } else if !skipped_truncated {
                    if let Some(last) = skipped.last_mut() {
                        *last = "Additional acoustic measurement diagnostics were omitted".into();
                    }
                    skipped_truncated = true;
                }
            }
        }
    }
    Ok(AcousticIndex {
        sounds,
        rows: acoustic_coordinates(&raw_rows, &characters, &envelopes).map_err(str::to_string)?,
        raw_rows,
        characters,
        envelopes,
        skipped,
        limited: measurable_count > ACOUSTIC_SOUND_LIMIT
            || index_bytes_limited
            || skipped_truncated,
    })
}

// Compare spectral evolution separately from the average overtone envelope.
// A missing region has no observable transition to or from it.
fn spectral_changes(note: &[f64]) -> impl Iterator<Item = f64> + '_ {
    note[..72].windows(48).step_by(24).flat_map(|pair| {
        let present = pair[..24].iter().any(|v| *v != 0.) && pair[24..].iter().any(|v| *v != 0.);
        (0..24).step_by(2).map(move |k| {
            if present {
                ((pair[k + 24] - pair[k]) / 4.).clamp(-3., 3.)
            } else {
                0.
            }
        })
    })
}

// Allocate squared distance by descriptor family across matched notes.
fn acoustic_coordinates(
    raw: &[Vec<f64>],
    characters: &[TimbreCharacter],
    envelopes: &[Option<SoundEnvelope>],
) -> Result<Vec<Vec<f64>>, &'static str> {
    let stats = TimbreStandardization::fit(raw)?;
    let width = stats.mean.len();
    let notes = (width / NOTE_FEATURE_COUNT).max(1) as f64;
    let mut rows = Vec::with_capacity(raw.len());
    for ((features, character), envelope) in raw.iter().zip(characters).zip(envelopes) {
        let mut row = Vec::with_capacity(width + 5 + width / NOTE_FEATURE_COUNT * 24);
        for (i, value) in features.iter().enumerate() {
            // Floors keep a homogeneous library from amplifying tiny measurement differences.
            // MFCC pairs are mean and spread. Release frames are often absent or truncated.
            let (weight, floor) = match i % NOTE_FEATURE_COUNT {
                d @ 0..48 if d.is_multiple_of(2) => (0.32 / 24., 0.5),
                0..48 => (0.12 / 24., 0.5),
                48..72 => (0.06 / 24., 0.5),
                76 | 82 | 88 => (0.06 / 3., 0.003),
                72..90 => (0.12 / 15., 0.03),
                90..93 => (0.02 / 3., 0.03),
                // Motion can also be a change of dominant harmonic.
                93 => (0.03, 0.08),
                94 => (0.01, 0.12),
                95..97 => (0.02, 0.08),
                _ => continue, // Routing metadata, excluded from acoustic distance.
            };
            let z = (value - stats.mean[i]) / stats.sd[i].max(floor);
            row.push(z.clamp(-3., 3.) * (weight / notes).sqrt());
        }
        for note in features.as_chunks::<NOTE_FEATURE_COUNT>().0 {
            row.extend(spectral_changes(note).map(|x| x * (0.1 / (24. * notes)).sqrt()));
        }
        let axes = SoundAxes::new(*character, envelope.as_ref().map(|e| &e.summary));
        // A fifth of the fixed range is one typical step on a map axis.
        row.extend(axes.position().map(|v| v / 0.4 * (0.15_f64 / 3.).sqrt()));
        row.extend([axes.noise, character.release].map(|v| (v - 0.5) / 0.25 * 0.025_f64.sqrt()));
        // Preserve the RMS distance convention used by search_instruments.
        let scale = (row.len() as f64).sqrt();
        row.iter_mut().for_each(|x| *x *= scale);
        rows.push(row);
    }
    Ok(rows)
}

pub(super) fn stamp(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let metadata = path.metadata().ok();
    format!(
        "{}:{:?}:{:?}",
        path.display(),
        metadata.as_ref().map(|m| m.len()),
        metadata.and_then(|m| m.modified().ok())
    )
}

fn clap_selection_stamp(file: &Path, preset: Option<&auris_clap::ClapPreset>) -> String {
    match preset.and_then(|preset| preset.location.as_deref()) {
        Some(location) => format!("{}|{}", stamp(file), stamp(Path::new(location))),
        None => stamp(file),
    }
}

fn vst3_selection_stamp(file: &Path, preset: Option<&auris_vst3::Vst3Preset>) -> String {
    match preset {
        Some(auris_vst3::Vst3Preset::File(path)) => {
            format!("{}|{}", stamp(file), stamp(path))
        }
        _ => stamp(file),
    }
}

fn vst_preset_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(target_os = "windows") {
        if let Some(documents) = dirs::document_dir() {
            roots.push(documents.join("VST3 Presets"));
        }
        if let Some(data) = dirs::config_dir() {
            roots.push(data.join("VST3 Presets"));
        }
        if let Some(data) = std::env::var_os("PROGRAMDATA") {
            roots.push(PathBuf::from(data).join("VST3 Presets"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Library/Audio/Presets"));
        }
        roots.push(PathBuf::from("/Library/Audio/Presets"));
        roots.push(PathBuf::from("/Network/Library/Audio/Presets"));
    } else {
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(".vst3/presets"));
        }
        roots.push(PathBuf::from("/usr/share/vst3/presets"));
        roots.push(PathBuf::from("/usr/local/share/vst3/presets"));
    }
    if let Some(folder) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        roots.push(folder.join(if cfg!(target_os = "linux") {
            "vst3/presets"
        } else {
            "VST3 Presets"
        }));
    }
    roots
}
fn vst_preset_files() -> (Vec<(PathBuf, String)>, bool) {
    use std::io::Read;
    let mut pending = Vec::new();
    let mut traversal_bytes = 0usize;
    let mut truncated = false;
    for path in vst_preset_roots() {
        let bytes = path.as_os_str().len();
        if traversal_bytes.saturating_add(bytes) > DISCOVERY_PATH_BYTE_LIMIT {
            truncated = true;
            break;
        }
        traversal_bytes += bytes;
        pending.push((path, 0usize));
    }
    let mut found = Vec::new();
    let mut found_bytes = 0usize;
    let mut visited = 0usize;
    'walk: while let Some((path, depth)) = pending.pop() {
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if depth >= DISCOVERY_DEPTH_LIMIT {
                truncated = true;
                continue;
            }
            if let Ok(entries) = path.read_dir() {
                for entry in entries.flatten() {
                    visited += 1;
                    let path = entry.path();
                    let bytes = path.as_os_str().len();
                    if visited > DISCOVERY_ENTRY_LIMIT
                        || traversal_bytes.saturating_add(bytes) > DISCOVERY_PATH_BYTE_LIMIT
                    {
                        truncated = true;
                        break 'walk;
                    }
                    traversal_bytes += bytes;
                    pending.push((path, depth + 1));
                }
            }
        } else if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("vstpreset"))
        {
            let mut header = [0u8; 48];
            if std::fs::File::open(&path)
                .and_then(|mut f| f.read_exact(&mut header))
                .is_ok()
                && &header[..4] == b"VST3"
                && let Ok(class) = std::str::from_utf8(&header[8..40])
            {
                let bytes = path.as_os_str().len().saturating_add(class.len());
                if found.len() >= DISCOVERY_FILE_LIMIT
                    || found_bytes.saturating_add(bytes) > DISCOVERY_PATH_BYTE_LIMIT
                {
                    truncated = true;
                    break;
                }
                found_bytes += bytes;
                found.push((path, class.to_owned()));
            }
        }
    }
    found.sort();
    (found, truncated)
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{Scratch, session};
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn serial_test() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn isolated_job(session: &Session) -> SoundLibraryJob {
        let mut job = session.sound_library_job(&[]);
        // Unit tests exercise the catalog independently of machine-installed native binaries.
        job.scan_plugins = false;
        job
    }

    // A hang guard, not a latency target. The worker measures the whole built-in
    // catalog while other tests compete for CPU on shared CI runners.
    fn wait_for_index(catalog: &Catalog) {
        let deadline = Instant::now() + Duration::from_secs(180);
        while catalog.index.lock().unwrap().result.is_none() {
            assert!(
                Instant::now() < deadline,
                "sound index timed out after 180s (measured {}/{})",
                catalog.completed.load(Ordering::Relaxed),
                catalog.measuring_total.load(Ordering::Relaxed),
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A job whose plugin listing is supplied rather than asked of the worker process.
    fn listed_plugin_job(session: &Session) -> SoundLibraryJob {
        let mut job = session.sound_library_job(&[]);
        job.native_snapshot = Some(NativeCatalog {
            program_banks: Vec::new(),
            sounds: vec![Sound::stamped(
                "Quarantine Synth (default)".into(),
                "Example Vendor / Quarantine Synth".into(),
                "safe listed descriptor".into(),
                Source::Clap {
                    // This path deliberately does not exist. A successful test therefore proves
                    // the catalog consumes the listing instead of loading the binary.
                    file: PathBuf::from("NeverLoad.clap"),
                    id: "example.quarantine.synth".into(),
                    preset: None,
                },
                "stamp when it was listed".into(),
            )],
            diagnostics: vec!["NeverLoad.clap: one preset provider failed".into()],
            inventory: Vec::new(),
            stamps: vec!["stamp when it was listed".into()],
            status: NativePluginStatus {
                discovered_files: 3,
                listed_files: 1,
                cached_files: 1,
                failed_files: 1,
                truncated: false,
            },
        });
        job
    }

    fn search(job: SoundLibraryJob, name: &str, source: Option<SoundSource>) -> serde_json::Value {
        let response = job
            .run(
                SoundSearch {
                    name: name.into(),
                    limit: 10,
                    filter: SoundFilter {
                        source,
                        library: None,
                    },
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        serde_json::from_str(&response).unwrap()
    }

    fn pressure_catalog_cache() {
        for _ in 0..6 {
            let other = session();
            drop(isolated_job(&other).catalog(false).unwrap());
        }
    }

    #[test]
    fn a_library_font_that_could_not_load_says_why_in_every_search_page() {
        let _serial = serial_test();
        let scratch = Scratch::new("unloaded-library-font");
        let library = scratch.join("soundfonts.json");
        let path = scratch.soundfont("Grand.sf2");
        let with_library = || {
            Session::new(crate::SessionOptions::headless().with_soundfont_library(&library))
                .unwrap()
        };
        let font = with_library().import_soundfont(&path).unwrap();
        // The file the library names goes away between launches. That is its own copy on the
        // shelf now, not the file in a download folder it was picked from.
        let placed = crate::library::soundfonts::read(&library).unwrap()[0]
            .path
            .clone();
        std::fs::remove_file(&placed).unwrap();
        let session = with_library();
        assert!(!session.soundfont_is_loaded(font));
        let error = session.soundfont_load_error(font).unwrap();
        assert!(
            error.contains("Grand.sf2") && error.contains("not loaded"),
            "{error}"
        );

        let response = isolated_job(&session)
            .run(
                SoundSearch {
                    name: "piano".into(),
                    limit: 10,
                    offset: 0,
                    filter: SoundFilter::default(),
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["unloaded_soundfonts"][0], error.as_str());
        assert!(response["scan_error_count"].as_u64().unwrap() >= 1);
        let diagnostics = isolated_job(&session).diagnostics(0, 16).unwrap();
        assert!(diagnostics.contains("not loaded"), "{diagnostics}");
    }

    #[test]
    fn a_loaded_font_reports_no_error_and_is_shared_between_sessions() {
        let _serial = serial_test();
        let scratch = Scratch::new("shared-library-font");
        let library = scratch.join("soundfonts.json");
        let path = scratch.soundfont("Grand.sf2");
        let with_library = || {
            Session::new(crate::SessionOptions::headless().with_soundfont_library(&library))
                .unwrap()
        };
        with_library().import_soundfont(&path).unwrap();
        // Two sessions open beside each other, as the window and a workshop composer do.
        let first = with_library();
        let second = with_library();
        let font = first.soundfonts().next().unwrap().id;
        let other = second.soundfonts().next().unwrap().id;
        assert_eq!(second.soundfont_load_error(other), None);
        assert!(Arc::ptr_eq(
            &first.fonts.get(font).unwrap(),
            &second.fonts.get(other).unwrap()
        ));
    }

    #[test]
    fn listed_plugin_sounds_are_searchable_and_measurable_like_any_other() {
        let _serial = serial_test();
        let session = session();
        let response = search(listed_plugin_job(&session), "quarantine", None);
        let id = response["sounds"][0]["id"].as_str().unwrap();

        assert_eq!(response["native_plugins"]["mode"], "worker_process");
        assert_eq!(response["native_plugins"]["failed_files"], 1);
        assert_eq!(response["native_plugins"]["cached_listings"], 1);
        assert_eq!(response["libraries"][0]["source"], "clap");
        let sound = resolve_library_sound(&session.sound_library_scopes(&[]), id).unwrap();
        assert!(measurable(&sound), "plugin sounds join the acoustic index");
        assert!(
            worker_sound(&sound.source).is_some(),
            "and are measured in the worker"
        );
        let diagnostics = session.sound_library_job(&[]).diagnostics(0, 10).unwrap();
        assert!(
            diagnostics.contains("preset provider failed"),
            "{diagnostics}"
        );
    }

    #[test]
    fn a_plugin_replaced_since_it_was_listed_is_refused_without_loading_it() {
        let _serial = serial_test();
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let response = search(listed_plugin_job(&session), "quarantine", None);
        let id = response["sounds"][0]["id"].as_str().unwrap();
        session.forget_history();

        let error = session.use_library_sound(track, id, &[]).unwrap_err();

        assert!(error.contains("changed after discovery"), "{error}");
        assert!(!session.can_undo());
    }

    #[test]
    fn listed_search_handles_still_drive_the_existing_selection_contract() {
        let _serial = serial_test();
        let mut session = session();
        let track = session
            .add_default_instrument_track("Safe selection")
            .unwrap();
        let response = search(
            listed_plugin_job(&session),
            "FM 2-Op",
            Some(SoundSource::Builtin),
        );
        let id = response["sounds"][0]["id"].as_str().unwrap();

        session.forget_history();
        session.use_library_sound(track, id, &[]).unwrap();

        assert_eq!(session.undo(), Some(crate::Edit::ChangeInstrument));
    }

    #[test]
    fn physical_choices_survive_setup_reselection_undo_and_reload() {
        use crate::session::{SetupTrack, SetupTrackKind};
        let _serial = serial_test();
        let mut studio = session();
        let scratch = Scratch::new("physical-choices");
        let lookup = |name| {
            let response = search(isolated_job(&studio), name, Some(SoundSource::Builtin));
            let hit = &response["sounds"][0];
            assert!(hit["name"].as_str().unwrap().contains(name), "{response}");
            hit["id"].as_str().unwrap().to_owned()
        };
        assert_ne!(lookup("Whistle"), lookup("Flute"));
        let piccolo = lookup("Piccolo");
        let tracks = [
            "Flute",
            "Solo Violin",
            "Cello",
            "Oboe",
            "Tuba",
            "Glockenspiel",
            "Handbell",
        ]
        .map(|name| SetupTrack {
            name: name.into(),
            kind: SetupTrackKind::Instrument,
            sound_id: Some(lookup(name)),
            clip: None,
        });
        let track_count = studio.project.tracks.len();
        studio.setup_tracks(&tracks, &[]).unwrap();
        let flute = studio.project.tracks[track_count].id;
        let choice = |studio: &Session, index: usize| {
            studio.project.tracks[track_count + index]
                .kind
                .as_instrument()
                .unwrap()
                .instrument_state
                .params["instrument"]
        };
        studio.use_library_sound(flute, &piccolo, &[]).unwrap();
        assert_eq!(choice(&studio, 0), 2.0);
        assert_eq!(studio.undo(), Some(crate::Edit::ChangeInstrument));
        assert_eq!(choice(&studio, 0), 1.0);
        studio.save_as(&scratch.join("Choices.auris")).unwrap();
        let mut restored = session();
        restored
            .open(&scratch.join("Choices/Choices.auris"))
            .unwrap();
        assert_eq!(
            restored.project.tracks[track_count + 1]
                .kind
                .as_instrument()
                .unwrap()
                .instrument_state
                .params["players"],
            1.0
        );
        assert_eq!(
            [0, 1, 2, 3, 4].map(|index| choice(&restored, index)),
            [1., 1., 3., 1., 3.]
        );
        for (index, key, value) in [(5, "bar", 3.0), (6, "bell", 2.0)] {
            let track = &restored.project.tracks[track_count + index];
            assert_eq!(
                track.kind.as_instrument().unwrap().instrument_state.params[key],
                value
            );
        }
    }

    #[test]
    fn saved_user_and_factory_sounds_are_found_and_applied_with_their_inserts() {
        let _serial = serial_test();
        let scratch = Scratch::new("user-sounds-in-search");
        let book = scratch.join("sounds.json");
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let reverb = session
            .registry()
            .effects()
            .next()
            .map(|descriptor| descriptor.id.to_string())
            .unwrap();
        session.add_effect(Some(track), &reverb).unwrap();
        session
            .save_sound(track, "Quiet Glass Lead", &book)
            .unwrap();
        let mut job = isolated_job(&session);
        job.user_sounds = Some(book.clone());

        let response = search(job, "glass", Some(SoundSource::User));
        assert_eq!(response["total"], 1, "{response}");
        assert_eq!(response["libraries"][0]["source"], "user");
        let id = response["sounds"][0]["id"].as_str().unwrap().to_owned();

        let other = session.add_default_instrument_track("Bare").unwrap();
        session.forget_history();
        session.use_library_sound(other, &id, &[]).unwrap();
        let inserts = |session: &Session, track| {
            session
                .project()
                .track(track)
                .unwrap()
                .mixer
                .effects
                .iter()
                .map(|slot| slot.effect_id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(inserts(&session, other), vec![reverb]);
        assert_eq!(session.undo(), Some(crate::Edit::ApplySoundPreset));

        let factory = search(isolated_job(&session), "", Some(SoundSource::Factory));
        assert!(factory["total"].as_u64().unwrap() > 0, "{factory}");
        assert_eq!(factory["libraries"][0]["source"], "factory");

        let rock = search(
            isolated_job(&session),
            "rock drum",
            Some(SoundSource::Factory),
        );
        assert!(
            rock["sounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["name"] == "Rock drum kit"),
            "{rock}"
        );
        let pop = search(
            isolated_job(&session),
            "pop drum",
            Some(SoundSource::Factory),
        );
        assert!(
            pop["sounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["name"] == "Tight pop kit"),
            "{pop}"
        );
    }

    #[test]
    fn a_sound_saved_after_the_catalog_was_built_is_found_next_time() {
        let _serial = serial_test();
        let scratch = Scratch::new("user-sounds-stale-catalog");
        let book = scratch.join("sounds.json");
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let job = |session: &Session| {
            let mut job = isolated_job(session);
            job.user_sounds = Some(book.clone());
            job
        };
        assert_eq!(
            search(job(&session), "amber", Some(SoundSource::User))["total"],
            0
        );

        session.save_sound(track, "Amber Keys", &book).unwrap();

        assert_eq!(
            search(job(&session), "amber", Some(SoundSource::User))["total"],
            1
        );
    }

    #[test]
    fn a_saved_sound_made_of_built_in_parts_is_measured_here_and_one_with_a_file_is_not() {
        let builtin = crate::SoundPreset {
            name: "Plain".into(),
            instrument_id: crate::DEFAULT_INSTRUMENT.into(),
            state: PluginState::default(),
            file: None,
            soundfont: None,
            effects: Vec::new(),
        };
        let hosted = crate::SoundPreset {
            file: Some(PathBuf::from("Somebody.clap")),
            instrument_id: "clap:example.synth".into(),
            ..builtin.clone()
        };
        let patch = |sound| Source::Patch {
            origin: super::super::PatchOrigin::User,
            sound: Arc::new(sound),
        };

        assert!(worker_sound(&patch(builtin.clone())).is_none());
        assert!(worker_sound(&patch(hosted.clone())).is_some());
        assert_eq!(measurement_key(&patch(builtin.clone()), "", &[]), None);
        assert!(measurement_key(&patch(hosted), "stamp", &[]).is_some());
        let registry = crate::default_registry(auris_sampler::SoundFontBank::shared());
        let measured = measure_source(
            &patch(builtin),
            None,
            &registry,
            48_000.,
            &TimbreMapControl::default(),
        )
        .unwrap();
        assert!(measured.features.iter().all(|v| v.is_finite()));
        assert!(measured.envelope.is_some());
    }

    #[test]
    fn a_cancelled_search_stops_before_discovery() {
        let _serial = serial_test();
        let session = session();
        let cancelled = AtomicBool::new(true);

        let error = listed_plugin_job(&session)
            .run_cancellable(
                SoundSearch {
                    name: "quarantine".into(),
                    limit: 1,
                    ..Default::default()
                },
                false,
                &cancelled,
            )
            .unwrap_err();

        assert_eq!(error, "Sound search cancelled");
    }

    fn catalog_is_cached(key: &str) -> bool {
        CATALOGS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .iter()
            .any(|catalog| catalog.key == key)
    }

    #[test]
    fn sound_handles_are_process_scoped_compact_refreshable_and_bounded() {
        let _serial = serial_test();
        let mut handles = IssuedSounds::default();
        let first = handles.generation("current", Some("snapshot-a"), false);
        assert!(first.starts_with("g:"));
        assert_eq!(
            handles.generation("current", Some("snapshot-a"), false),
            first
        );
        assert!(!handles.restore_generation("current", "g:different-token", "snapshot-a"));
        assert!(!handles.restore_generation("current", &first, "snapshot-b"));
        assert_eq!(
            handles.generation("current", Some("snapshot-a"), false),
            first
        );
        let first_id = generated_sound_id(&first, "source digest");
        assert!(first_id.len() <= 23);
        let mut sound = Sound::new(
            "Issued".into(),
            "Auris".into(),
            String::new(),
            Source::Builtin("auris.synth.poly".into()),
        );
        sound.id = first_id.clone();
        let sound = Arc::new(sound);
        assert_eq!(
            handles.issue(
                "current",
                &first,
                vec![IssuedSound {
                    bytes: sound.retained_bytes(),
                    sound,
                }],
            ),
            IssueStatus::Issued
        );
        assert!(handles.resolve("current", &first_id).is_some());

        let refreshed = handles.generation("current", None, true);
        assert_ne!(refreshed, first);
        assert_ne!(generated_sound_id(&refreshed, "source digest"), first_id);
        assert!(handles.resolve("current", &first_id).is_none());
        assert_eq!(
            handles.issue("current", &first, Vec::new()),
            IssueStatus::Stale
        );
        assert_eq!(
            handles.generation("current", Some("snapshot-b"), false),
            refreshed
        );
        let changed = handles.generation("current", Some("snapshot-c"), false);
        assert_ne!(changed, refreshed);
        assert_eq!(
            handles.issue("current", &refreshed, Vec::new()),
            IssueStatus::Stale
        );
        for index in 0..=CATALOG_GENERATION_LIMIT {
            handles.generation(&format!("snapshot-{index}"), Some("same"), false);
        }
        assert_eq!(handles.generations.len(), CATALOG_GENERATION_LIMIT);
        assert_eq!(handles.sound_count, 0);
        assert!(handles.restore_generation("current", &changed, "snapshot-c"));
        assert_eq!(handles.generations.len(), CATALOG_GENERATION_LIMIT);
        assert_eq!(
            handles.generations.back().map(|entry| entry.token.as_str()),
            Some(changed.as_str())
        );

        let bounded = handles.generation("bounded", Some("snapshot"), false);
        let sounds = (0..ISSUED_SOUND_LIMIT)
            .map(|index| {
                let mut sound = Sound::new(
                    "Issued".into(),
                    "Auris".into(),
                    String::new(),
                    Source::Builtin("auris.synth.poly".into()),
                );
                sound.id = format!("s:{index}");
                let sound = Arc::new(sound);
                IssuedSound {
                    bytes: sound.retained_bytes(),
                    sound,
                }
            })
            .collect();
        assert_eq!(
            handles.issue("bounded", &bounded, sounds),
            IssueStatus::Issued
        );
        let mut newest = Sound::new(
            "Newest".into(),
            "Auris".into(),
            String::new(),
            Source::Builtin("auris.synth.poly".into()),
        );
        newest.id = format!("s:{ISSUED_SOUND_LIMIT}");
        let newest = Arc::new(newest);
        assert_eq!(
            handles.issue(
                "bounded",
                &bounded,
                vec![IssuedSound {
                    bytes: newest.retained_bytes(),
                    sound: newest,
                }],
            ),
            IssueStatus::Issued
        );
        assert_eq!(handles.sound_count, ISSUED_SOUND_LIMIT);
        assert!(handles.byte_count <= ISSUED_SOUND_BYTE_LIMIT);
        assert!(handles.resolve("bounded", "s:0").is_none());
        assert!(
            handles
                .resolve("bounded", &format!("s:{ISSUED_SOUND_LIMIT}"))
                .is_some()
        );
        let oversized = Arc::new(Sound::new(
            "Oversized".into(),
            "Provider".into(),
            String::new(),
            Source::Builtin("test".into()),
        ));
        assert_eq!(
            handles.issue(
                "bounded",
                &bounded,
                vec![IssuedSound {
                    sound: oversized,
                    bytes: ISSUED_SOUND_BYTE_LIMIT + 1,
                }],
            ),
            IssueStatus::TooLarge
        );
    }

    #[test]
    fn restored_generation_expires_issued_handles_when_the_fingerprint_changes() {
        let _serial = serial_test();
        let mut handles = IssuedSounds::default();
        let key = "restored scope";
        let generation = handles.generation(key, Some("snapshot-a"), false);
        for index in 0..=CATALOG_GENERATION_LIMIT {
            handles.generation(
                &format!("generation-pressure-{index}"),
                Some("other snapshot"),
                false,
            );
        }
        assert!(handles.generations.iter().all(|entry| entry.key != key));
        assert!(handles.restore_generation(key, &generation, "snapshot-a"));

        let mut sound = Sound::new(
            "Issued before the change".into(),
            "Provider".into(),
            String::new(),
            Source::Builtin("test".into()),
        );
        sound.id = generated_sound_id(&generation, "source digest");
        let id = sound.id.clone();
        let sound = Arc::new(sound);
        assert_eq!(
            handles.issue(
                key,
                &generation,
                vec![IssuedSound {
                    bytes: sound.retained_bytes(),
                    sound,
                }],
            ),
            IssueStatus::Issued
        );

        let changed = handles.generation(key, Some("snapshot-b"), false);
        assert_ne!(changed, generation);
        assert!(handles.resolve(key, &id).is_none());
    }

    #[test]
    fn cached_catalog_restores_its_evicted_generation_for_a_fresh_text_search() {
        let _serial = serial_test();
        let session = session();
        let first = query(&session, "auris", 1, 0, false).unwrap();
        let id = first["sounds"][0]["id"].as_str().unwrap().to_owned();
        let job = isolated_job(&session);
        let key = job.key.clone();
        let catalog = job.catalog(false).unwrap();
        let generation = catalog.generation.clone();
        drop(catalog);

        let prefix = crate::transient_id::transient_id("generation-pressure");
        {
            let mut handles = ISSUED_SOUNDS.get_or_init(Default::default).lock().unwrap();
            for index in 0..=CATALOG_GENERATION_LIMIT {
                handles.generation(
                    &format!("{prefix}-{index}"),
                    Some("isolated snapshot"),
                    false,
                );
            }
            assert!(handles.generations.iter().all(|entry| entry.key != key));
        }
        assert!(catalog_is_cached(&key));
        assert!(issued_sound(&key, &id).is_err());

        let second = query(&session, "auris", 1, 0, false).unwrap();
        assert_eq!(second["sounds"][0]["id"], id);
        assert!(issued_sound(&key, &id).is_ok());
        let handles = ISSUED_SOUNDS.get_or_init(Default::default).lock().unwrap();
        assert!(
            handles
                .generations
                .iter()
                .any(|entry| entry.key == key && entry.token == generation)
        );
    }

    fn empty_catalog(key: &str) -> Arc<Catalog> {
        Arc::new(Catalog {
            key: key.into(),
            fingerprint: format!("fingerprint-{key}"),
            generation: format!("generation-{key}"),
            sounds: Vec::new(),
            errors: Vec::new(),
            unloaded_fonts: Vec::new(),
            inventory: Vec::new(),
            index: Mutex::new(IndexState::default()),
            completed: AtomicUsize::new(0),
            measuring_total: AtomicUsize::new(0),
            control: TimbreMapControl::default(),
            native_status: None,
            user_sounds_stamp: None,
            program_banks: Vec::new(),
            sample_rate: 48_000.,
            registry: crate::default_registry(auris_sampler::SoundFontBank::shared()),
            font_paths: Vec::new(),
        })
    }

    #[test]
    fn discovery_inventory_reports_missing_roots_and_pages_after_errors() {
        let _serial = serial_test();
        let scratch = Scratch::new("inventory-roots");
        let missing = scratch.join("Missing");
        let roots = root_inventory(std::slice::from_ref(&missing));
        // The roots are the worker's to look at: a disconnected volume must not block here.
        assert!(roots.iter().all(|entry| entry["status"] == "worker_scan"));
        assert!(
            roots
                .iter()
                .any(|entry| entry["path"] == missing.to_string_lossy().as_ref())
        );
        let session = session();
        let job = isolated_job(&session);
        let mut catalog = empty_catalog(&job.key);
        let inner = Arc::get_mut(&mut catalog).unwrap();
        inner.errors.push("example loading failure".into());
        inner.inventory = roots;
        {
            let mut catalogs = CATALOGS.get_or_init(Default::default).lock().unwrap();
            reserve_catalog_slot(&mut catalogs).unwrap();
            catalogs.push(catalog.clone());
        }
        let answer: serde_json::Value =
            serde_json::from_str(&job.diagnostics(1, 1).unwrap()).unwrap();
        assert_eq!(answer["entries"][0]["kind"], "root");
        assert_eq!(answer["error_count"], 1);
        assert_eq!(answer["next_offset"], 2);
        let last = 1 + catalog.inventory.len();
        assert!(job.diagnostics(last, 1).is_ok());
        assert!(job.diagnostics(last + 1, 1).is_err());
        CATALOGS
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .retain(|cached| !Arc::ptr_eq(cached, &catalog));
        let mut inventory = Vec::new();
        for _ in 0..CATALOG_ERROR_LIMIT + 2 {
            record_inventory(&mut inventory, serde_json::json!({"kind":"plugin"}));
        }
        assert_eq!(inventory.len(), CATALOG_ERROR_LIMIT);
        assert_eq!(inventory.last().unwrap()["status"], "truncated");
    }

    #[test]
    fn catalog_cache_reserves_strict_slots_without_cancelling_active_searches() {
        let _serial = serial_test();
        let mut active = Vec::new();
        let mut active_leases = Vec::new();
        let mut active_controls = Vec::new();
        for index in 0..CATALOG_LIMIT {
            let catalog = empty_catalog(&format!("active-{index}"));
            active_controls.push(catalog.control.clone());
            active_leases.push(catalog.clone());
            active.push(catalog);
        }
        assert!(reserve_catalog_slot(&mut active).is_err());
        assert_eq!(active.len(), CATALOG_LIMIT);
        assert!(
            active_controls
                .iter()
                .all(|control| control.check().is_ok())
        );
        drop(active_leases);

        let mut cache_owned = (0..CATALOG_LIMIT)
            .map(|index| empty_catalog(&format!("cached-{index}")))
            .collect::<Vec<_>>();
        let evicted_control = cache_owned[0].control.clone();
        reserve_catalog_slot(&mut cache_owned).unwrap();
        assert_eq!(cache_owned.len(), CATALOG_LIMIT - 1);
        assert!(evicted_control.check().is_err());
        cache_owned.push(empty_catalog("incoming"));
        assert_eq!(cache_owned.len(), CATALOG_LIMIT);
    }

    #[test]
    fn discovery_admission_recovers_after_a_builder_panics() {
        let _serial = serial_test();
        let lock = Arc::new(Mutex::new(()));
        let worker_lock = Arc::clone(&lock);
        let result = std::thread::spawn(move || {
            let _guard = worker_lock.lock().unwrap();
            panic!("poison the test admission mutex");
        })
        .join();
        assert!(result.is_err());
        assert!(lock.is_poisoned());

        drop(try_discovery_lock(&lock).unwrap());
        assert!(!lock.is_poisoned());
    }

    #[test]
    fn a_search_waits_for_another_scan_but_not_forever_nor_once_cancelled() {
        let lock = Arc::new(Mutex::new(()));
        // Released by its scan a moment later: the waiter gets in.
        let held = Arc::clone(&lock);
        let (taken, ready) = std::sync::mpsc::channel();
        let scan = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            taken.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
        });
        ready.recv().unwrap();
        let started = Instant::now();
        drop(wait_for_discovery_lock(&lock, None, Duration::from_secs(10)).unwrap());
        assert!(started.elapsed() >= Duration::from_millis(100));
        scan.join().unwrap();

        // Never released: the waiter gives up at its deadline, or at once when cancelled.
        let _guard = lock.lock().unwrap();
        let error = wait_for_discovery_lock(&lock, None, Duration::from_millis(250)).unwrap_err();
        assert!(error.contains("still busy"), "{error}");
        let cancelled = AtomicBool::new(true);
        let started = Instant::now();
        let error =
            wait_for_discovery_lock(&lock, Some(&cancelled), Duration::from_secs(10)).unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn acoustic_worker_permits_are_bounded_and_returned_on_drop() {
        let _serial = serial_test();
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        COUNTER.store(0, Ordering::Relaxed);
        let mut permits = (0..ACOUSTIC_WORKER_LIMIT)
            .map(|_| AcousticWorkerPermit::acquire_from(&COUNTER).unwrap())
            .collect::<Vec<_>>();
        assert!(AcousticWorkerPermit::acquire_from(&COUNTER).is_none());
        drop(permits.pop());
        let replacement = AcousticWorkerPermit::acquire_from(&COUNTER).unwrap();
        drop(replacement);
        drop(permits);
        assert_eq!(COUNTER.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn measurement_budget_spans_banks_and_preserves_the_reference() {
        let sounds: Vec<_> = (0..22)
            .map(|i| {
                let library = if i < 12 {
                    "A"
                } else if i < 21 {
                    "B"
                } else {
                    "C"
                };
                Sound::stamped(
                    i.to_string(),
                    library.into(),
                    String::new(),
                    Source::Clap {
                        file: "test.clap".into(),
                        id: library.into(),
                        preset: None,
                    },
                    "test".into(),
                )
            })
            .collect();
        assert_eq!(
            measurement_candidates(&sounds, None, 7),
            [2, 6, 10, 13, 16, 19, 21]
        );
        let pinned = measurement_candidates(&sounds, Some(0), 8);
        assert_eq!(pinned[0], 0);
        assert_eq!(pinned.len(), 8);
        assert!(pinned[1..].iter().all(|&i| i != 0));
        assert_eq!(
            measurement_candidates(&sounds, None, 22),
            (0..22).collect::<Vec<_>>()
        );
    }

    #[test]
    fn bounded_acoustic_index_resets_for_a_reference_outside_its_snapshot() {
        let _serial = serial_test();
        let mut state = IndexState {
            started: true,
            reference: Some(0),
            run: TimbreMapControl::default(),
            result: Some(Ok(Arc::new(AcousticIndex {
                characters: Vec::new(),
                envelopes: Vec::new(),
                sounds: (0..ACOUSTIC_SOUND_LIMIT).collect(),
                rows: Vec::new(),
                raw_rows: Vec::new(),
                skipped: Vec::new(),
                limited: true,
            }))),
        };
        assert!(state.reset_if_reference_missing(ACOUSTIC_SOUND_LIMIT));
        assert!(!state.started);
        assert!(state.reference.is_none());
        assert!(state.result.is_none());

        state.started = true;
        state.reference = Some(4);
        state.result = Some(Err("reference failed".into()));
        assert!(!state.reset_if_reference_missing(4));
        assert!(state.reset_if_reference_missing(5));
        assert!(state.result.is_none());
    }

    #[test]
    fn catalog_metadata_and_diagnostics_have_hard_storage_limits() {
        let _serial = serial_test();
        let mut budget = CatalogBudget {
            sound_bytes: CATALOG_SOUND_BYTE_LIMIT,
            ..CatalogBudget::default()
        };
        let mut sounds = Vec::new();
        assert!(!budget.push_sound(
            &mut sounds,
            Sound::new(
                "Beyond budget".into(),
                "Provider".into(),
                String::new(),
                Source::Builtin("test".into()),
            )
        ));
        assert!(sounds.is_empty());
        assert!(budget.sounds_truncated);

        let mut errors = Vec::new();
        for index in 0..=CATALOG_ERROR_LIMIT {
            budget.push_error(
                &mut errors,
                format!(
                    "{index}: {}",
                    "x".repeat(CATALOG_ERROR_CHARACTER_LIMIT + 20)
                ),
            );
        }
        assert_eq!(errors.len(), CATALOG_ERROR_LIMIT);
        assert!(
            errors
                .iter()
                .take(CATALOG_ERROR_LIMIT - 1)
                .all(|error| error.chars().count() <= CATALOG_ERROR_CHARACTER_LIMIT + 1)
        );
        assert_eq!(
            errors.last().unwrap(),
            "Additional sound discovery diagnostics were omitted"
        );

        let mut deduplicating = CatalogBudget::default();
        let mut unique_sounds = Vec::new();
        let duplicate = Sound::new(
            "Duplicate".into(),
            "Provider".into(),
            String::new(),
            Source::Builtin("duplicate".into()),
        );
        for _ in 0..=CATALOG_SOUND_LIMIT {
            assert!(deduplicating.push_sound(&mut unique_sounds, duplicate.clone()));
        }
        assert!(deduplicating.push_sound(
            &mut unique_sounds,
            Sound::new(
                "Unique".into(),
                "Provider".into(),
                String::new(),
                Source::Builtin("unique".into()),
            )
        ));
        assert_eq!(unique_sounds.len(), 2);
        assert!(!deduplicating.sounds_truncated);
    }

    #[test]
    fn bank_changes_invalidate_measurements_and_only_hide_unassigned_obxf_slots() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("01.fxp");
        let mut item = native::ListedSound {
            name: "Program 0".into(),
            library: "Test".into(),
            tags: String::new(),
            sound: native::WorkerSound::Vst3 {
                file: root.path().join("instrument.vst3"),
                id: OBXF_ID.into(),
                preset: Some(native::Vst3PresetWire::Program { unit: 0, index: 0 }),
            },
        };
        let (empty, _) = bank_snapshot(root.path()).unwrap();
        assert!(unassigned(&item, empty));
        std::fs::write(&path, b"first").unwrap();
        let (count, first) = bank_snapshot(root.path()).unwrap();
        assert!(!unassigned(&item, count));
        let key = |stamp: &str| {
            let sound = listed_sound(item.clone(), Some(stamp));
            measurement_key(&sound.source, &sound.stamp, &[]).unwrap()
        };
        std::fs::write(&path, b"replacement").unwrap();
        assert_ne!(key(&first), key(&bank_snapshot(root.path()).unwrap().1));
        if let native::WorkerSound::Vst3 { id, .. } = &mut item.sound {
            *id = "other".into();
        }
        assert!(!unassigned(&item, 0));
    }

    #[test]
    fn selection_stamps_detect_changes_to_external_clap_presets() {
        let _serial = serial_test();
        let scratch = Scratch::new("clap-selection-stamp");
        let plugin = scratch.join("Plugin.clap");
        let preset_path = scratch.join("Preset.bin");
        std::fs::write(&plugin, b"plugin").unwrap();
        std::fs::write(&preset_path, b"preset").unwrap();
        let preset = auris_clap::ClapPreset {
            name: "Preset".into(),
            plugin_ids: vec!["plugin.id".into()],
            location: Some(preset_path.to_string_lossy().into_owned()),
            load_key: None,
            features: Vec::new(),
        };
        let before = clap_selection_stamp(&plugin, Some(&preset));
        std::fs::write(&preset_path, b"changed preset contents").unwrap();
        assert_ne!(before, clap_selection_stamp(&plugin, Some(&preset)));
    }

    #[test]
    fn source_filters_precede_paging_and_metadata_is_shared() {
        let _serial = serial_test();
        let scratch = Scratch::new("filtered-sounds");
        let mut session = session();
        session.save_as(&scratch.join("Filter.auris")).unwrap();
        let result = isolated_job(&session)
            .run(
                SoundSearch {
                    name: "auris".into(),
                    limit: 2,
                    offset: 0,
                    filter: SoundFilter {
                        source: Some(SoundSource::Builtin),
                        library: Some("AURIS".into()),
                    },
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(
            value["libraries"],
            serde_json::json!([{"name":"Auris","source":"builtin"}])
        );
        for sound in value["sounds"].as_array().unwrap() {
            assert!(sound["id"].as_str().unwrap().len() < 24);
            assert_eq!(sound["library"], 0);
            assert!(sound.get("source").is_none());
        }
        assert!(value.get("scan_errors").is_none());
        assert!(value.get("usage").is_none());
        let empty = isolated_job(&session)
            .run(
                SoundSearch {
                    name: "auris".into(),
                    limit: 1,
                    offset: 0,
                    filter: SoundFilter {
                        source: Some(SoundSource::Clap),
                        library: None,
                    },
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&empty).unwrap()["total"],
            0
        );
        // Diagnostics intentionally inspect an existing heavy snapshot rather than rebuilding it.
        // Keep that snapshot leased so this assertion remains valid while cache-pressure tests run
        // in parallel.
        let catalog = isolated_job(&session).catalog(false).unwrap();
        let diagnostic = isolated_job(&session).diagnostics(0, 2).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&diagnostic).unwrap()["total"],
            0
        );
        assert!(isolated_job(&session).diagnostics(0, 17).is_err());
        drop(catalog);
    }
    #[test]
    fn handles_belong_to_one_document_and_paths_and_aliases_share_a_snapshot() {
        let _serial = serial_test();
        let mut first = session();
        let mut other = session();
        let track = other.add_default_instrument_track("Other").unwrap();
        let result = query(&first, "auris", 1, 0, false).unwrap();
        let id = result["sounds"][0]["id"].as_str().unwrap();
        assert!(other.use_library_sound(track, id, &[]).is_err());
        first.new_project();
        let track = first.project().tracks[0].id;
        assert!(first.use_library_sound(track, id, &[]).is_err());
        let scratch = Scratch::new("sound-path-alias");
        let saved = first.save_as(&scratch.join("Alias.auris")).unwrap();
        let key = first.sound_library_job(&[]).key;
        let mut canonical = session();
        canonical
            .open(&saved.document.canonicalize().unwrap())
            .unwrap();
        assert_eq!(key, canonical.sound_library_job(&[]).key);
        let plugin_a = scratch.join("plugins").join("..").join("vendor");
        let plugin_b = scratch.join("vendor");
        let plugin_c = scratch.join("other");
        assert_eq!(
            first
                .sound_library_job(&[plugin_a.clone(), plugin_c.clone()])
                .key,
            first.sound_library_job(&[plugin_c, plugin_a.clone()]).key
        );
        assert_ne!(
            first.sound_library_job(&[plugin_a]).key,
            first.sound_library_job(&[plugin_b]).key
        );
        assert_ne!(key, first.sound_library_job(&[scratch.join("vendor")]).key);
    }

    #[test]
    fn a_sound_found_before_the_first_save_can_still_be_chosen_after_it() {
        // A workshop candidate searches, adds a track — its first edit, after which the host
        // saves a checkpoint — and only then chooses the sound it found.
        let _serial = serial_test();
        let scratch = Scratch::new("sound-scope-save");
        let mut session = session();
        let result = query(&session, "auris", 1, 0, false).unwrap();
        let id = result["sounds"][0]["id"].as_str().unwrap().to_owned();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.save_as(&scratch.join("First.auris")).unwrap();
        session.use_library_sound(track, &id, &[]).unwrap();

        // And again after the next Save As moves the same document once more.
        let later = query(&session, "auris", 1, 0, false).unwrap();
        let later = later["sounds"][0]["id"].as_str().unwrap().to_owned();
        session.save_as(&scratch.join("Second.auris")).unwrap();
        session.use_library_sound(track, &id, &[]).unwrap();
        session.use_library_sound(track, &later, &[]).unwrap();

        // Another document never inherits them, whether opened or started afresh.
        let other = self::session()
            .save_as(&scratch.join("Other.auris"))
            .unwrap()
            .document;
        session.open(&other).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        assert!(session.use_library_sound(track, &id, &[]).is_err());
        assert!(session.use_library_sound(track, &later, &[]).is_err());
        session.new_project();
        let track = session.project().tracks[0].id;
        assert!(session.use_library_sound(track, &later, &[]).is_err());
    }
    fn query(
        session: &Session,
        query: &str,
        limit: usize,
        offset: usize,
        refresh: bool,
    ) -> Result<serde_json::Value, String> {
        let text = isolated_job(session).run(
            SoundSearch {
                filter: SoundFilter::default(),
                name: query.into(),
                limit,
                offset,
                ..Default::default()
            },
            refresh,
        )?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
    #[test]
    fn bounded_search_selects_the_exact_sound_and_refresh_expires_old_ids() {
        let _serial = serial_test();
        let scratch = Scratch::new("sound-search");
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.save_as(&scratch.join("Search.auris")).unwrap();
        let before = session.project().clone();
        let first = query(&session, "AURIS", 1, 0, false).unwrap();
        assert_eq!(first["sounds"].as_array().unwrap().len(), 1);
        assert_eq!(first["next_offset"], 1);
        let second = query(&session, "auris", 1, 1, false).unwrap();
        assert_ne!(first["sounds"][0]["id"], second["sounds"][0]["id"]);
        assert_eq!(&before, session.project());
        // No words browses the whole catalogue a page at a time.
        let browse = query(&session, " ", 10, 0, false).unwrap();
        assert_eq!(browse["total"], browse["source_sound_count"]);
        assert_eq!(browse["sounds"].as_array().unwrap().len(), 10);
        assert!(
            query(&session, "auris", 51, 0, false)
                .unwrap_err()
                .contains("limit")
        );
        assert_eq!(
            query(&session, "no_such_sound_xyz", 10, 0, false).unwrap()["total"],
            0
        );
        let id = second["sounds"][0]["id"].as_str().unwrap();
        let key = session.sound_library_job(&[]).key;
        session.forget_history();
        pressure_catalog_cache();
        assert!(!catalog_is_cached(&key));
        session.use_library_sound(track, id, &[]).unwrap();
        // Selection resolves the lightweight issued handle; it must not rebuild the provider
        // catalog on this caller thread.
        assert!(!catalog_is_cached(&key));
        // "auris" finds the built-in instruments and the factory sounds alike; either is one
        // edit.
        assert!(matches!(
            session.undo(),
            Some(crate::Edit::ChangeInstrument | crate::Edit::ApplySoundPreset)
        ));
        assert_eq!(&before, session.project());
        query(&session, "auris", 1, 0, true).unwrap();
        assert!(
            session
                .use_library_sound(track, id, &[])
                .unwrap_err()
                .contains("expired")
        );
        assert_eq!(&before, session.project());
    }

    #[test]
    fn spectral_motion_preserves_direction_and_ignores_missing_release() {
        let mut note = [0.; NOTE_FEATURE_COUNT];
        note[0] = 2.;
        note[24] = 6.;
        let changes: Vec<_> = spectral_changes(&note).collect();
        assert_eq!(changes.len(), 24);
        assert_eq!(changes[0], 1.);
        assert_eq!(changes[12], 0.);
        note.swap(0, 24);
        assert_eq!(spectral_changes(&note).next(), Some(-1.));
    }

    #[test]
    fn tiny_spectral_variations_do_not_split_matching_envelopes() {
        let mut raw = vec![vec![0.; 6 * NOTE_FEATURE_COUNT]; 4];
        for i in [1, 3] {
            for note in raw[i].as_chunks_mut::<NOTE_FEATURE_COUNT>().0 {
                note[..72].fill(0.001);
            }
        }
        let mut characters = [TimbreCharacter::default(); 4];
        characters[2].attack = 0.9;
        characters[3].attack = 0.9;
        let rows = acoustic_coordinates(&raw, &characters, &[None, None, None, None]).unwrap();
        let groups = auris_dsp::timbre::group_scaled_timbres(rows, 2).unwrap();
        let labels = groups.clusters;
        assert_eq!(labels[0], labels[1]);
        assert_eq!(labels[2], labels[3]);
        assert_ne!(labels[0], labels[2]);
    }

    #[test]
    fn acoustic_neighbors_use_all_features_exclude_self_and_respect_limit() {
        let _serial = serial_test();
        let scratch = Scratch::new("sound-neighbors");
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.save_as(&scratch.join("Neighbors.auris")).unwrap();
        let job = isolated_job(&session);
        let key = job.key.clone();
        let catalog = job.catalog(false).unwrap();
        let indices = catalog
            .sounds
            .iter()
            .enumerate()
            .filter(|(_, s)| measurable(s))
            .take(3)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        assert_eq!(indices.len(), 3);
        let reference = catalog.sounds[indices[0]].id.clone();
        issue_sounds(&key, &catalog.generation, [&catalog.sounds[indices[0]]]).unwrap();
        assert!(
            isolated_job(&session)
                .run(
                    SoundSearch {
                        filter: SoundFilter::default(),
                        like: Some(catalog.sounds[indices[1]].id.clone()),
                        limit: 1,
                        ..Default::default()
                    },
                    false,
                )
                .unwrap_err()
                .contains("expired")
        );
        catalog.index.lock().unwrap().result = Some(Ok(Arc::new(AcousticIndex {
            characters: vec![TimbreCharacter::default(); 3],
            envelopes: vec![None; 3],
            sounds: indices.clone(),
            rows: vec![
                vec![0.0, 0.0, 0.0],
                vec![0.0, 0.0, 9.0],
                vec![1.0, 0.0, 0.0],
            ],
            raw_rows: Vec::new(),
            skipped: Vec::new(),
            limited: false,
        })));
        let response = job
            .run(
                SoundSearch {
                    filter: SoundFilter::default(),
                    like: Some(reference.clone()),
                    limit: 1,
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["sounds"].as_array().unwrap().len(), 1);
        assert_eq!(response["sounds"][0]["id"], catalog.sounds[indices[2]].id);
        assert_eq!(response["sounds"][0]["distance"], 1.0);
        assert_ne!(response["sounds"][0]["id"], reference);
        let neighbor = response["sounds"][0]["id"].as_str().unwrap();
        drop(catalog);
        pressure_catalog_cache();
        assert!(!catalog_is_cached(&key));
        session.use_library_sound(track, neighbor, &[]).unwrap();
        assert!(!catalog_is_cached(&key));
        query(&session, "auris", 1, 0, true).unwrap();
        assert!(session.use_library_sound(track, neighbor, &[]).is_err());
    }

    #[test]
    fn acoustic_probe_is_finite_read_only_and_cancellable() {
        let _serial = serial_test();
        let session = session();
        let before = session.project().clone();
        let job = isolated_job(&session);
        let source = job.sounds.iter().find(|s| measurable(s)).unwrap();
        let control = TimbreMapControl::default();
        let measured = measure_source(
            &source.source,
            None,
            &job.registry,
            job.sample_rate,
            &control,
        )
        .unwrap();
        assert!(!measured.features.is_empty() && measured.features.iter().all(|v| v.is_finite()));
        assert!(
            measured
                .envelope
                .is_some_and(|e| e.summary.attack_ms.is_finite())
        );
        control.cancel();
        assert!(
            measure_source(
                &source.source,
                None,
                &job.registry,
                job.sample_rate,
                &control
            )
            .unwrap_err()
            .contains("cancelled")
        );
        assert_eq!(&before, session.project());
    }

    #[test]
    fn character_search_builds_an_index_without_a_reference_and_issues_exact_ids() {
        let _serial = serial_test();
        let mut session = session();
        let before = session.project().clone();
        let job = isolated_job(&session);
        let catalog = job.catalog(false).unwrap();
        let request = SoundSearch {
            name: "auris".into(),
            targets: TimbreTargets {
                attack: Some(1.),
                sustain: Some(0.1),
                ..Default::default()
            },
            limit: 3,
            ..Default::default()
        };
        let first: serde_json::Value =
            serde_json::from_str(&job.run(request.clone(), false).unwrap()).unwrap();
        assert_eq!(first["status"], "indexing");
        wait_for_index(&catalog);
        let result: serde_json::Value =
            serde_json::from_str(&isolated_job(&session).run(request, false).unwrap()).unwrap();
        assert_eq!(result["status"], "ready");
        let sounds = result["sounds"].as_array().unwrap();
        assert!(!sounds.is_empty());
        assert!(
            sounds
                .iter()
                .all(|s| s["axes"]["brightness"].as_f64().is_some())
        );
        assert!(sounds.iter().all(|s| {
            s["envelope"]["by_pitch"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
        }));
        // The same index answers ranges on the measured envelope alone, slowest attack first.
        let swell: serde_json::Value = serde_json::from_str(
            &isolated_job(&session)
                .run(
                    SoundSearch {
                        envelope: Box::new(crate::EnvelopeTargets {
                            attack_ms: Some(crate::Bounds {
                                min: Some(150.),
                                max: None,
                            }),
                            ..Default::default()
                        }),
                        limit: 50,
                        filter: SoundFilter {
                            source: Some(SoundSource::Builtin),
                            library: None,
                        },
                        ..Default::default()
                    },
                    false,
                )
                .unwrap(),
        )
        .unwrap();
        let attacks: Vec<f64> = swell["sounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["envelope"]["attack_ms"].as_f64().unwrap())
            .collect();
        assert!(attacks.len() > 2, "{swell}");
        let first_short = attacks
            .iter()
            .position(|a| *a < 150.)
            .unwrap_or(attacks.len());
        assert!(
            attacks[..first_short].iter().all(|a| *a >= 150.),
            "{attacks:?}"
        );
        assert!(
            attacks[first_short..].windows(2).all(|w| w[0] >= w[1]),
            "{attacks:?}"
        );
        assert_eq!(session.project(), &before);
        let id = sounds[0]["id"].as_str().unwrap().to_owned();
        let reference_request = SoundSearch {
            like: Some(id.clone()),
            targets: TimbreTargets {
                brightness: Some(0.2),
                ..Default::default()
            },
            limit: 2,
            ..Default::default()
        };
        let reference_result: serde_json::Value = serde_json::from_str(
            &isolated_job(&session)
                .run(reference_request.clone(), false)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reference_result["status"], "ready");
        assert!(
            reference_result["reference_axes"]["brightness"]
                .as_f64()
                .is_some()
        );
        assert!(
            reference_result["sounds"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["id"] != id)
        );
        let track = session.add_default_instrument_track("Impression").unwrap();
        session.use_library_sound(track, &id, &[]).unwrap();
        drop(catalog);
        query(&session, "auris", 1, 0, true).unwrap();
        assert!(
            isolated_job(&session)
                .run(reference_request, false)
                .unwrap_err()
                .contains("expired")
        );
    }

    #[test]
    fn registered_clap_is_searchable_after_import_and_selectable_in_another_session() {
        use auris_clap::testkit::{TONE_ID, fixture_library, instrument_library};
        let _serial = serial_test();
        let scratch = Scratch::new("registered-clap");
        let file = scratch.join("tone.so");
        let effect = scratch.join("effect.clap");
        let request = SoundSearch {
            filter: SoundFilter {
                source: Some(SoundSource::Clap),
                library: None,
            },
            limit: 10,
            ..Default::default()
        };
        let search = |job: SoundLibraryJob| {
            serde_json::from_str::<serde_json::Value>(&job.run(request.clone(), false).unwrap())
                .unwrap()
        };
        for portable in [true, false] {
            let mut song = session();
            let track = song.add_default_instrument_track("Imported").unwrap();
            assert_eq!(search(song.portable_sound_library_job())["total"], 0);
            song.hosted
                .insert_library(file.clone(), instrument_library());
            song.hosted
                .insert_library(effect.clone(), fixture_library());
            if portable {
                song.register_clap_library(&file, || Ok(())).unwrap();
                song.register_clap_library(&effect, || Ok(())).unwrap();
            } else {
                song.hosted.load_bundled(&[file.clone(), effect.clone()]);
            }
            let job = if portable {
                song.portable_sound_library_job()
            } else {
                isolated_job(&song)
            };
            let result = search(job);
            assert_eq!(result["total"], 1);
            let sound = &result["sounds"][0];
            assert_eq!(sound["library"], 0);
            assert_eq!(result["libraries"][0]["source"], "clap");
            let id = sound["id"].as_str().unwrap();
            if portable {
                assert!(song.portable_sound_label(id).is_ok());
            }
            assert!(!result.to_string().contains("tone.so"));
            song.use_library_sound(track, id, &[]).unwrap();
            assert_eq!(
                song.project
                    .track(track)
                    .unwrap()
                    .kind
                    .as_instrument()
                    .unwrap()
                    .instrument_id,
                format!("clap:{TONE_ID}")
            );
        }
    }

    #[test]
    fn background_index_finishes_and_reuses_measured_neighbors() {
        let _serial = serial_test();
        let scratch = Scratch::new("sound-index-background");
        let mut session = session();
        session.save_as(&scratch.join("Background.auris")).unwrap();
        let job = isolated_job(&session);
        let catalog = job.catalog(false).unwrap();
        let reference = catalog.sounds.iter().find(|s| measurable(s)).unwrap();
        issue_sounds(&job.key, &catalog.generation, [reference]).unwrap();
        let reference = reference.id.clone();
        let request = SoundSearch {
            filter: SoundFilter::default(),
            like: Some(reference),
            limit: 2,
            ..Default::default()
        };
        let first: serde_json::Value =
            serde_json::from_str(&job.run(request.clone(), false).unwrap()).unwrap();
        assert_eq!(first["status"], "indexing");
        wait_for_index(&catalog);
        // Other sessions may fill the process cache while this caller waits. The live catalog is
        // leased by `catalog`; cache pressure must not replace its opaque IDs underneath the
        // promised same-ID retry.
        pressure_catalog_cache();
        let result = isolated_job(&session).run(request.clone(), false).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["status"], "ready");
        assert_eq!(parsed["sounds"].as_array().unwrap().len(), 2);
        assert_eq!(result, isolated_job(&session).run(request, false).unwrap());
        let before = session.project().clone();
        let request = SoundSearch {
            targets: crate::TimbreTargets {
                attack: Some(0.3),
                sustain: Some(0.8),
                ..Default::default()
            },
            limit: 2,
            filter: SoundFilter {
                source: Some(SoundSource::Builtin),
                library: None,
            },
            ..Default::default()
        };
        let result: serde_json::Value =
            serde_json::from_str(&isolated_job(&session).run(request, false).unwrap()).unwrap();
        assert_eq!(result["status"], "ready", "must reuse the similarity index");
        assert_eq!(result["targets"]["sustain"], 0.8);
        let sounds = result["sounds"].as_array().unwrap();
        assert_eq!(sounds.len(), 2);
        assert!(sounds[0]["distance"].as_f64().unwrap() <= sounds[1]["distance"].as_f64().unwrap());
        assert!(sounds[0]["axes"]["attack"].as_f64().is_some());
        assert_eq!(session.project(), &before);
        let id = sounds[0]["id"].as_str().unwrap();
        let track = session
            .add_default_instrument_track("Character search result")
            .unwrap();
        session.use_library_sound(track, id, &[]).unwrap();
    }

    #[test]
    fn audio_query_ranks_measured_sounds_from_workspace_and_rejects_invalid_combinations() {
        let _serial = serial_test();
        let scratch = Scratch::new("sound-audio-query");
        let mut session = session();
        session.save_as(&scratch.join("AudioQuery.auris")).unwrap();

        let workspace_wav = session.resolve_workspace_path("samples/query.wav").unwrap();
        std::fs::create_dir_all(workspace_wav.parent().unwrap()).unwrap();
        let rate = 44_100.0;
        let frames = (rate * 1.2) as usize;
        let mut buffer = auris_core::AudioBuffer::stereo(frames, rate);
        for i in 0..frames {
            let t = i as f64 / rate;
            let hz = if t < 0.55 { 440.0 } else { 523.25 };
            let local_t = if t < 0.55 { t } else { t - 0.55 };
            let env = (local_t / 0.015).min(1.0) * (-local_t / 0.35).exp();
            let sample = (0.4 * (std::f64::consts::TAU * hz * local_t).sin() * env) as f32;
            buffer.channel_mut(0)[i] = sample;
            buffer.channel_mut(1)[i] = sample;
        }
        auris_io::write_wav(
            &workspace_wav,
            &buffer,
            &auris_io::WavExportSettings::default(),
        )
        .unwrap();

        // `like` and `audio` cannot be combined.
        let both_err = isolated_job(&session)
            .run(
                SoundSearch {
                    like: Some("s:fake".into()),
                    audio: Some("samples/query.wav".into()),
                    ..Default::default()
                },
                false,
            )
            .unwrap_err();
        assert!(both_err.contains("not both"), "{both_err}");

        // Escaping the workspace or naming a missing file fails immediately.
        assert!(
            isolated_job(&session)
                .run(
                    SoundSearch {
                        audio: Some("../escape.wav".into()),
                        ..Default::default()
                    },
                    false,
                )
                .is_err()
        );
        assert!(
            isolated_job(&session)
                .run(
                    SoundSearch {
                        audio: Some("samples/missing.wav".into()),
                        ..Default::default()
                    },
                    false,
                )
                .is_err()
        );

        let job = isolated_job(&session);
        let catalog = job.catalog(false).unwrap();
        let request = SoundSearch {
            audio: Some("samples/query.wav".into()),
            limit: 5,
            ..Default::default()
        };
        let first: serde_json::Value =
            serde_json::from_str(&job.run(request.clone(), false).unwrap()).unwrap();
        assert_eq!(first["status"], "indexing");
        assert!(first["query_audio"]["notes_measured"].as_u64().unwrap() >= 1);

        wait_for_index(&catalog);

        let ready: serde_json::Value =
            serde_json::from_str(&isolated_job(&session).run(request, false).unwrap()).unwrap();
        assert_eq!(ready["status"], "ready");
        assert_eq!(ready["query_audio"]["label"], "query.wav");
        let sounds = ready["sounds"].as_array().unwrap();
        assert_eq!(sounds.len(), 5);
        assert!(
            sounds
                .windows(2)
                .all(|w| w[0]["distance"].as_f64().unwrap() <= w[1]["distance"].as_f64().unwrap())
        );

        // Absolute local file paths work as well, and returned IDs are adoptable.
        let abs_ready: serde_json::Value = serde_json::from_str(
            &isolated_job(&session)
                .run(
                    SoundSearch {
                        audio: Some(workspace_wav.to_string_lossy().into_owned()),
                        limit: 3,
                        ..Default::default()
                    },
                    false,
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(abs_ready["status"], "ready");
        assert_eq!(abs_ready["sounds"][0]["id"], sounds[0]["id"]);
        let track = session
            .add_default_instrument_track("Audio query match")
            .unwrap();
        session
            .use_library_sound(track, sounds[0]["id"].as_str().unwrap(), &[])
            .unwrap();
    }
}
