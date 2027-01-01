//! Read-only drum kit audition, acoustic indexing, 3-D mapping and explicit adoption.
//!
//! Drum kits cannot be compared on a single melodic pitch, so they are excluded from the melodic
//! [`TimbreMap`](super::TimbreMap). This module probes each kit across the six canonical drum
//! roles — kick, snare, closed hat, open hat, crash and tom — using its authored drum map when
//! one exists and General MIDI keys otherwise, extracts gain-independent spectral and envelope
//! features via [`auris_dsp::drum_analysis`] and [`auris_dsp::timbre`], and places every audible
//! kit on three fixed acoustic axes: brightness, low-end weight and decay length.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::plugin::{Instrument, NoteEvent, PrepareContext, ProcessContext};
use auris_core::project::DrumRole;
use auris_core::{AudioBuffer, PluginRegistry, SoundFontId, TrackId};
use auris_dsp::drum_analysis::{AcousticCharacter, DrumAcoustics, analyze_drum_audio};
use auris_dsp::timbre::{MAX_GROUPED_TIMBRES, TimbreGroups, timbre_features};
use serde::{Deserialize, Serialize};

use super::sound_search::DrumCatalogEntry;
use super::timbre::{TimbreMapControl, TimbreSound, TimbreSource, level_match};
use super::{Session, SoundLibraryJob};
use crate::SessionError;

const BLOCK: usize = 512;
const PROBE_HOLD_SECONDS: f64 = 0.6;
const PROBE_SECONDS: f64 = 1.0;
const PROBE_VELOCITY: f32 = 0.85;
const PREVIEW_BEAT_BPM: f64 = 120.0;
const DRUM_MEASUREMENT_CACHE: &str = "drum_measurements";
const DRUM_MEASUREMENT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct CachedDrumKit {
    character: DrumKitCharacter,
    measured_roles: Vec<DrumRole>,
    /// `None` encodes `f64::NAN` for silent roles because JSON has no NaN representation.
    features: Vec<Option<f64>>,
}

fn drum_measurement_key(
    source: &TimbreSource,
    font_paths: &[(SoundFontId, PathBuf)],
    sample_rate: f64,
) -> Option<String> {
    let TimbreSource::Font(preset) = source else {
        return None;
    };
    let (_, path) = font_paths.iter().find(|(id, _)| *id == preset.font)?;
    Some(format!(
        "v{DRUM_MEASUREMENT_VERSION}|{}|font|{}|{}|{}",
        sample_rate.to_bits(),
        super::sound_search::stamp(path),
        preset.bank,
        preset.patch
    ))
}

/// Default General MIDI percussion keys for each canonical role.
const GM_ROLE_NOTES: [(DrumRole, u8); 6] = [
    (DrumRole::Kick, 36),
    (DrumRole::Snare, 38),
    (DrumRole::ClosedHat, 42),
    (DrumRole::OpenHat, 46),
    (DrumRole::Crash, 49),
    (DrumRole::Tom, 47),
];

/// Fixed-scale acoustic descriptors of a drum kit, each in `0..=1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrumKitCharacter {
    /// Mean log spectral centroid across audible roles, mapped from 150 Hz (0) to 6 kHz (1).
    pub brightness: f64,
    /// Low-end punch and body: blends the kick's sub/low ratio with overall low-band energy.
    pub weight: f64,
    /// Mean log energy duration across audible roles, mapped from 50 ms (0) to 800 ms (1).
    pub decay: f64,
    /// Mean spectral flatness across audible roles; 0 is tonal, 1 is broad noise.
    pub noise: f64,
}

/// Fixed 3-D coordinates of a drum kit on the map, each in `-1..=1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrumKitAxes {
    /// Dark/warm (`-1`) to bright/crisp (`+1`).
    pub brightness: f64,
    /// Light/thin (`-1`) to heavy/deep (`+1`).
    pub weight: f64,
    /// Tight/dry (`-1`) to long/boomy (`+1`).
    pub decay: f64,
}

impl DrumKitAxes {
    /// Converts `0..=1` kit descriptors into `-1..=1` plot coordinates.
    pub fn from_character(character: DrumKitCharacter) -> Self {
        Self {
            brightness: (character.brightness * 2.0 - 1.0).clamp(-1.0, 1.0),
            weight: (character.weight * 2.0 - 1.0).clamp(-1.0, 1.0),
            decay: (character.decay * 2.0 - 1.0).clamp(-1.0, 1.0),
        }
    }

    /// The map's `[x, y, z]` coordinates: brightness, weight and decay.
    pub fn position(self) -> [f64; 3] {
        [self.brightness, self.weight, self.decay]
    }
}

/// Optional target values on the drum kit descriptors, each `0..=1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrumTargets {
    /// Desired brightness, 0 (dark) to 1 (bright/crisp).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub brightness: Option<f64>,
    /// Desired low-end weight, 0 (light/tight) to 1 (heavy/boomy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub weight: Option<f64>,
    /// Desired decay length, 0 (short/dry) to 1 (long/resonant).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub decay: Option<f64>,
    /// Desired noisiness, 0 (tonal/pitched) to 1 (noisy/snappy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub noise: Option<f64>,
}

impl DrumTargets {
    /// Whether no axis target was specified.
    pub fn is_empty(&self) -> bool {
        self.brightness.is_none()
            && self.weight.is_none()
            && self.decay.is_none()
            && self.noise.is_none()
    }

    /// Root-mean-square mismatch against `character` across the specified targets.
    pub fn distance(&self, character: DrumKitCharacter) -> f64 {
        let mut sum = 0.0;
        let mut count = 0usize;
        for (target, value) in [
            (self.brightness, character.brightness),
            (self.weight, character.weight),
            (self.decay, character.decay),
            (self.noise, character.noise),
        ] {
            if let Some(target) = target {
                sum += (target.clamp(0.0, 1.0) - value).powi(2);
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            (sum / count as f64).sqrt()
        }
    }
}

/// One measured drum kit on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct DrumKitPoint {
    /// Exact sound catalog identifier (`sound:...`) accepted by `set_instrument` and `setup_tracks`.
    pub id: String,
    /// Display name and exact library source.
    pub sound: TimbreSound,
    /// Library name for presentation and filtering.
    pub library: String,
    /// Searchable tags from the catalog.
    pub tags: String,
    /// Origin kind: `"builtin"`, `"soundfont"`, `"user"` or `"factory"`.
    pub source_kind: &'static str,
    /// Fixed-scale acoustic descriptors in `0..=1`.
    pub character: DrumKitCharacter,
    /// Fixed 3-D plot coordinates in `-1..=1`.
    pub axes: DrumKitAxes,
    /// Roles that produced audible sound during probing.
    pub measured_roles: Vec<DrumRole>,
    /// MIDI keys used to probe and audition each canonical role.
    pub role_notes: Vec<(DrumRole, u8)>,
}

/// One acoustic cluster of drum kits.
#[derive(Clone, Debug, PartialEq)]
pub struct DrumKitCluster {
    /// Zero-based cluster label shared with [`DrumKitMap::clusters`].
    pub id: usize,
    /// Number of mapped kits in this cluster.
    pub kit_count: usize,
    /// Index of the kit closest to the cluster centroid.
    pub representative: usize,
    /// Up to eight kit names ordered by distance to the centroid.
    pub examples: Vec<String>,
}

/// What a drum map audition plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrumPreviewKind {
    /// A short demo groove showcasing kick, snare, hats, tom and crash.
    Beat,
    /// A single hit on one canonical drum role.
    Role(DrumRole),
}

/// Immutable drum-library snapshot. Move to a background thread before calling [`Self::run`].
pub struct DrumMapJob {
    library: SoundLibraryJob,
    refresh: bool,
}

/// Query parameters for searching and ranking drum kits acoustically.
#[derive(Clone, Debug, Default)]
pub struct DrumSearchQuery<'a> {
    /// Words that must all occur in the kit name, library or tags.
    pub name: Option<&'a str>,
    /// Catalog `sound:...` ID of a reference drum kit for nearest-neighbor ranking.
    pub like: Option<&'a str>,
    /// Optional 0..1 targets on brightness, weight, decay and noise.
    pub targets: DrumTargets,
    /// Optional sound origin filter.
    pub source: Option<super::SoundSource>,
    /// Optional case-insensitive library substring filter.
    pub library: Option<&'a str>,
    /// Maximum results (clamped to 1..=50).
    pub limit: usize,
    /// Whether to refresh the shared sound catalog before measuring.
    pub refresh: bool,
}

/// Reusable acoustic index of every measurable drum kit in the library.
pub struct DrumKitMap {
    points: Vec<DrumKitPoint>,
    /// Kits that could not be measured, each with a short reason.
    pub skipped: Vec<String>,
    /// Whether measurable kits were truncated to stay within clustering bounds.
    pub limited: bool,
    groups: TimbreGroups,
    summaries: Vec<DrumKitCluster>,
    sample_rate: f64,
    registry: Arc<PluginRegistry>,
}

/// A background audition render for one mapped drum kit.
pub struct DrumPreviewJob {
    registry: Arc<PluginRegistry>,
    sound: TimbreSound,
    role_notes: Vec<(DrumRole, u8)>,
    kind: DrumPreviewKind,
    sample_rate: f64,
}

impl Session {
    /// Captures a background scan of every drum kit in the library (built-in drum machines,
    /// loaded SoundFont bank-128 kits, and saved drum patches).
    pub fn drum_map_job(&self, plugin_paths: &[std::path::PathBuf]) -> DrumMapJob {
        DrumMapJob {
            library: self.sound_library_job(plugin_paths),
            refresh: false,
        }
    }

    /// Identifies the active document's drum catalog for caching a frontend's drum map.
    pub fn drum_map_scope(&self, plugin_paths: &[std::path::PathBuf]) -> String {
        self.sound_library_scope(plugin_paths)
    }

    /// Prepares an independent output audition of a mapped drum kit — either a short demo beat
    /// or one individual drum role.
    pub fn drum_preview_job(
        &self,
        map: &DrumKitMap,
        index: usize,
        kind: DrumPreviewKind,
    ) -> Result<DrumPreviewJob, SessionError> {
        if self.is_recording() {
            return Err(SessionError::RecordingInProgress);
        }
        if map.sample_rate != self.sample_rate() {
            return Err(failure("the audio rate changed; rescan the drum library"));
        }
        let point = map
            .points
            .get(index)
            .ok_or_else(|| failure("unknown mapped drum kit"))?;
        Ok(DrumPreviewJob {
            registry: Arc::clone(&map.registry),
            sound: point.sound.clone(),
            role_notes: point.role_notes.clone(),
            kind,
            sample_rate: map.sample_rate,
        })
    }

    /// Adopts a mapped drum kit on a drum track and updates its drum map in one flow.
    pub fn use_drum_kit_sound(
        &mut self,
        track: TrackId,
        sound: &TimbreSound,
    ) -> Result<(), SessionError> {
        if !self
            .project
            .track(track)
            .is_some_and(|entry| entry.kind.is_drum())
        {
            return Err(failure("choose a drum track"));
        }
        self.use_timbre_sound(track, sound)?;
        self.adopt_source_drum_map(track)?;
        Ok(())
    }

    /// Searches and ranks drum kits acoustically for agent and MCP clients.
    pub fn search_drum_kits(
        &self,
        query: DrumSearchQuery<'_>,
        plugin_paths: &[std::path::PathBuf],
    ) -> Result<String, String> {
        let limit = query.limit.clamp(1, 50);
        if query.like.is_some() && !query.targets.is_empty() {
            return Err("like cannot be combined with targets".into());
        }
        let mut job = self.drum_map_job(plugin_paths);
        if query.refresh {
            job = job.refreshed();
        }
        let control = TimbreMapControl::default();
        let map = job.run(&control).map_err(|e| e.to_string())?;
        let points = map.points();
        let ranked: Vec<(usize, Option<f64>)> = match query.like {
            Some(id) => {
                let index = map
                    .find_by_id(id)
                    .ok_or("like names no measured drum kit; copy id from a search_drums result")?;
                map.nearest(index, points.len())
                    .into_iter()
                    .map(|(i, d)| (i, Some(d)))
                    .collect()
            }
            None if !query.targets.is_empty() => map
                .search_character(&query.targets)
                .into_iter()
                .map(|(i, d)| (i, Some(d)))
                .collect(),
            None => (0..points.len()).map(|i| (i, None)).collect(),
        };
        let words: Vec<String> = query
            .name
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let library_filter = query.library.map(str::to_lowercase);
        let source_filter = query.source.map(|s| match s {
            super::SoundSource::Builtin => "builtin",
            super::SoundSource::Soundfont => "soundfont",
            super::SoundSource::Clap => "clap",
            super::SoundSource::Vst3 => "vst3",
            super::SoundSource::User => "user",
            super::SoundSource::Factory => "factory",
        });
        let matching: Vec<(usize, Option<f64>)> = ranked
            .into_iter()
            .filter(|&(index, _)| {
                let point = &points[index];
                if let Some(expected) = source_filter
                    && point.source_kind != expected
                {
                    return false;
                }
                if let Some(lib) = &library_filter
                    && !point.library.to_lowercase().contains(lib)
                {
                    return false;
                }
                if !words.is_empty() {
                    let haystack = format!("{} {} {}", point.sound.name, point.library, point.tags)
                        .to_lowercase();
                    if !words.iter().all(|word| haystack.contains(word.as_str())) {
                        return false;
                    }
                }
                true
            })
            .collect();
        let summaries = map.cluster_summaries();
        let round = |v: f64| (v * 100.0).round() / 100.0;
        let results: Vec<_> = matching
            .iter()
            .take(limit)
            .map(|&(index, distance)| {
                let point = &points[index];
                let group = map.clusters()[index];
                let group_name = summaries
                    .iter()
                    .find(|s| s.id == group)
                    .and_then(|s| points.get(s.representative))
                    .map(|rep| rep.sound.name.as_str())
                    .unwrap_or("");
                let similar: Vec<_> = map
                    .nearest(index, 2)
                    .into_iter()
                    .map(|(other, _)| points[other].sound.name.clone())
                    .collect();
                let mut item = serde_json::json!({
                    "id": point.id,
                    "name": point.sound.name,
                    "library": point.library,
                    "source": point.source_kind,
                    "axes": {
                        "brightness": round(point.character.brightness),
                        "weight": round(point.character.weight),
                        "decay": round(point.character.decay),
                        "noise": round(point.character.noise),
                    },
                    "group": group_name,
                    "similar": similar,
                    "measured_roles": point.measured_roles,
                });
                if let Some(distance) = distance {
                    item["distance"] = serde_json::json!(round(distance));
                }
                item
            })
            .collect();
        Ok(serde_json::json!({
            "status": "ok",
            "total": matching.len(),
            "results": results,
            "skipped": map.skipped.len(),
        })
        .to_string())
    }
}

impl DrumMapJob {
    /// Skips third-party plugin discovery; useful in tests that must not spawn workers.
    pub fn without_plugins(self) -> Self {
        Self {
            library: self.library.without_plugins(),
            ..self
        }
    }

    /// Refreshes the shared catalog before measuring drum kits.
    pub fn refreshed(self) -> Self {
        Self {
            refresh: true,
            ..self
        }
    }

    /// Lists and measures every drum kit, then builds standardized clusters and 3-D coordinates.
    pub fn run(self, control: &TimbreMapControl) -> Result<DrumKitMap, SessionError> {
        let catalog = self
            .library
            .drum_catalog(control, self.refresh)
            .map_err(|e| control.check().err().unwrap_or_else(|| failure(e)))?;
        let entries = catalog.entries;
        let registry = catalog.registry;
        let sample_rate = catalog.sample_rate;
        let font_paths = catalog.font_paths;
        control.check()?;
        let limited = entries.len() > MAX_GROUPED_TIMBRES;
        let entries: Vec<_> = entries.into_iter().take(MAX_GROUPED_TIMBRES).collect();
        let total = entries.len();
        control.report(0, total);
        type DrumMeasurementOutcome = Result<Option<(DrumKitPoint, Vec<f64>)>, String>;
        let results: Vec<Mutex<Option<DrumMeasurementOutcome>>> =
            (0..total).map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);
        let workers = super::sound_search::in_process_measuring_threads()
            .min(total)
            .max(1);
        let refresh = self.refresh;
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let slot = next.fetch_add(1, Ordering::Relaxed);
                        if slot >= total || control.check().is_err() {
                            break;
                        }
                        let entry = &entries[slot];
                        let key = drum_measurement_key(&entry.source, &font_paths, sample_rate);
                        let outcome = measure_drum_kit_cached(
                            entry,
                            key.as_deref(),
                            refresh,
                            &registry,
                            sample_rate,
                            control,
                        );
                        if let Ok(mut cell) = results[slot].lock() {
                            *cell = Some(outcome);
                        }
                        let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                        control.report(done, total);
                    }
                });
            }
        });
        control.check()?;
        let mut points = Vec::new();
        let mut rows = Vec::new();
        let mut skipped = Vec::new();
        for (entry, cell) in entries.iter().zip(results) {
            let outcome = cell
                .into_inner()
                .ok()
                .flatten()
                .unwrap_or_else(|| Err("not measured".into()));
            match outcome {
                Ok(Some((point, row))) => {
                    points.push(point);
                    rows.push(row);
                }
                Ok(None) => skipped.push(format!("{}: silent across probed roles", entry.name)),
                Err(error) => {
                    control.check()?;
                    skipped.push(format!("{}: {error}", entry.name));
                }
            }
        }
        if points.is_empty() {
            return Err(failure("no drum kit could be measured"));
        }
        let groups = crate::probe_groups::group(rows, &kit_weights()).map_err(failure)?;
        let summaries = build_cluster_summaries(&points, &groups);
        Ok(DrumKitMap {
            points,
            skipped,
            limited,
            groups,
            summaries,
            sample_rate,
            registry,
        })
    }
}

impl DrumKitMap {
    /// Measured drum kits in the same order as coordinates and clusters.
    pub fn points(&self) -> &[DrumKitPoint] {
        &self.points
    }

    /// Fixed 3-D coordinates (`-1..=1`): brightness, weight and decay.
    pub fn positions(&self) -> Vec<[f64; 3]> {
        self.points.iter().map(|p| p.axes.position()).collect()
    }

    /// Zero-based acoustic cluster label for each mapped kit.
    pub fn clusters(&self) -> &[usize] {
        &self.groups.clusters
    }

    /// Populated acoustic clusters with representatives and example names.
    pub fn cluster_summaries(&self) -> &[DrumKitCluster] {
        &self.summaries
    }

    /// Finds a mapped kit by its catalog `sound:...` ID.
    pub fn find_by_id(&self, id: &str) -> Option<usize> {
        self.points.iter().position(|point| point.id == id)
    }

    /// Up to `limit` other kits ordered by Euclidean distance in full standardized feature space.
    pub fn nearest(&self, index: usize, limit: usize) -> Vec<(usize, f64)> {
        let Some(query) = self.groups.standardized.get(index) else {
            return Vec::new();
        };
        let mut neighbors: Vec<_> = self
            .groups
            .standardized
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(i, row)| {
                let dist = row
                    .iter()
                    .zip(query)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f64>()
                    .sqrt();
                (i, dist)
            })
            .collect();
        neighbors.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        neighbors.truncate(limit);
        neighbors
    }

    /// Ranks all mapped kits by distance to `targets`, ascending.
    pub fn search_character(&self, targets: &DrumTargets) -> Vec<(usize, f64)> {
        let mut ranked: Vec<_> = self
            .points
            .iter()
            .enumerate()
            .map(|(i, point)| (i, targets.distance(point.character)))
            .collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        ranked
    }
}

impl DrumPreviewJob {
    /// Renders either a short demo beat or one role hit and matches audition loudness.
    pub fn run(self, control: &TimbreMapControl) -> Result<Arc<AudioBuffer>, SessionError> {
        control.check()?;
        let prepare = PrepareContext::new(self.sample_rate, BLOCK, 2);
        let mut instrument = super::sound_search::in_process_instrument(
            &self.sound.source,
            &self.registry,
            &prepare,
        )
        .map_err(failure)?;
        let mut audio = match self.kind {
            DrumPreviewKind::Beat => render_demo_beat(
                instrument.as_mut(),
                self.sample_rate,
                &self.role_notes,
                control,
            )?,
            DrumPreviewKind::Role(role) => {
                let note = role_note_for(&self.role_notes, role);
                render_single_hit(
                    instrument.as_mut(),
                    self.sample_rate,
                    note,
                    PROBE_VELOCITY,
                    control,
                )?
            }
        };
        audio.sanitize();
        if audio.peak() <= 1e-8 {
            return Err(failure("the selected drum kit produced silence"));
        }
        level_match(&mut audio);
        Ok(Arc::new(audio))
    }
}

fn role_notes_for_source(source: &TimbreSource) -> Vec<(DrumRole, u8)> {
    let authored = match source {
        TimbreSource::Builtin(id) | TimbreSource::BuiltinChoice { id, .. } => {
            auris_synth::authored_drum_map(id)
        }
        TimbreSource::Patch { sound, .. } => auris_synth::authored_drum_map(&sound.instrument_id),
        _ => None,
    };
    GM_ROLE_NOTES
        .into_iter()
        .map(|(role, default_note)| {
            let note = authored
                .as_ref()
                .and_then(|map| map.voices.get(&role).copied())
                .unwrap_or(default_note);
            (role, note)
        })
        .collect()
}

fn role_note_for(role_notes: &[(DrumRole, u8)], role: DrumRole) -> u8 {
    role_notes
        .iter()
        .find(|(r, _)| *r == role)
        .map(|(_, note)| *note)
        .unwrap_or_else(|| {
            GM_ROLE_NOTES
                .iter()
                .find(|(r, _)| *r == role)
                .map_or(36, |(_, note)| *note)
        })
}

// Give the kick and snare more influence than any single cymbal. The twelve
// attack coefficients share a budget rather than outvoting temporal cues.
fn kit_weights() -> Vec<(f64, f64)> {
    let mut weights = Vec::new();
    for share in [0.26, 0.26, 0.13, 0.11, 0.10, 0.14] {
        weights.extend([(share * 0.30 / 12., 0.6); 12]);
        for (w, floor) in [
            (0.09, 0.04),
            (0.09, 0.04),
            (0.10, 0.12),
            (0.08, 0.005),
            (0.08, 0.1),
            (0.12, 0.12),
            (0.08, 0.04),
            (0.04, 0.04),
            (0.02, 0.25),
        ] {
            weights.push((share * w, floor));
        }
    }
    weights
}

fn measure_drum_kit_cached(
    entry: &DrumCatalogEntry,
    key: Option<&str>,
    refresh: bool,
    registry: &PluginRegistry,
    sample_rate: f64,
    control: &TimbreMapControl,
) -> Result<Option<(DrumKitPoint, Vec<f64>)>, String> {
    if !refresh
        && let Some(cached) = key.and_then(|k| {
            super::disk_cache::read::<Option<CachedDrumKit>>(DRUM_MEASUREMENT_CACHE, k)
        })
    {
        return Ok(cached.map(|kit| {
            let role_notes = role_notes_for_source(&entry.source);
            let axes = DrumKitAxes::from_character(kit.character);
            let point = DrumKitPoint {
                id: entry.id.clone(),
                sound: TimbreSound {
                    name: entry.name.clone(),
                    source: entry.source.clone(),
                },
                library: entry.library.clone(),
                tags: entry.tags.clone(),
                source_kind: entry.source_kind,
                character: kit.character,
                axes,
                measured_roles: kit.measured_roles,
                role_notes,
            };
            let features = kit
                .features
                .into_iter()
                .map(|v| v.unwrap_or(f64::NAN))
                .collect();
            (point, features)
        }));
    }
    let measured = measure_drum_kit(entry, registry, sample_rate, control)?;
    if let Some(k) = key {
        let payload = measured.as_ref().map(|(point, features)| CachedDrumKit {
            character: point.character,
            measured_roles: point.measured_roles.clone(),
            features: features
                .iter()
                .map(|&v| v.is_finite().then_some(v))
                .collect(),
        });
        super::disk_cache::write(DRUM_MEASUREMENT_CACHE, k, &payload);
    }
    Ok(measured)
}

fn measure_drum_kit(
    entry: &DrumCatalogEntry,
    registry: &PluginRegistry,
    sample_rate: f64,
    control: &TimbreMapControl,
) -> Result<Option<(DrumKitPoint, Vec<f64>)>, String> {
    let prepare = PrepareContext::new(sample_rate, BLOCK, 2);
    let role_notes = role_notes_for_source(&entry.source);
    let mut measured_roles = Vec::new();
    let mut acoustics_by_role: Vec<(DrumRole, DrumAcoustics)> = Vec::new();
    let mut features = Vec::new();

    for &(role, note) in &role_notes {
        control.check().map_err(|e| e.to_string())?;
        let mut instrument =
            super::sound_search::in_process_instrument(&entry.source, registry, &prepare)?;
        let audio = render_single_hit(
            instrument.as_mut(),
            sample_rate,
            note,
            PROBE_VELOCITY,
            control,
        )
        .map_err(|e| e.to_string())?;
        let acoustics = analyze_drum_audio(&audio).map_err(str::to_owned)?;
        if acoustics.character == AcousticCharacter::Silent {
            features.extend([f64::NAN; 20]);
            features.push(0.);
            continue;
        }
        let timbre = timbre_features(&audio, PROBE_HOLD_SECONDS)
            .map_err(str::to_owned)?
            .ok_or("missing drum timbre")?;
        features.extend(timbre[..24].iter().step_by(2).copied());
        features.extend([
            acoustics.spectrum.low,
            acoustics.spectrum.high,
            acoustics.attack.centroid_hz.ln_1p(),
            acoustics.attack.flatness,
            acoustics.pitch_fall_semitones.clamp(-24.0, 24.0) / 24.0,
            (acoustics.energy_duration_seconds * 100.).ln_1p(),
            acoustics.sustained_energy,
            acoustics.attack.high - acoustics.body.high,
            1.,
        ]);
        measured_roles.push(role);
        acoustics_by_role.push((role, acoustics));
    }

    if measured_roles.is_empty() {
        return Ok(None);
    }

    let character = summarize_kit_character(&acoustics_by_role);
    let axes = DrumKitAxes::from_character(character);
    let point = DrumKitPoint {
        id: entry.id.clone(),
        sound: TimbreSound {
            name: entry.name.clone(),
            source: entry.source.clone(),
        },
        library: entry.library.clone(),
        tags: entry.tags.clone(),
        source_kind: entry.source_kind,
        character,
        axes,
        measured_roles,
        role_notes,
    };
    Ok(Some((point, features)))
}

fn summarize_kit_character(roles: &[(DrumRole, DrumAcoustics)]) -> DrumKitCharacter {
    let count = roles.len().max(1) as f64;
    let mean_brightness = roles
        .iter()
        .map(|(_, a)| {
            let hz = a.spectrum.centroid_hz.clamp(150.0, 6000.0);
            ((hz / 150.0).ln() / (6000.0_f64 / 150.0).ln()).clamp(0.0, 1.0)
        })
        .sum::<f64>()
        / count;
    let overall_low = roles.iter().map(|(_, a)| a.spectrum.low).sum::<f64>() / count;
    let kick_weight = roles
        .iter()
        .find(|(role, _)| *role == DrumRole::Kick)
        .map(|(_, kick)| {
            let low = kick.spectrum.low.clamp(0.0, 1.0);
            let boom = (kick.energy_duration_seconds / 0.6).clamp(0.0, 1.0);
            (low * 0.75 + boom * 0.25).clamp(0.0, 1.0)
        });
    let weight = match kick_weight {
        Some(kick) => (kick * 0.65 + (overall_low * 1.8).clamp(0.0, 1.0) * 0.35).clamp(0.0, 1.0),
        None => (overall_low * 1.8).clamp(0.0, 1.0),
    };
    let mean_decay = roles
        .iter()
        .map(|(_, a)| {
            let dur = a.energy_duration_seconds.clamp(0.05, 0.80);
            ((dur / 0.05).ln() / (0.80_f64 / 0.05).ln()).clamp(0.0, 1.0)
        })
        .sum::<f64>()
        / count;
    let mean_noise = roles
        .iter()
        .map(|(_, a)| a.spectrum.flatness.clamp(0.0, 1.0))
        .sum::<f64>()
        / count;
    DrumKitCharacter {
        brightness: mean_brightness.clamp(0.0, 1.0),
        weight,
        decay: mean_decay.clamp(0.0, 1.0),
        noise: mean_noise.clamp(0.0, 1.0),
    }
}

fn render_single_hit(
    instrument: &mut dyn Instrument,
    sample_rate: f64,
    note: u8,
    velocity: f32,
    control: &TimbreMapControl,
) -> Result<AudioBuffer, SessionError> {
    let total_frames = (sample_rate * PROBE_SECONDS).round() as usize;
    let release_frame = (sample_rate * PROBE_HOLD_SECONDS).round() as usize;
    let mut output = AudioBuffer::new(2, total_frames, sample_rate);
    let mut block = AudioBuffer::new(2, BLOCK, sample_rate);
    let mut events = Vec::with_capacity(2);
    let mut cursor = 0usize;
    while cursor < total_frames {
        control.check()?;
        let frames = BLOCK.min(total_frames - cursor);
        events.clear();
        if cursor == 0 {
            events.push(NoteEvent::note_on(0, note, velocity));
        }
        if release_frame >= cursor && release_frame < cursor + frames {
            events.push(NoteEvent::NoteOff {
                frame: (release_frame - cursor) as u32,
                key: note,
            });
        }
        block.clear();
        let ctx =
            ProcessContext::realtime(sample_rate, frames, cursor as u64, PREVIEW_BEAT_BPM, true);
        instrument.process(&events, &mut block, &ctx);
        for ch in 0..2 {
            output.channel_mut(ch)[cursor..cursor + frames]
                .copy_from_slice(&block.channel(ch)[..frames]);
        }
        cursor += frames;
    }
    output.sanitize();
    Ok(output)
}

fn render_demo_beat(
    instrument: &mut dyn Instrument,
    sample_rate: f64,
    role_notes: &[(DrumRole, u8)],
    control: &TimbreMapControl,
) -> Result<AudioBuffer, SessionError> {
    // 1 bar at 120 BPM (2.0 s) plus 0.6 s tail so the final crash/open hat decays naturally.
    let step_seconds = 60.0 / PREVIEW_BEAT_BPM / 2.0; // eighth note = 0.25 s
    let total_frames = (sample_rate * 2.6).round() as usize;
    let kick = role_note_for(role_notes, DrumRole::Kick);
    let snare = role_note_for(role_notes, DrumRole::Snare);
    let closed_hat = role_note_for(role_notes, DrumRole::ClosedHat);
    let open_hat = role_note_for(role_notes, DrumRole::OpenHat);
    let tom = role_note_for(role_notes, DrumRole::Tom);
    let crash = role_note_for(role_notes, DrumRole::Crash);

    let pattern: &[(f64, u8, f32)] = &[
        (0.0, kick, 0.95),
        (0.0, crash, 0.72),
        (1.0, closed_hat, 0.65),
        (2.0, snare, 0.92),
        (2.0, closed_hat, 0.70),
        (3.0, closed_hat, 0.60),
        (3.5, kick, 0.78),
        (4.0, kick, 0.92),
        (4.0, closed_hat, 0.70),
        (5.0, closed_hat, 0.62),
        (6.0, snare, 0.95),
        (6.0, open_hat, 0.75),
        (7.0, tom, 0.85),
        (7.5, kick, 0.82),
    ];

    let mut scheduled: Vec<(usize, u8, f32, bool)> = Vec::with_capacity(pattern.len() * 2);
    let note_len_frames = (sample_rate * 0.12).round() as usize;
    for &(step, note, vel) in pattern {
        let on = (step * step_seconds * sample_rate).round() as usize;
        let off = (on + note_len_frames).min(total_frames.saturating_sub(1));
        if on < total_frames {
            scheduled.push((on, note, vel, true));
            scheduled.push((off, note, 0.0, false));
        }
    }
    scheduled.sort_by_key(|(frame, _, _, is_on)| (*frame, !*is_on));

    let mut output = AudioBuffer::new(2, total_frames, sample_rate);
    let mut block = AudioBuffer::new(2, BLOCK, sample_rate);
    let mut events = Vec::new();
    let mut event_idx = 0usize;
    let mut cursor = 0usize;
    while cursor < total_frames {
        control.check()?;
        let frames = BLOCK.min(total_frames - cursor);
        events.clear();
        while event_idx < scheduled.len() && scheduled[event_idx].0 < cursor + frames {
            let (frame, note, vel, is_on) = scheduled[event_idx];
            let offset = frame.saturating_sub(cursor);
            if is_on {
                events.push(NoteEvent::note_on(offset as u32, note, vel));
            } else {
                events.push(NoteEvent::NoteOff {
                    frame: offset as u32,
                    key: note,
                });
            }
            event_idx += 1;
        }
        block.clear();
        let ctx =
            ProcessContext::realtime(sample_rate, frames, cursor as u64, PREVIEW_BEAT_BPM, true);
        instrument.process(&events, &mut block, &ctx);
        for ch in 0..2 {
            output.channel_mut(ch)[cursor..cursor + frames]
                .copy_from_slice(&block.channel(ch)[..frames]);
        }
        cursor += frames;
    }
    output.sanitize();
    Ok(output)
}

fn build_cluster_summaries(points: &[DrumKitPoint], groups: &TimbreGroups) -> Vec<DrumKitCluster> {
    let mut by_cluster: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (index, &cluster) in groups.clusters.iter().enumerate() {
        by_cluster.entry(cluster).or_default().push(index);
    }
    let dims = groups.standardized.first().map_or(0, Vec::len);
    by_cluster
        .into_iter()
        .map(|(id, members)| {
            let mut centroid = vec![0.0; dims];
            for &m in &members {
                for (acc, v) in centroid.iter_mut().zip(&groups.standardized[m]) {
                    *acc += *v / members.len() as f64;
                }
            }
            let mut ordered: Vec<(usize, f64)> = members
                .iter()
                .map(|&m| {
                    let dist = groups.standardized[m]
                        .iter()
                        .zip(&centroid)
                        .map(|(a, b)| (a - b).powi(2))
                        .sum::<f64>();
                    (m, dist)
                })
                .collect();
            ordered.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            let representative = ordered[0].0;
            let examples = ordered
                .iter()
                .take(8)
                .map(|(i, _)| points[*i].sound.name.clone())
                .collect();
            DrumKitCluster {
                id,
                kit_count: members.len(),
                representative,
                examples,
            }
        })
        .collect()
}

fn failure(message: impl Into<String>) -> SessionError {
    SessionError::MusicAnalysis(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_drum_kit_preserves_nan_slots_through_json() {
        let features = [0.25, f64::NAN, -1.5, f64::NAN, 1.0];
        let payload = CachedDrumKit {
            character: DrumKitCharacter {
                brightness: 0.4,
                weight: 0.7,
                decay: 0.3,
                noise: 0.2,
            },
            measured_roles: vec![DrumRole::Kick, DrumRole::Snare],
            features: features
                .iter()
                .map(|&v| v.is_finite().then_some(v))
                .collect(),
        };
        let encoded = serde_json::to_vec(&Some(payload)).unwrap();
        let decoded: Option<CachedDrumKit> = serde_json::from_slice(&encoded).unwrap();
        let restored: Vec<f64> = decoded
            .unwrap()
            .features
            .into_iter()
            .map(|v| v.unwrap_or(f64::NAN))
            .collect();
        assert_eq!(restored.len(), features.len());
        assert_eq!(restored[0], 0.25);
        assert!(restored[1].is_nan());
        assert_eq!(restored[2], -1.5);
        assert!(restored[3].is_nan());
        assert_eq!(restored[4], 1.0);
    }

    use crate::SessionOptions;

    #[test]
    fn missing_hits_are_neutral_and_do_not_dominate_kit_distance() {
        let weights = kit_weights();
        let mut rows = vec![vec![1.; weights.len()]; 3];
        rows[1][..20].fill(f64::NAN);
        rows[1][20] = 0.;
        rows[2][12] = 0.;
        let g = crate::probe_groups::group(rows, &weights).unwrap();
        assert_eq!(g.standardized[1][12], 0.);
        assert!(g.standardized[1][20].abs() < g.standardized[2][12].abs());
    }

    #[test]
    fn drum_map_measures_builtin_kits_and_previews_beats_and_roles() {
        let session = Session::new(SessionOptions::headless()).unwrap();
        let control = TimbreMapControl::default();
        let map = session
            .drum_map_job(&[])
            .without_plugins()
            .run(&control)
            .unwrap();
        assert!(
            map.points().len() >= 4,
            "expected built-in drum kits to be mapped, got {}",
            map.points().len()
        );
        for point in map.points() {
            assert!(!point.measured_roles.is_empty());
            assert!((0.0..=1.0).contains(&point.character.brightness));
            assert!((0.0..=1.0).contains(&point.character.weight));
            assert!((0.0..=1.0).contains(&point.character.decay));
            assert!((0.0..=1.0).contains(&point.character.noise));
            assert!(!point.id.is_empty());
        }
        let json = session
            .search_drum_kits(
                DrumSearchQuery {
                    targets: DrumTargets {
                        weight: Some(0.9),
                        ..Default::default()
                    },
                    limit: 5,
                    ..Default::default()
                },
                &[],
            )
            .unwrap();
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["status"], "ok");
        assert!(!report["results"].as_array().unwrap().is_empty());
        let beat = session
            .drum_preview_job(&map, 0, DrumPreviewKind::Beat)
            .unwrap()
            .run(&control)
            .unwrap();
        assert!(beat.peak() > 0.01);
        let kick = session
            .drum_preview_job(&map, 0, DrumPreviewKind::Role(DrumRole::Kick))
            .unwrap()
            .run(&control)
            .unwrap();
        assert!(kick.peak() > 0.01);
    }

    #[test]
    fn drum_map_nearest_and_character_search_order_results() {
        let session = Session::new(SessionOptions::headless()).unwrap();
        let control = TimbreMapControl::default();
        let map = session
            .drum_map_job(&[])
            .without_plugins()
            .run(&control)
            .unwrap();
        let nearest = map.nearest(0, 3);
        assert!(!nearest.is_empty());
        assert!(nearest.iter().all(|(idx, _)| *idx != 0));
        let ranked = map.search_character(&DrumTargets {
            weight: Some(1.0),
            decay: Some(0.8),
            ..Default::default()
        });
        assert_eq!(ranked.len(), map.points().len());
        assert!(ranked.windows(2).all(|w| w[0].1 <= w[1].1));
    }

    #[test]
    fn use_drum_kit_sound_applies_to_drum_track_and_refuses_melodic_track() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let melodic = session.add_default_instrument_track("Piano").unwrap();
        let drums = session.add_default_drum_track("Drums").unwrap();
        let control = TimbreMapControl::default();
        let map = session
            .drum_map_job(&[])
            .without_plugins()
            .run(&control)
            .unwrap();
        let instrument = |s: &Session| {
            s.project()
                .track(drums)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .instrument_id
                .clone()
        };
        let original = instrument(&session);
        let kit = map.points().iter().map(|p|&p.sound).find(|sound|
            matches!(&sound.source,TimbreSource::Builtin(id) if id != &original && auris_synth::authored_drum_map(id).is_some())
        ).expect("another built-in kit with authored lanes");
        assert!(session.use_drum_kit_sound(melodic, kit).is_err());
        session.use_drum_kit_sound(drums, kit).unwrap();
        let applied = instrument(&session);
        assert_ne!(applied, original);
        session.undo().unwrap();
        assert_eq!(instrument(&session), original);
        session.redo().unwrap();
        assert_eq!(instrument(&session), applied);
    }
}
