//! Everything that reaches the disk.
//!
//! Opening and saving a project, importing and exporting a Standard MIDI File, importing audio
//! and SoundFonts, and the shipped library. What these have in common is not a data structure but
//! a failure mode: a file can be gone, renamed or refused by the time it is asked for, so every
//! command here validates before it records an undo step and reports what it could not do rather
//! than logging it.
//!
//! Saving is a *folder*, not a file — see [`crate::guide::documents`] for the invariant that
//! makes that necessary, and [`Session::save_as_replacing`] for what happens when somebody aims
//! at a folder that already holds a different song.
//!
//! Finding a file the document names but that is no longer where it said is `assets`. The split
//! is between what the user asked for and what has to be true afterwards: [`Session::open`] is
//! here, and the two-pass search it ends with is there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::project::CurvePoint;
use auris_core::time::Ticks;
use auris_core::{
    AssetPath, AudioBuffer, ClipId, Note, PluginState, Project, SoundFontId, SoundFontRef,
    SourceId, TrackId,
};
use auris_io::{
    IoError, SoundFont, SoundFontPreset, byte_size, document_in_folder, font_name,
    import_audio_file, load_project, load_soundfont, preset_count, preset_name, presets,
    save_project,
};

use crate::error::SessionError;
use crate::history::Edit;
use crate::versions::{Author, Entry, Reason};

use super::assets::{MissingAsset, PreparedAssets, prepare_project_assets};
use super::physical_sounds::{gm_programs, native_sound};
use super::voice_banks::{
    StagedVoiceBank, copy_project_voice_bank, is_managed_entry, staged_reference,
};
use super::{CachedFont, MidiReport, SaveReport, Session};

/// Decodes an audio file to `sample_rate`, without a session and without touching a document.
///
/// The slow half of [`Session::import_audio`], and the half that needs nothing but the file. A
/// frontend whose window would otherwise stop repainting for the length of the decode runs this on
/// a worker thread and hands what it gets to [`Session::place_audio`], on the thread that owns the
/// session — the only thread a document may be touched from.
pub fn decode_audio(path: &Path, sample_rate: f64) -> Result<AudioBuffer, SessionError> {
    Ok(import_audio_file(path, sample_rate)?)
}

/// A SoundFont read into memory and not yet given to a document.
///
/// Opaque on purpose. It exists to be carried from the thread that read it to the thread that owns
/// the session, and a frontend has no other use for one; what is inside belongs to the sampler,
/// and naming it here would put a sampler type in the signatures of every frontend.
///
/// The second field is where [`read_soundfont_onto`] placed the file, when it did: the path the
/// library is to list instead of the one the font was picked from.
pub struct LoadedFont(pub(crate) Arc<SoundFont>, pub(crate) Option<PathBuf>);

impl LoadedFont {
    /// Places a validated import on the library shelf before the session adopts it.
    ///
    /// Use with a private staging file that has stayed unchanged since it was read. Placement
    /// can copy or compare large files and belongs on the same worker as the parse.
    pub fn place_on_shelf(self, shelf: &Path, staging_file: &Path) -> Result<Self, SessionError> {
        let placed = crate::library::soundfonts::place(shelf, staging_file)?;
        Ok(Self(self.0, Some(placed)))
    }
}

/// Reads a SoundFont into memory, without a session and without touching a document.
///
/// [`decode_audio`]'s counterpart and for its reason, only more so: a font is often hundreds of
/// megabytes, and reading one on the thread that draws is a window that stops answering for a
/// second or two with nothing to say for itself.
pub fn read_soundfont(path: &Path) -> Result<LoadedFont, SessionError> {
    Ok(LoadedFont(load_soundfont(path)?, None))
}

/// [`read_soundfont`] for a font on its way into the library: places the file on `shelf` first.
///
/// `shelf` is [`Session::soundfont_shelf`], captured on the session's thread before the work
/// starts. Placing is a hard link where the filesystem allows one and a copy of the whole file
/// where it does not, and a copy is no more something to do on the thread that draws than the
/// read is. [`Session::install_soundfont`] places a font nobody placed for it, so calling this is
/// never required to be right — only to keep a window answering while a large font crosses from
/// one volume to another.
pub fn read_soundfont_onto(shelf: &Path, path: &Path) -> Result<LoadedFont, SessionError> {
    let placed = crate::library::soundfonts::place(shelf, path)?;
    Ok(LoadedFont(load_soundfont(&placed)?, Some(placed)))
}

/// The instrument a track that played on the drum channel is given.
///
/// General MIDI percussion keys are exactly the pads [`auris_synth::DrumKit`] assigns, so an
/// imported drum part lands on the kit and not on the one-shot noise voice, which transposes on
/// the note number and would turn a kit's kick and snare into a melody of thumps. A registry
/// without the kit falls back to its default instrument, as it does for any other part.
const DRUM_INSTRUMENT: &str = auris_synth::DrumKit::ID;

/// MIDI's drum channel, 0-based. Channel 10, counting the way a musician does.
const DRUM_CHANNEL: u8 = 9;

/// A MIDI import captured on the session thread and ready to parse on a worker.
///
/// The plugin choices and document revision are fixed before the worker starts. Running the job
/// never touches the live document; [`Session::continue_midi_import`] is the only applying step.
pub struct MidiImportJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    sample_rate: f64,
    fallback: String,
    drums: String,
}

/// A parsed MIDI document waiting for its short session-thread handoff.
pub struct MidiImportResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    project: Project,
    report: MidiReport,
}

/// A MIDI export snapshot that can be encoded and written away from the session thread.
///
/// The project and destination are fixed when the command starts. Running the job never reads
/// the live document; [`Session::continue_midi_export`] only decides whether its completion still
/// belongs to the document that requested it.
pub struct MidiExportJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    project: Project,
}

/// A completed MIDI export waiting for its short session-thread acknowledgement.
pub struct MidiExportResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    staged: auris_io::StagedMidi,
}

/// The result published by a MIDI export, including the exact score extent written to the SMF.
pub struct MidiExportReport {
    /// Destination path.
    pub path: PathBuf,
    /// Number of performed notes encoded.
    pub notes: usize,
    /// Exported score duration in Auris ticks.
    pub duration_ticks: Ticks,
    /// Exported MIDI resolution in ticks per quarter note.
    pub ticks_per_quarter: i64,
    /// Exported score duration under the captured tempo map.
    pub duration_seconds: f64,
}

/// A project open captured for worker-side parsing and asset decoding.
pub struct OpenProjectJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    render_rate: f64,
    plugin_paths: Vec<PathBuf>,
}

/// A complete project and its decoded files waiting for a short session-thread handoff.
pub struct OpenProjectResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    project: Project,
    assets: PreparedAssets,
    plugin_paths: Vec<PathBuf>,
    portable_plugins: super::portable_plugin::PortablePluginBindings,
}

/// An archive copy plan captured without moving any bytes on the session thread.
pub struct CollectAssetsJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    folder: PathBuf,
    sources: Vec<(SourceId, PathBuf)>,
    fonts: Vec<(SoundFontId, PathBuf)>,
}

/// Files copied by a worker and waiting for their document references to be updated.
pub struct CollectAssetsResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    folder: PathBuf,
    copied_sources: Vec<(SourceId, PathBuf, PathBuf)>,
    copied_fonts: Vec<(SoundFontId, PathBuf, PathBuf)>,
    failed: Option<SessionError>,
}

/// A document snapshot prepared for a worker-side Save or Save As operation.
///
/// Native plug-in state is collected before this value is created. Running the job performs all
/// filesystem work without touching the live session; [`Session::continue_save`] is the only
/// point that adopts the saved location and snapshot.
pub struct SaveJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    original_path: Option<PathBuf>,
    document: PathBuf,
    project: Project,
    saved_project: Project,
    had_disk_fingerprint: bool,
    policy: SaveAsPolicy,
    collect_assets: bool,
    audio: Vec<(SourceId, Option<PathBuf>)>,
    fonts: Vec<(SoundFontId, Option<PathBuf>)>,
    voices: Vec<VoiceAssetCopy>,
    voice_banks: Vec<VoiceAssetCopy>,
    /// The folder the document lived in, whose workspace Save As carries to the new one.
    workspace_from: Option<PathBuf>,
    include_workspace: bool,
    /// Who the version this save keeps is credited to.
    pub(super) author: crate::versions::Author,
}

struct VoiceAssetCopy {
    track: TrackId,
    from: PathBuf,
    stored: AssetPath,
}

/// A durable document snapshot waiting for its short session-thread adoption.
pub struct SaveResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    original_path: Option<PathBuf>,
    document: PathBuf,
    project: Project,
    uncollected: Vec<PathBuf>,
    voice_banks: Vec<StagedVoiceBank>,
    /// The document this save replaces, kept as a baseline version should no version hold it.
    replaced: Option<Project>,
    /// The folder whose history a Save As carries to the new one.
    history_from: Option<PathBuf>,
    author: crate::versions::Author,
    staged_document: auris_io::StagedProject,
    _lock: std::fs::File,
    disk_stamp: Option<std::time::SystemTime>,
    disk_fingerprint: u64,
}

impl CollectAssetsJob {
    /// Copies the planned files, reporting whole-operation progress between files.
    ///
    /// `None` means cancellation was observed. Copies already completed stay on disk but no live
    /// document reference changes until [`Session::continue_collect_assets`] accepts the result.
    pub fn run(
        self,
        cancelled: &AtomicBool,
        mut report: impl FnMut(f32),
    ) -> Option<CollectAssetsResult> {
        let total = self.sources.len() + self.fonts.len();
        let mut copied_sources = Vec::new();
        let mut copied_fonts = Vec::new();
        let mut failed = None;
        let mut completed = 0usize;
        let destination = self.folder.join(auris_io::AUDIO_DIR);
        for (id, from) in self.sources {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            match auris_io::copy_into(&from, &destination) {
                Ok(name) => copied_sources.push((id, from, name.into())),
                Err(error) => failed = failed.or(Some(SessionError::from(error))),
            }
            completed += 1;
            report(completed as f32 / total.max(1) as f32);
        }
        for (id, from) in self.fonts {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            match auris_io::copy_into(&from, &destination) {
                Ok(name) => copied_fonts.push((id, from, name.into())),
                Err(error) => failed = failed.or(Some(SessionError::from(error))),
            }
            completed += 1;
            report(completed as f32 / total.max(1) as f32);
        }
        if total == 0 {
            report(1.0);
        }
        (!cancelled.load(Ordering::Relaxed)).then_some(CollectAssetsResult {
            owner: self.owner,
            revision: self.revision,
            folder: self.folder,
            copied_sources,
            copied_fonts,
            failed,
        })
    }
}

impl OpenProjectJob {
    /// Loads the document and every available asset, returning `None` when cancelled.
    pub fn run(self, cancelled: &AtomicBool) -> Result<Option<OpenProjectResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let project = load_project(&self.path)?;
        let folder = auris_io::project_folder(&self.path);
        let Some(assets) = prepare_project_assets(&project, folder, self.render_rate, cancelled)
        else {
            return Ok(None);
        };
        let trust = super::plugin_trust::PluginTrust::new(&self.plugin_paths);
        let portable_plugins = super::portable_plugin::resolve(&project, &trust, cancelled);
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(OpenProjectResult {
            owner: self.owner,
            revision: self.revision,
            path: self.path,
            project,
            assets,
            plugin_paths: self.plugin_paths,
            portable_plugins,
        }))
    }
}

impl MidiImportJob {
    /// Reads and builds the replacement document, returning `None` when cancellation was seen.
    pub fn run(self, cancelled: &AtomicBool) -> Result<Option<MidiImportResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let imported = auris_io::read_midi_file(&self.path)?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let name = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| Project::UNTITLED.to_string());
        let mut project = Project::new(name, self.sample_rate);
        project.tempo_map = imported.tempo_map.clone();
        project.signatures = imported.signatures.clone();
        let mut report = MidiReport {
            tracks: 0,
            notes: 0,
            length: imported.end(),
        };

        for track in &imported.tracks {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let drums = track.channel == DRUM_CHANNEL;
            let bank = if drums { 128 } else { 0 };
            let fallback = if drums { &self.drums } else { &self.fallback };
            let (instrument, state, effects) = track
                .program
                .and_then(|program| native_sound(bank, i32::from(program)))
                // The hint is only worth taking when the registry can play what it names; a
                // session built without the built-in pack must land on its own fallback rather
                // than a track pointing at a plugin it does not have.
                .filter(|sound| {
                    self.owner.has_instrument(sound.id)
                        && sound
                            .effects
                            .iter()
                            .all(|(effect_id, _)| self.owner.has_effect(effect_id))
                })
                .map(|sound| (sound.id.to_string(), sound.state, sound.effects))
                .unwrap_or_else(|| (fallback.clone(), PluginState::empty(), Vec::new()));
            let track_id = if drums {
                project.add_drum_track(&track.name, &instrument)
            } else {
                project.add_instrument_track(&track.name, &instrument)
            };
            if !state.params.is_empty()
                && let Some(inner) = project
                    .track_mut(track_id)
                    .and_then(|entry| entry.kind.as_instrument_mut())
            {
                // A program is a starting point, not a claim to reproduce the patch: the model's
                // own controls carry the difference between, say, a vibraphone and a marimba.
                inner.instrument_state = state;
            }
            for (effect_id, effect_state) in effects {
                if let Some(slot) = project.add_effect(Some(track_id), effect_id)
                    && !effect_state.params.is_empty()
                    && let Some(entry) = project.track_mut(track_id).and_then(|entry| {
                        entry
                            .mixer
                            .effects
                            .iter_mut()
                            .find(|entry| entry.id == slot)
                    })
                {
                    entry.state = effect_state;
                }
            }
            let Some(first) = track.notes.iter().map(|note| note.start).min() else {
                continue;
            };
            let last = track.end();
            let Some(clip_id) = project.add_midi_clip(
                track_id,
                &track.name,
                first,
                Ticks((last - first).raw().max(1)),
            ) else {
                continue;
            };
            if let Some(clip) = project.midi_clip_mut(clip_id) {
                clip.notes = track
                    .notes
                    .iter()
                    .map(|note| Note {
                        start: note.start - first,
                        ..note.clone()
                    })
                    .collect();
                clip.bend = rebase_curve(&track.bend, first, last);
                for (number, points) in &track.controllers {
                    let points = rebase_curve(points, first, last);
                    if !points.is_empty() {
                        clip.controllers.insert(*number, points);
                    }
                }
                clip.length_is_explicit = true;
                report.notes += clip.notes.len();
            }
            report.tracks += 1;
        }
        project.validate_loop_expansion()?;
        Ok(Some(MidiImportResult {
            owner: self.owner,
            revision: self.revision,
            project,
            report,
        }))
    }
}

impl MidiExportJob {
    /// Encodes and synchronises a private sibling, unless cancellation was requested.
    ///
    /// MIDI encoding is one library call and cannot be interrupted safely half way through. The
    /// destination remains untouched throughout: cancellation observed after encoding drops the
    /// private file, and [`Session::continue_midi_export`] alone can publish it after revalidation.
    pub fn run(self, cancelled: &AtomicBool) -> Result<Option<MidiExportResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let staged = auris_io::stage_midi_file(&self.path, &self.project, gm_programs())?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(MidiExportResult {
            owner: self.owner,
            revision: self.revision,
            path: self.path,
            staged,
        }))
    }
}

impl SaveJob {
    /// Track, voice and relative entry for each managed bank this snapshot would copy.
    /// Multiple tracks may share one bank. External libraries are never collected here.
    pub fn voice_bank_entries(&self) -> Vec<(String, String, AssetPath)> {
        self.voice_entries(&self.voice_banks)
    }

    /// Track, voice and file for each project-local VOICEVOX connection in this copy.
    pub fn voice_connection_entries(&self) -> Vec<(String, String, AssetPath)> {
        self.voice_entries(&self.voices)
    }

    /// Whether the source workspace has entries to review before sharing.
    /// Check on a worker. This is a hint only, not authorization to include future files.
    pub fn has_workspace_entries(&self) -> bool {
        self.workspace_from.as_ref().is_some_and(|folder| {
            let root = folder.join(auris_io::WORKSPACE_DIR);
            root.symlink_metadata().is_ok_and(|meta| meta.is_dir())
                && std::fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_some())
        })
    }

    /// Omit the workspace tree from a new shared copy. Assets referenced by the
    /// song still follow normal collection rules, even if imported from the workspace.
    pub fn without_workspace(mut self) -> Self {
        self.include_workspace = false;
        self
    }

    /// Keep relative voice references without copying connection files into a shared folder.
    pub fn without_voice_connections(mut self) -> Self {
        for asset in self.voices.drain(..) {
            if let Some(voice) = self
                .project
                .track_mut(asset.track)
                .and_then(|track| track.kind.as_singer_mut())
                .and_then(|singer| singer.voice.as_mut())
            {
                voice.path = asset.stored;
            }
        }
        self
    }

    fn voice_entries(&self, assets: &[VoiceAssetCopy]) -> Vec<(String, String, AssetPath)> {
        assets
            .iter()
            .filter_map(|asset| {
                let track = self.project.track(asset.track)?;
                let voice = track.kind.as_singer()?.voice.as_ref()?;
                Some((track.name.clone(), voice.name.clone(), asset.stored.clone()))
            })
            .collect()
    }

    /// Read local license and attribution documents for the managed banks in this copy.
    /// Run on a worker. Keys are project-relative paths; unreadable documents have no text.
    /// This is a bounded preview, not an assessment of redistribution rights.
    pub fn voice_bank_notices(&self) -> std::collections::BTreeMap<PathBuf, Option<String>> {
        let Some(folder) = self.workspace_from.as_deref() else {
            return Default::default();
        };
        super::voice_banks::notices(
            folder,
            self.voice_banks.iter().map(|asset| asset.from.as_path()),
        )
    }

    /// Which entries can travel with a shared copy, in [Self::voice_bank_entries] order.
    /// A bank is copied as a whole folder. Every track using that folder must agree,
    /// even if two tracks name different entry files. Mismatched lists authorize nothing.
    pub fn reviewed_voice_bank_entries(&self, checked: &[bool]) -> Vec<bool> {
        if checked.len() != self.voice_banks.len() {
            return vec![false; self.voice_banks.len()];
        }
        let mut folders = HashMap::new();
        for (asset, &allow) in self.voice_banks.iter().zip(checked) {
            if let Some(root) = asset.from.parent() {
                *folders.entry(root).or_insert(true) &= allow;
            }
        }
        self.voice_banks
            .iter()
            .map(|asset| {
                asset
                    .from
                    .parent()
                    .and_then(|root| folders.get(root))
                    .copied()
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Like [Self::write_copy], but keep managed offline voices as relative references.
    /// Rendered audio, connection files and the workspace still follow Save As rules.
    pub fn write_copy_without_voice_banks(
        self,
        cancelled: &AtomicBool,
    ) -> Result<Option<SaveReport>, SessionError> {
        self.write_copy_with_reviewed_voice_banks(&[], cancelled)
    }

    /// Copy only the complete model folders approved by [Self::reviewed_voice_bank_entries].
    /// Omitted voices keep their project-relative paths and saved audio.
    pub fn write_copy_with_reviewed_voice_banks(
        mut self,
        checked: &[bool],
        cancelled: &AtomicBool,
    ) -> Result<Option<SaveReport>, SessionError> {
        let allowed = self.reviewed_voice_bank_entries(checked);
        let banks = std::mem::take(&mut self.voice_banks);
        for (asset, include) in banks.into_iter().zip(allowed) {
            if include {
                self.voice_banks.push(asset);
            } else if let Some(voice) = self
                .project
                .track_mut(asset.track)
                .and_then(|track| track.kind.as_singer_mut())
                .and_then(|singer| singer.voice.as_mut())
            {
                voice.path = asset.stored;
            }
        }
        self.write_copy(cancelled)
    }

    /// Writes a new project folder for sharing without changing the source session's path.
    ///
    /// Use a Save As job aimed at a fresh destination. Audio and project-owned SoundFonts are
    /// collected under the new project folder with the same rules as Save As, along with
    /// project-owned voice banks.
    pub fn write_copy(self, cancelled: &AtomicBool) -> Result<Option<SaveReport>, SessionError> {
        if !self.collect_assets
            || self.policy != SaveAsPolicy::RefuseReplacement
            || self.original_path.as_deref() == Some(self.document.as_path())
        {
            return Err(SessionError::WouldReplace(self.document));
        }
        let Some(SaveResult {
            document,
            uncollected,
            voice_banks,
            staged_document,
            _lock,
            ..
        }) = self.run(cancelled)?
        else {
            return Ok(None);
        };
        staged_document.publish()?;
        for bank in voice_banks {
            bank.publish();
        }
        drop(_lock);
        Ok(Some(SaveReport {
            document,
            uncollected,
        }))
    }

    /// Performs the slow half of saving while holding the cross-process project lock.
    ///
    /// The visible document is never replaced here. Cancellation or dropping the returned result
    /// removes the private staged document, while [`Session::continue_save`] performs the atomic
    /// publication only after the originating session is revalidated.
    pub fn run(mut self, cancelled: &AtomicBool) -> Result<Option<SaveResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let folder = auris_io::project_folder(&self.document)
            .ok_or(SessionError::NoPath)?
            .to_path_buf();
        std::fs::create_dir_all(&folder).map_err(|source| IoError::Filesystem {
            path: folder.clone(),
            source,
        })?;
        let Some(lock) = project_write_lock_until(&self.document, cancelled)? else {
            return Ok(None);
        };

        if self.collect_assets {
            if self.document.exists() {
                if self.policy == SaveAsPolicy::RefuseReplacement
                    && self.original_path.as_deref() != Some(self.document.as_path())
                {
                    return Err(SessionError::WouldReplace(self.document));
                }
                // Save As can target the document already open (for example when a native
                // chooser returns its full path). Treat that as an in-place overwrite.
                if self.policy == SaveAsPolicy::RefuseReplacement
                    && self.original_path.as_deref() == Some(self.document.as_path())
                    && load_project(&self.document)? != self.saved_project
                {
                    return Err(SessionError::ExternalChanges(self.document));
                }
            }
        } else if (self.document.exists() || self.had_disk_fingerprint)
            && load_project(&self.document)? != self.saved_project
        {
            return Err(SessionError::ExternalChanges(self.document));
        }

        // The document about to be replaced. In place it is the one this session saved last,
        // as the check above has just confirmed; Save As over another project reads it.
        let replaced = if !self.document.is_file() {
            None
        } else if self.collect_assets {
            Some(load_project(&self.document)?)
        } else {
            Some(self.saved_project.clone())
        };
        let history_from = self
            .workspace_from
            .clone()
            .filter(|from| self.collect_assets && *from != folder);

        let destination = folder.join(auris_io::AUDIO_DIR);
        let mut uncollected = Vec::new();
        let mut voice_banks = Vec::new();
        if self.collect_assets {
            for (id, from) in self.audio {
                let Some(from) = from else { continue };
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                match auris_io::copy_into(&from, &destination) {
                    Ok(name) => {
                        if let Some(source) = self.project.audio_sources.get_mut(&id) {
                            source.path =
                                AssetPath::inside(Path::new(auris_io::AUDIO_DIR).join(&name));
                            source.byte_size = byte_size(&from);
                        }
                    }
                    Err(error) => {
                        log::warn!("could not collect {}: {error}", from.display());
                        if let Some(source) = self.project.audio_sources.get_mut(&id) {
                            source.path = AssetPath::external(&from);
                        }
                        uncollected.push(from);
                    }
                }
            }
            for (id, from) in self.fonts {
                let Some(from) = from else { continue };
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                match auris_io::copy_into(&from, &destination) {
                    Ok(name) => {
                        let collected = Path::new(auris_io::AUDIO_DIR).join(name);
                        if let Some(font) = self.project.soundfonts.get_mut(&id) {
                            font.path = AssetPath::inside(collected);
                        }
                    }
                    Err(error) => {
                        log::warn!("could not collect {}: {error}", from.display());
                        if let Some(font) = self.project.soundfonts.get_mut(&id) {
                            font.path = AssetPath::external(&from);
                        }
                        uncollected.push(from);
                    }
                }
            }
            for VoiceAssetCopy {
                track,
                from,
                stored,
            } in self.voices
            {
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let copied = (|| -> Result<_, SessionError> {
                    // A document reference alone must not copy an arbitrary file. VOICEVOX
                    // loading validates its manifest without contacting the Engine.
                    let checked = auris_singer::validate_automatic_voice_entry(&from)?;
                    auris_singer::VoiceModel::load(&checked, auris_singer::Acceleration::Cpu)?;
                    let target = stored.resolve(Some(&folder)).ok_or(SessionError::NoPath)?;
                    let parent = target.parent().ok_or(SessionError::NoPath)?;
                    let suffix = from
                        .file_name()
                        .and_then(|name| name.to_str())
                        .and_then(|name| {
                            name.get(name.len().checked_sub(".voicevox.json".len())?..)
                        })
                        .ok_or(auris_singer::SingError::NotAVoice)?;
                    let name = auris_io::assets::copy_into_with_suffix(&from, parent, suffix)?;
                    let copied = parent.join(name);
                    Ok(AssetPath::inside(
                        copied
                            .strip_prefix(&folder)
                            .map_err(|_| SessionError::NoPath)?,
                    ))
                })();
                match copied {
                    Ok(path) => {
                        if let Some(voice) = self
                            .project
                            .track_mut(track)
                            .and_then(|track| track.kind.as_singer_mut())
                            .and_then(|singer| singer.voice.as_mut())
                        {
                            voice.path = path;
                        }
                    }
                    Err(error) => {
                        log::warn!("could not collect {}: {error}", from.display());
                        uncollected.push(from);
                    }
                }
            }
            let mut copied_banks = HashMap::new();
            for VoiceAssetCopy { track, from, .. } in self.voice_banks {
                let path = match copied_banks.entry(from) {
                    std::collections::hash_map::Entry::Occupied(copied) => copied.into_mut(),
                    std::collections::hash_map::Entry::Vacant(candidate) => {
                        let from = candidate.key();
                        let path = match copy_project_voice_bank(from, &folder, cancelled) {
                            Ok(Some(bank)) => {
                                let path = staged_reference(&bank);
                                voice_banks.push(bank);
                                Some(path)
                            }
                            Ok(None) => return Ok(None),
                            Err(error) => {
                                log::warn!(
                                    "could not collect voice bank {}: {error}",
                                    from.display()
                                );
                                uncollected.push(from.clone());
                                None
                            }
                        };
                        candidate.insert(path)
                    }
                };
                if let Some(path) = path
                    && let Some(voice) = self
                        .project
                        .track_mut(track)
                        .and_then(|track| track.kind.as_singer_mut())
                        .and_then(|singer| singer.voice.as_mut())
                {
                    voice.path = path.clone();
                }
            }
        }
        if self.collect_assets
            && self.include_workspace
            && let Some(from) = &self.workspace_from
        {
            let (completed, failed) = super::workspace::carry_workspace(from, &folder, cancelled)?;
            if !completed {
                return Ok(None);
            }
            uncollected.extend(failed);
        }
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }

        let staged_document = auris_io::stage_project(&self.document, &mut self.project)?;
        let disk_stamp = staged_document.modified();
        let disk_fingerprint = staged_document.fingerprint();
        Ok(Some(SaveResult {
            owner: self.owner,
            revision: self.revision,
            original_path: self.original_path,
            document: self.document,
            project: self.project,
            uncollected,
            voice_banks,
            replaced,
            history_from,
            author: self.author,
            staged_document,
            _lock: lock,
            disk_stamp,
            disk_fingerprint,
        }))
    }
}

impl Session {
    /// The folder imported SoundFonts are kept in, or `None` for a session with no library.
    ///
    /// What [`read_soundfont_onto`] is given, so that the copy a font may need is made where the
    /// font is read rather than on this thread.
    pub fn soundfont_shelf(&self) -> Option<PathBuf> {
        self.soundfont_library
            .as_deref()
            .and_then(crate::library::soundfonts::shelf)
    }

    /// Registers a song picker's font in the shared library without editing the open document.
    ///
    /// The caller reads it off-thread with [`read_soundfont_onto`]. Cancellation preserves the
    /// song's edits and undo history. The application library registration survives cancellation
    /// of the song dialog. Returns the registered path — the font's place on the library's shelf,
    /// not the path it was picked from — with its display name and available presets.
    pub fn cache_song_soundfont(
        &mut self,
        path: &Path,
        font: LoadedFont,
    ) -> Result<(PathBuf, String, Vec<SoundFontPreset>), SessionError> {
        let name = font_name(&font.0, path);
        let presets = presets(&font.0);
        let path = if let Some(library) = &self.soundfont_library {
            let entry = crate::library::soundfonts::register(
                library,
                font.1.as_deref().unwrap_or(path),
                name.clone(),
            )?;
            self.adopt_loaded_library_font(&entry.path, font.0);
            self.revision = self.revision.wrapping_add(1);
            self.rebuild_graph();
            entry.path
        } else {
            self.cache_font(path, font.0, false);
            path.to_path_buf()
        };
        Ok((path, name, presets))
    }

    /// Replaces the document with an empty project holding one instrument track.
    pub fn new_project(&mut self) {
        self.new_project_with_track("Track 1");
    }

    /// [`Self::new_project`], naming its one track `track` — a frontend passes the name in its
    /// reader's language, the way it names every track it adds afterwards.
    pub fn new_project_with_track(&mut self, track: &str) {
        self.sound_scope = crate::transient_id::transient_id("session");
        let mut project = Project::new(Project::UNTITLED, self.project.sample_rate);
        if let Some(instrument) = self.registry.default_instrument_id() {
            project.add_instrument_track(track, instrument);
        }
        if self.master_limiter {
            super::levels::install_master_limiter(
                &self.registry,
                &mut project,
                super::levels::NEW_DOCUMENT_CEILING_DB,
            );
        }
        self.history.clear();
        self.pinned_score = None;
        self.path = None;
        self.dirty = false;
        // History is cleared, so nothing can bring the old document's audio back; keeping the
        // decoded buffers would hold them for the rest of the process.
        self.clear_sources();
        self.replace_project_with_library(project);
        self.mark_saved();
    }

    /// Reads a Standard MIDI File as a new document.
    ///
    /// A new document rather than tracks added to this one, because a MIDI file carries its own
    /// tempo and meter: dropping its notes into a piece running at a different speed would give
    /// you the right notes at the wrong lengths, and there would be no way to tell from looking.
    /// The caller deals with unsaved work first, exactly as it does for an opened project — this
    /// clears the history and the path, so the imported piece has to be saved somewhere new
    /// rather than over the `.auris` that happened to be open.
    ///
    /// A track that played on **channel 10** is a drum part and gets [`auris_synth::DrumKit`]
    /// where the registry has it: the channel is the only thing a bare MIDI file says about what a
    /// track is *for*, and General MIDI's percussion keys are the kit's pads.
    ///
    /// Every other track asks the General MIDI program it selected before its first note. A
    /// family with a native answer becomes that editable instrument, carrying the program's
    /// starting controls; anything else — no program, a family no built-in voice covers, or an
    /// instrument this registry does not have — keeps the registry's default. The shipped font is
    /// not adopted behind the user's back: choosing a sound from it stays an explicit command.
    pub fn import_midi(&mut self, path: &Path) -> Result<MidiReport, SessionError> {
        let cancelled = AtomicBool::new(false);
        let result = self
            .begin_midi_import(path)?
            .run(&cancelled)?
            .expect("a local import is not cancelled");
        Ok(self
            .continue_midi_import(result)
            .expect("a local import keeps the same session revision"))
    }

    /// Captures a MIDI import for worker execution without reading the file.
    pub fn begin_midi_import(&self, path: &Path) -> Result<MidiImportJob, SessionError> {
        let fallback = self
            .registry
            .default_instrument_id()
            .ok_or_else(|| SessionError::UnknownPlugin("<any instrument>".into()))?
            .to_string();
        let drums = match self.registry.has_instrument(DRUM_INSTRUMENT) {
            true => DRUM_INSTRUMENT.to_string(),
            false => fallback.clone(),
        };
        Ok(MidiImportJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            path: path.to_path_buf(),
            sample_rate: self.project.sample_rate,
            fallback,
            drums,
        })
    }

    /// Applies a prepared MIDI document if the originating session is still unchanged.
    ///
    /// `None` is a stale result. The prepared document is dropped without touching the current
    /// project, path, history, or decoded sources.
    pub fn continue_midi_import(&mut self, result: MidiImportResult) -> Option<MidiReport> {
        if !Arc::ptr_eq(&self.registry, &result.owner) || self.revision != result.revision {
            return None;
        }
        self.history.clear();
        self.pinned_score = None;
        self.sound_scope = crate::transient_id::transient_id("session");
        self.path = None;
        self.clear_sources();
        self.replace_project_with_library(result.project);
        // Dirty from the first frame: nothing on disk holds this document, and the `.mid` it came
        // from cannot hold it either.
        self.dirty = true;
        Some(result.report)
    }

    /// Append a parsed MIDI document without replacing the open project, timeline or history.
    pub(crate) fn append_agent_midi(
        &mut self,
        result: MidiImportResult,
        at: Ticks,
    ) -> Result<String, String> {
        if !Arc::ptr_eq(&self.registry, &result.owner) || self.revision != result.revision {
            return Err("Document changed during MIDI import".into());
        }
        if result.report.notes == 0
            || result.report.notes > 200_000
            || result.project.tracks.len() > 256
        {
            return Err("MIDI import requires 1..200000 notes and at most 256 tracks".into());
        }
        self.begin_transaction(Edit::ExternalChanges);
        let applied = (|| -> Result<Vec<serde_json::Value>, String> {
            let mut created = Vec::new();
            for source in &result.project.tracks {
                let Some(instrument) = source.kind.as_instrument() else {
                    continue;
                };
                if instrument.clips.is_empty() {
                    continue;
                }
                let track = if source.kind.is_drum() {
                    self.add_drum_track(&source.name, &instrument.instrument_id)
                } else {
                    self.add_instrument_track(&source.name, &instrument.instrument_id)
                }
                .map_err(|e| e.to_string())?;
                for original in &instrument.clips {
                    let start = original
                        .start
                        .raw()
                        .checked_add(at.raw())
                        .map(Ticks)
                        .ok_or("MIDI timeline overflow")?;
                    start
                        .raw()
                        .checked_add(original.length.raw())
                        .ok_or("MIDI end overflow")?;
                    let clip = self
                        .add_midi_clip(track, &original.name, start, original.length)
                        .map_err(|e| e.to_string())?;
                    let mut contents = original.clone();
                    contents.id = clip;
                    contents.start = start;
                    *self
                        .project
                        .midi_clip_mut(clip)
                        .ok_or("Missing new MIDI clip")? = contents;
                    created.push(serde_json::json!({"track":track.0,"clip":clip.0}));
                }
            }
            self.project
                .validate_loop_expansion()
                .map_err(|e| e.to_string())?;
            Ok(created)
        })();
        match applied {
            Ok(created) => {
                self.end_transaction();
                self.invalidate_graph();
                Ok(serde_json::json!({"created":created,"notes":result.report.notes,"timeline_preserved":true,"instrument_mapping":"General MIDI programs where a built-in voice covers the family, the default instrument otherwise; review timbres","revision":self.agent_document_revision()?}).to_string())
            }
            Err(error) => {
                self.revert_transaction();
                Err(error)
            }
        }
    }

    /// Adopt bytes already copied and decoded by a revision-bound import worker.
    pub(crate) fn adopt_agent_audio(
        &mut self,
        file: tempfile::NamedTempFile,
        prepared: super::PreparedAudioSource,
        name: String,
        start: Ticks,
        bytes: u64,
        provenance: std::collections::BTreeMap<String, String>,
    ) -> Result<String, String> {
        if self.engine.sample_rate() != prepared.render_rate {
            return Err("Audio device changed during import preparation".into());
        }
        let buffer = &prepared.buffer;
        let filename = file
            .path()
            .file_name()
            .ok_or("Missing staged audio filename")?
            .to_owned();
        let (_file, path) = file.keep().map_err(|e| e.to_string())?;
        self.begin_transaction(Edit::ImportAudio);
        let source = self.project.add_audio_source(
            name.clone(),
            AssetPath::inside(Path::new(auris_io::AUDIO_DIR).join(filename)),
            buffer.frame_count() as u64,
            buffer.sample_rate(),
            buffer.channel_count(),
        );
        let metadata = self
            .project
            .audio_sources
            .get_mut(&source)
            .expect("new source");
        metadata.byte_size = bytes;
        metadata.provenance = provenance;
        let track = self.project.add_audio_track(&name);
        let Some(clip) = self.project.add_audio_clip(track, source, start) else {
            self.revert_transaction();
            let _ = std::fs::remove_file(path);
            return Err("Could not place audio clip".into());
        };
        self.install_prepared_audio(source, prepared);
        self.end_transaction();
        self.invalidate_graph();
        Ok(serde_json::json!({"track":track.0,"clip":clip.0,"source":source.0,"revision":self.agent_document_revision()?}).to_string())
    }

    /// Writes the open document's instrument tracks as a Standard MIDI File.
    ///
    /// Returns how many notes were written. What a `.mid` has nowhere to put — audio tracks, the
    /// mixer, the automation — is left behind, and the instrument travels only as the General
    /// MIDI program the built-in voices table names for it; see [`auris_io::midi`] for the whole
    /// list.
    pub fn export_midi(&self, path: &Path) -> Result<usize, SessionError> {
        Ok(auris_io::write_midi_file(
            path,
            &self.project,
            gm_programs(),
        )?)
    }

    /// Captures the open document for a worker-side MIDI export.
    pub fn begin_midi_export(&self, path: &Path) -> MidiExportJob {
        MidiExportJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            path: path.to_path_buf(),
            project: self.project.clone(),
        }
    }

    /// Publishes a worker export if it still belongs to this unchanged, uncancelled command.
    ///
    /// `Ok(None)` means the result became stale or cancellation won before the commit. In either
    /// case dropping the private sibling leaves an existing destination byte-for-byte unchanged.
    /// A publication failure is returned and likewise keeps the previous destination intact.
    pub fn continue_midi_export(
        &self,
        result: MidiExportResult,
        cancelled: &AtomicBool,
    ) -> Result<Option<MidiExportReport>, SessionError> {
        if cancelled.load(Ordering::Relaxed)
            || !Arc::ptr_eq(&self.registry, &result.owner)
            || self.revision != result.revision
        {
            return Ok(None);
        }
        let report = MidiExportReport {
            path: result.path,
            notes: result.staged.notes(),
            duration_ticks: result.staged.duration_ticks(),
            ticks_per_quarter: result.staged.ticks_per_quarter(),
            duration_seconds: result.staged.duration_seconds(),
        };
        result.staged.publish()?;
        Ok(Some(report))
    }

    /// The folder relative asset paths resolve against.
    ///
    /// Before the user chooses a permanent project path this is the session's private working
    /// folder. Generated vocals, recordings and imported assets can therefore be used immediately;
    /// [`Self::save_as`] later collects them into the chosen project folder. Use [`Self::path`]
    /// when the distinction between a saved and an unsaved document matters.
    pub fn project_folder(&self) -> Option<&Path> {
        self.path
            .as_deref()
            .and_then(auris_io::project_folder)
            .or_else(|| Some(self.work_dir.path()))
    }

    /// The build that saved the open document, when it was not this one.
    ///
    /// `None` for a document this build saved, and for one never saved at all. `Some("")` is a
    /// file from before the record existed — an older build by definition, just one that left no
    /// name. This is the cue for the door-side note the guide's contract asks for: the text of
    /// this document is exactly as saved, but regenerating any of it is a redraw in the current
    /// composer's style, so a take worth keeping wants freezing before the button.
    pub fn saved_by_another_build(&self) -> Option<&str> {
        self.path.as_ref()?;
        let stored = self.project.saved_by.as_str();
        (stored != env!("CARGO_PKG_VERSION")).then_some(stored)
    }

    /// Opens a project file.
    ///
    /// Returns the files that could not be found — audio and SoundFonts alike — each with the
    /// tracks that play it. The project still opens; those tracks are silent until the files come
    /// back, which is far friendlier than refusing to open a session because one sample moved.
    /// A font is in the list only when a track plays it: every project names each font that was
    /// in the library when it was saved, and the absence of one nothing plays costs the song
    /// nothing.
    ///
    /// A file that has moved but can still be found is written back into the document under its
    /// new reference, which leaves the project dirty. That is the point: the search happens once,
    /// and saving makes the repair permanent.
    pub fn open(&mut self, path: &Path) -> Result<Vec<MissingAsset>, SessionError> {
        let path = &document_path(path);
        let project = load_project(path)?;
        self.history.clear();
        self.pinned_score = None;
        self.clear_sources();
        self.path = Some(path.to_path_buf());
        self.dirty = false;
        self.mark_saved();
        self.saved_project = project.clone();
        self.saved_edit_project = project.clone();
        // Hosted plugins belong to the document that named them: their slot ids come from it,
        // and this document reusing an id would inherit the old plugin. The loaded *files* are
        // kept — a `.clap` is the same code whichever project is open.
        self.hosted.clear();
        self.vst3.clear();
        // Arms and monitors name bare track ids too. A colliding id in another document must not
        // silently inherit a device binding made for the previous track.
        self.armed.clear();
        self.monitored.clear();
        self.publish_monitors();
        self.close_input_if_idle();
        self.adopt_project(project);
        self.refresh_portable_plugins();

        let missing = self.reload_assets();
        // After the search, not before it. A project saved on another machine names the shipped
        // font at *that* machine's path; the search finds this machine's copy and writes the new
        // path into the document, and only then does the id it already has match the file about
        // to be installed. The other way round, the same font would arrive twice under two ids —
        // and be held in memory twice, which for this font is four hundred megabytes.
        self.install_library_fonts();
        let missing = self.missing_assets(missing);
        self.rebuild_graph();
        // After the rebuild, because a hosted plugin cannot say where its parameters are until it
        // has been placed — and again afterwards when a lane moved, since the graph resolved the
        // lanes to positions that have just changed underneath it.
        if self.realign_automation() {
            self.rebuild_graph();
        }
        // The document was adopted without telling the engine, so the loop it holds is still the
        // one the *previous* project had.
        self.publish_loop();
        Ok(missing)
    }

    /// Captures a project open without reading the document or any of its assets.
    pub fn begin_open_project(&self, path: &Path) -> OpenProjectJob {
        OpenProjectJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            path: document_path(path),
            render_rate: self.engine.sample_rate(),
            plugin_paths: self.plugin_trust.extra().to_vec(),
        }
    }

    /// Applies a worker-loaded project if the originating session is still unchanged.
    ///
    /// `None` is a stale result and leaves all document, history, asset, and path state alone.
    pub fn continue_open_project(
        &mut self,
        result: OpenProjectResult,
    ) -> Option<Vec<MissingAsset>> {
        if !Arc::ptr_eq(&self.registry, &result.owner)
            || self.revision != result.revision
            || self.engine.sample_rate() != result.assets.render_rate
        {
            return None;
        }
        self.history.clear();
        self.pinned_score = None;
        self.clear_sources();
        self.path = Some(result.path);
        self.dirty = false;
        self.mark_saved();
        self.saved_project = result.project.clone();
        self.saved_edit_project = result.project.clone();
        self.hosted.clear();
        self.vst3.clear();
        self.armed.clear();
        self.monitored.clear();
        self.publish_monitors();
        self.close_input_if_idle();
        self.adopt_project(result.project);
        if self.plugin_trust.extra() == result.plugin_paths {
            self.set_portable_plugin_bindings(result.portable_plugins);
        } else {
            self.refresh_portable_plugins();
        }
        let missing = self.install_prepared_assets(result.assets);
        self.install_library_fonts();
        let missing = self.missing_assets(missing);
        self.rebuild_graph();
        if self.realign_automation() {
            self.rebuild_graph();
        }
        self.publish_loop();
        Some(missing)
    }

    /// Writes the document at exactly `path`, without moving or collecting anything.
    ///
    /// The project folder becomes the directory holding `path`, so a caller choosing a fresh
    /// location wants [`Self::save_as`] instead — this one would leave the audio behind.
    pub fn save(&mut self, path: &Path) -> Result<(), SessionError> {
        let path = &document_path(path);
        self.collect_hosted_state()?;
        save_project(path, &mut self.project)?;
        self.remember_sound_scope_before_saving_to(path);
        self.path = Some(path.to_path_buf());
        self.dirty = false;
        let author = self.version_author();
        self.keep_version(author, Reason::Save, "");
        // A blocking save returns with its version on disk, so the caller may move or remove the
        // folder at once. The window saves through `continue_save`, which does not wait.
        self.versions.flush();
        // Every write restarts the autosave clock, so saving by hand postpones the next automatic
        // one rather than being followed by a second write a moment later.
        self.mark_saved();
        Ok(())
    }

    /// Renames a saved document within its current project folder.
    ///
    /// Assets and the undo history stay with the open session. The caller saves any pending
    /// edits first. Another document at the destination is never replaced.
    pub fn rename_saved_document(&mut self, destination: &Path) -> Result<(), SessionError> {
        let source = self.path.clone().ok_or(SessionError::NoPath)?;
        let destination = document_path(destination);
        if source == destination {
            return Ok(());
        }
        if source.parent() != destination.parent() {
            let error = std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a project name must stay inside its current folder",
            );
            return Err(IoError::from_fs(&destination, error).into());
        }
        if self.dirty || self.transaction.is_some() {
            return Err(SessionError::EditInProgress);
        }
        let _lock = project_write_lock(&source)?;
        if load_project(&source)? != self.saved_project {
            return Err(SessionError::ExternalChanges(source));
        }
        if destination
            .try_exists()
            .map_err(|error| IoError::from_fs(&destination, error))?
        {
            return Err(SessionError::WouldReplace(destination));
        }
        std::fs::rename(&source, &destination).map_err(|error| IoError::from_fs(&source, error))?;
        self.path = Some(destination);
        self.mark_saved();
        Ok(())
    }

    /// Saves to a new location, creating the project folder and collecting the audio into it.
    ///
    /// `chosen` is whatever a save dialog returned; the document lands at the path this returns,
    /// which is `chosen` placed in a folder of its own. The audio the project owns is copied in
    /// alongside it, so the folder can afterwards be moved, renamed, copied to another machine or
    /// zipped up and still open.
    ///
    /// SoundFonts outside the folder are left where they are. A font is a library shared by every
    /// project that uses it, and a copy per project would cost gigabytes to save a path;
    /// [`Self::collect_assets`] is how someone archiving a project asks for those too. A font
    /// already *inside* the folder is a file this project owns like any other, and travels.
    /// Project-local VOICEVOX connections and imported project voice banks also travel.
    /// Shared library banks keep their absolute entry path.
    pub fn save_as(&mut self, chosen: &Path) -> Result<SaveReport, SessionError> {
        let result = self
            .begin_save_as(chosen)?
            .run(&AtomicBool::new(false))?
            .expect("a local save is not cancelled");
        let report = self
            .continue_save(result)
            .expect("a local save keeps the same session identity and revision");
        self.versions.flush();
        report
    }

    /// [`Self::save_as`] with the replacement already agreed to.
    ///
    /// For a host that has shown the user which project is about to be overwritten and been told
    /// to go ahead. Nothing else differs.
    pub fn save_as_replacing(&mut self, chosen: &Path) -> Result<SaveReport, SessionError> {
        let result = self
            .begin_save_as_replacing(chosen)?
            .run(&AtomicBool::new(false))?
            .expect("a local save is not cancelled");
        let report = self
            .continue_save(result)
            .expect("a local save keeps the same session identity and revision");
        self.versions.flush();
        report
    }

    /// Captures a Save As request without touching its destination.
    pub fn begin_save_as(&mut self, chosen: &Path) -> Result<SaveJob, SessionError> {
        self.begin_save_as_with_policy(chosen, SaveAsPolicy::RefuseReplacement)
    }

    /// Captures a confirmed replacement Save As request without touching its destination.
    pub fn begin_save_as_replacing(&mut self, chosen: &Path) -> Result<SaveJob, SessionError> {
        self.begin_save_as_with_policy(chosen, SaveAsPolicy::Replace)
    }

    fn begin_save_as_with_policy(
        &mut self,
        chosen: &Path,
        policy: SaveAsPolicy,
    ) -> Result<SaveJob, SessionError> {
        let document = document_in_folder(chosen);
        self.collect_hosted_state()?;
        // Resolve before the document moves: an `Inside` reference read against the new folder
        // would point at a file that has not been copied there yet.
        let audio = self
            .project
            .audio_sources
            .values()
            .map(|source| (source.id, source.path.resolve(self.project_folder())))
            .collect();
        // A font is left where it lies, and an external one stays external — Save As is not the
        // archiving opt-in. But a font that is already `Inside` lives in the *old* folder, and
        // carrying its reference across unchanged would leave the copy naming a file that is not
        // there: the save would report success, playback here would go on sounding from the
        // samples already in memory, and every track on that font would open silent elsewhere.
        let fonts = self
            .project
            .soundfonts
            .values()
            .filter(|font| font.path.is_inside())
            .map(|font| (font.id, font.path.resolve(self.project_folder())))
            .collect();
        let mut project = self.project.clone();
        let mut voices = Vec::new();
        let mut voice_banks = Vec::new();
        let original_folder = self.project_folder();
        let same_folder = auris_io::project_folder(&document) == original_folder;
        for track in &mut project.tracks {
            let Some(voice) = track
                .kind
                .as_singer_mut()
                .and_then(|singer| singer.voice.as_mut())
            else {
                continue;
            };
            if !voice.path.is_inside() {
                continue;
            }
            let Some(original) = voice.path.resolve(self.project_folder()) else {
                continue;
            };
            if auris_singer::BackendKind::from_path(&original)
                == Some(auris_singer::BackendKind::Voicevox)
            {
                voices.push(VoiceAssetCopy {
                    track: track.id,
                    from: original.clone(),
                    stored: voice.path.clone(),
                });
            } else if same_folder {
                continue;
            } else if original_folder.is_some_and(|folder| is_managed_entry(&original, folder)) {
                voice_banks.push(VoiceAssetCopy {
                    track: track.id,
                    from: original.clone(),
                    stored: voice.path.clone(),
                });
            }
            // Resolve against the old folder before moving. This also leaves a useful
            // reference behind when copying a connection fails.
            voice.path = AssetPath::external(original);
        }
        Ok(SaveJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            original_path: self.path.clone(),
            document,
            project,
            saved_project: self.saved_project.clone(),
            had_disk_fingerprint: self.disk_fingerprint.is_some(),
            policy,
            collect_assets: true,
            audio,
            fonts,
            voices,
            voice_banks,
            workspace_from: self.project_folder().map(Path::to_path_buf),
            include_workspace: true,
            author: self.version_author(),
        })
    }

    /// Saves to the path the project was last saved to or opened from.
    pub fn save_in_place(&mut self) -> Result<(), SessionError> {
        let result = self
            .begin_save_in_place()?
            .run(&AtomicBool::new(false))?
            .expect("a local save is not cancelled");
        let report = self
            .continue_save(result)
            .expect("a local save keeps the same session identity and revision");
        self.versions.flush();
        report.map(drop)
    }

    /// Captures an in-place Save without reading or writing its document.
    pub fn begin_save_in_place(&mut self) -> Result<SaveJob, SessionError> {
        let document = self.path.clone().ok_or(SessionError::NoPath)?;
        self.collect_hosted_state()?;
        Ok(SaveJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            original_path: self.path.clone(),
            document,
            project: self.project.clone(),
            saved_project: self.saved_project.clone(),
            had_disk_fingerprint: self.disk_fingerprint.is_some(),
            policy: SaveAsPolicy::RefuseReplacement,
            collect_assets: false,
            audio: Vec::new(),
            fonts: Vec::new(),
            voices: Vec::new(),
            voice_banks: Vec::new(),
            workspace_from: None,
            include_workspace: true,
            author: self.version_author(),
        })
    }

    /// Publishes and adopts a prepared save if its originating document is still unchanged.
    ///
    /// `None` is stale. In that case the staged document is dropped and the visible destination
    /// remains untouched.
    pub fn continue_save(
        &mut self,
        result: SaveResult,
    ) -> Option<Result<SaveReport, SessionError>> {
        if !Arc::ptr_eq(&self.registry, &result.owner)
            || self.revision != result.revision
            || self.path != result.original_path
        {
            return None;
        }
        let SaveResult {
            document,
            project,
            uncollected,
            voice_banks,
            replaced,
            history_from,
            author,
            staged_document,
            _lock,
            disk_stamp,
            disk_fingerprint,
            ..
        } = result;
        if let Err(error) = staged_document.publish() {
            return Some(Err(error.into()));
        }
        for bank in voice_banks {
            bank.publish();
        }
        drop(_lock);
        // The history follows the document: carried to a new folder first, then the document
        // replaced if no version held it, then the one just written.
        if let Some(folder) = auris_io::project_folder(&document) {
            if let Some(from) = history_from {
                self.versions.carry(&from, folder);
            }
            if let Some(replaced) = replaced {
                let entry = Entry::new(Author::Person, Reason::Baseline);
                self.versions.record(folder, &replaced, entry);
            }
            self.versions
                .record(folder, &project, Entry::new(author, Reason::Save));
        }

        self.project = project;
        self.remember_sound_scope_before_saving_to(&document);
        self.path = Some(document.clone());
        let cached_fonts: Vec<_> = self
            .project
            .soundfonts
            .values()
            .filter_map(|font| {
                let samples = self.fonts.get(font.id)?;
                let path = font.path.resolve(self.project_folder())?;
                Some((path, samples))
            })
            .collect();
        for (path, samples) in cached_fonts {
            self.cache_font(&path, samples, false);
        }
        self.dirty = false;
        self.mark_saved_from_worker(disk_stamp, disk_fingerprint);
        Some(Ok(SaveReport {
            document,
            uncollected,
        }))
    }

    /// Accepts the open document's disk version as one undoable edit.
    ///
    /// Local unsaved changes remain on the undo stack. Callers should offer this explicitly
    /// when the window is dirty; an active gesture is always refused. Missing assets are
    /// reported exactly as by [`Self::open`].
    pub fn reload_external_changes(&mut self) -> Result<Vec<MissingAsset>, SessionError> {
        if self.transaction.is_some() {
            return Err(SessionError::EditInProgress);
        }
        let path = self.path.clone().ok_or(SessionError::NoPath)?;
        let project = load_project(&path)?;
        if project == self.project {
            self.mark_saved();
            self.dirty = false;
            return Ok(Vec::new());
        }
        self.record(crate::Edit::ExternalChanges);
        let saved = project.clone();
        self.saved_edit_project = saved.clone();
        let missing = self.replace_external_project(project);
        let saved_edit = self.saved_edit_project.clone();
        self.mark_saved();
        self.saved_project = saved;
        self.saved_edit_project = saved_edit;
        self.dirty = self.project != self.saved_edit_project;
        Ok(missing)
    }

    /// Rebuilds file-backed state while keeping assets referenced by older undo entries alive.
    pub(super) fn replace_external_project(&mut self, project: Project) -> Vec<MissingAsset> {
        self.hosted.clear();
        self.vst3.clear();
        self.adopt_project(project);
        self.refresh_portable_plugins();
        let missing = self.reload_assets();
        self.install_library_fonts();
        let missing = self.missing_assets(missing);
        self.rebuild_graph();
        if self.realign_automation() {
            self.rebuild_graph();
        }
        self.publish_loop();
        missing
    }

    /// Copies every loaded asset the project refers to into its folder, however large.
    ///
    /// The command for archiving a project or sending it to someone else: afterwards the folder
    /// holds everything, and nothing outside it is needed to open the project. Explicit rather
    /// than automatic because a SoundFont library runs to hundreds of megabytes per font, and
    /// paying that on every save to shorten a path nobody reads would be a poor trade.
    ///
    /// Returns how many files were copied in. Anything already inside is left alone, so running
    /// this twice costs a directory listing. A reference that did not decode as the audio or
    /// SoundFont it claims to be is left outside; a document received from elsewhere is not
    /// authority to copy an arbitrary local file into an archive.
    ///
    /// A file that cannot be copied is skipped and the first failure reported *after* every
    /// other file has had its attempt — missing assets are reported, never fatal, and what was
    /// copied stays copied and marked unsaved. A retry adopts what already landed.
    pub fn collect_assets(&mut self) -> Result<usize, SessionError> {
        // Each copy below finds the folder for itself. This is here so that a project which has
        // never been saved is told so, rather than being handed a cheerful `Ok(0)` for having
        // collected nothing into nowhere.
        if self.path.is_none() {
            return Err(SessionError::NoPath);
        }

        let sources: Vec<(SourceId, Option<PathBuf>)> = self
            .project
            .audio_sources
            .values()
            .filter(|source| !source.path.is_inside() && self.bank.get(source.id).is_some())
            .map(|source| (source.id, source.path.resolve(None)))
            .collect();
        let fonts: Vec<(SoundFontId, Option<PathBuf>)> = self
            .project
            .soundfonts
            .values()
            .filter(|font| !font.path.is_inside() && self.fonts.contains(font.id))
            .map(|font| (font.id, font.path.resolve(None)))
            .collect();

        let mut collected = 0;
        let mut failed: Option<SessionError> = None;
        for (id, from) in sources {
            let Some(from) = from else { continue };
            match self.collect_source(id, &from) {
                Ok(()) => collected += 1,
                // Aborting here used to leave the rest uncopied and — worse — the documents
                // already rewritten to `Inside` unmarked, so a clean-looking session disagreed
                // with its own file.
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        for (id, from) in fonts {
            let Some(from) = from else { continue };
            match self.collect_font(id, &from) {
                Ok(()) => collected += 1,
                Err(error) => failed = failed.or(Some(error)),
            }
        }

        if collected > 0 {
            self.dirty = true;
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(collected),
        }
    }

    /// Captures the external loaded assets that an archive command needs to copy.
    pub fn begin_collect_assets(&self) -> Result<CollectAssetsJob, SessionError> {
        if self.path.is_none() {
            return Err(SessionError::NoPath);
        }
        let folder = self
            .project_folder()
            .map(Path::to_path_buf)
            .ok_or(SessionError::NoPath)?;
        let sources = self
            .project
            .audio_sources
            .values()
            .filter(|source| !source.path.is_inside() && self.bank.get(source.id).is_some())
            .filter_map(|source| source.path.resolve(None).map(|path| (source.id, path)))
            .collect();
        let fonts = self
            .project
            .soundfonts
            .values()
            .filter(|font| !font.path.is_inside() && self.fonts.contains(font.id))
            .filter_map(|font| font.path.resolve(None).map(|path| (font.id, path)))
            .collect();
        Ok(CollectAssetsJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            folder,
            sources,
            fonts,
        })
    }

    /// Adopts worker copies when the document still matches the capture.
    ///
    /// The outer `None` is stale. The inner error is the first failed copy after every successful
    /// reference has been made durable in the in-memory document, matching [`Self::collect_assets`].
    pub fn continue_collect_assets(
        &mut self,
        result: CollectAssetsResult,
    ) -> Option<Result<usize, SessionError>> {
        if !Arc::ptr_eq(&self.registry, &result.owner) || self.revision != result.revision {
            return None;
        }
        let CollectAssetsResult {
            folder,
            copied_sources,
            copied_fonts,
            failed,
            ..
        } = result;
        let mut collected = 0;
        for (id, from, name) in copied_sources {
            if let Some(source) = self.project.audio_sources.get_mut(&id) {
                source.path = AssetPath::inside(Path::new(auris_io::AUDIO_DIR).join(name));
                source.byte_size = byte_size(&from);
                collected += 1;
            }
        }
        for (id, _from, name) in copied_fonts {
            let collected_path = Path::new(auris_io::AUDIO_DIR).join(name);
            if let Some(font) = self.project.soundfonts.get_mut(&id) {
                font.path = AssetPath::inside(&collected_path);
                collected += 1;
            }
            if let Some(samples) = self.fonts.get(id) {
                self.cache_font(&folder.join(&collected_path), samples, false);
            }
        }
        if collected > 0 {
            self.revision = self.revision.wrapping_add(1);
            self.dirty = true;
        }
        Some(match failed {
            Some(error) => Err(error),
            None => Ok(collected),
        })
    }

    /// Imports an audio file, adds a track for it and places a clip at `start`.
    ///
    /// The file is copied into the project folder, so the song owns its own audio from the
    /// moment it is imported. A project that has not been saved yet has no folder to copy into
    /// and refers to the file where it lies; saving picks it up.
    pub fn import_audio(&mut self, path: &Path, start: Ticks) -> Result<ClipId, SessionError> {
        let buffer = decode_audio(path, self.project.sample_rate)?;
        self.place_audio(path, buffer, start)
    }

    /// Puts audio that has already been decoded on a track of its own, with a clip at `start`.
    ///
    /// [`Self::import_audio`]'s other half — everything it does that needs the document, and so
    /// everything that has to happen on the thread holding the session. `path` is still wanted
    /// here: it names the track and the source, and it is what the document refers to until the
    /// project has a folder to copy the file into.
    ///
    /// The buffer is expected at the project's sample rate, which is what [`decode_audio`] was
    /// given it for — and is read again here, because the whole point of the split is that
    /// something else can happen in between. A document whose rate moved while its audio was
    /// being decoded gets the decode again rather than a track playing at the wrong pitch; it
    /// costs a re-read of a file that is still warm, and only in the case that used to be
    /// impossible.
    pub fn place_audio(
        &mut self,
        path: &Path,
        buffer: AudioBuffer,
        start: Ticks,
    ) -> Result<ClipId, SessionError> {
        let buffer = match buffer.sample_rate() == self.project.sample_rate {
            true => buffer,
            false => decode_audio(path, self.project.sample_rate)?,
        };
        self.record(Edit::ImportAudio);
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "Audio".to_string());
        let source = self.project.add_audio_source(
            name.clone(),
            AssetPath::external(path),
            buffer.frame_count() as u64,
            buffer.sample_rate(),
            buffer.channel_count(),
        );
        // Written down now rather than after the copy below, because the copy is the branch that
        // may not happen: a project with no folder yet keeps pointing at the file where it lies,
        // and that reference is the one most likely to need finding again later.
        self.record_source_size(source, path);
        // A failure to copy is not a failure to import: the audio decoded, and referring to it
        // where it lies is exactly what an unsaved project does anyway.
        // The private working folder is for files this session creates. Imported audio remains
        // external until the user has chosen a permanent project folder, so Save As can apply the
        // normal collection policy and plain `save` keeps its deliberately low-level contract.
        let has_folder = self.path.is_some();
        if has_folder && let Err(error) = self.collect_source(source, path) {
            log::warn!("could not collect {}: {error}", path.display());
        }
        let track = self.project.add_audio_track(name);
        let clip = self
            .project
            .add_audio_clip(track, source, start.max_zero())
            .ok_or(SessionError::UnknownTrack(track.0))?;
        self.install_source(source, Arc::new(buffer));
        self.invalidate_graph();
        Ok(clip)
    }

    /// Imports a SoundFont into the application library and makes it available to every track.
    ///
    /// A session with a library places the file on the library's shelf — a hard link where the
    /// filesystem allows one, a copy where it does not — and the document names the placed file,
    /// so the song goes on playing after the folder the font was picked from has been emptied.
    /// That is one copy for the installation, not one for each project; see [`Self::save_as`]
    /// for why a project does not take its own. A session without a library refers to the file
    /// where it lies. Either way the document records the path and the size that tells the font
    /// which moved from a different one wearing its name.
    ///
    /// Importing the same file twice returns the id it already has, so a second attempt costs
    /// nothing and, more to the point, does not put a second copy of a very large object in
    /// memory. Nothing is heard until a track is pointed at one of its presets with
    /// [`Self::set_track_preset`].
    pub fn import_soundfont(&mut self, path: &Path) -> Result<SoundFontId, SessionError> {
        let font = read_soundfont(path)?;
        self.install_soundfont(path, font)
    }

    /// Puts a SoundFont that has already been read into the document's library.
    ///
    /// [`Self::import_soundfont`]'s other half, split from the read for [`Self::place_audio`]'s
    /// reason. Everything that makes re-importing cheap is here rather than in the read, so a
    /// frontend cannot skip it: a font the document already knows is not an undo step, and the
    /// samples are replaced rather than added to.
    pub fn install_soundfont(
        &mut self,
        path: &Path,
        font: LoadedFont,
    ) -> Result<SoundFontId, SessionError> {
        let LoadedFont(font, placed) = font;
        let name = font_name(&font, path);
        if let Some(library) = &self.soundfont_library {
            // Persist before changing the live library: a failed write must not report a
            // successful import that will disappear on the next launch.
            let entry = crate::library::soundfonts::register(
                library,
                placed.as_deref().unwrap_or(path),
                name,
            )?;
            let id = self.adopt_loaded_library_font(&entry.path, font);
            if let Some(directory) = entry.path.parent() {
                self.recover_fonts_from(directory);
            }
            self.revision = self.revision.wrapping_add(1);
            self.rebuild_graph();
            return Ok(id);
        }
        let id = match self.project.soundfont_at(self.project_folder(), path) {
            Some(existing) => existing,
            None => {
                // Only a font the document does not know is an edit. Re-importing a known one
                // reloads its samples — which changes what is heard, not what is saved — and a
                // step for it would clear the redo stack over a document that did not move.
                self.record(Edit::ImportSoundFont);
                self.project
                    .add_soundfont(name, AssetPath::external(path), byte_size(path))
            }
        };
        self.cache_font(path, Arc::clone(&font), false);
        self.fonts.insert(id, font);
        // Fonts the document names but could not find may well be siblings of the one that was
        // just located by hand. Fixing one is then enough to fix the rest.
        if let Some(directory) = path.parent() {
            self.recover_fonts_from(directory);
        }
        // A track already naming this font — one whose file was missing when the project
        // opened, and which the user has just gone and found — starts sounding again.
        self.invalidate_graph();
        Ok(id)
    }

    /// Makes an already-read built-in SoundFont available without recording a user edit.
    ///
    /// A background download can finish during a gesture or after Undo. Its library reference
    /// therefore joins every undo/redo snapshot and the gesture's starting state as well as the
    /// current document. The dirty flag is preserved, and loaded samples are cached for later
    /// documents. A missing reference with the same filename and size keeps its existing id.
    pub fn install_shipped_soundfont(&mut self, path: &Path, font: LoadedFont) -> SoundFontId {
        let id = self.adopt_loaded_library_font(path, font.0);
        self.revision = self.revision.wrapping_add(1);
        // Rebuild even during a gesture: ending an otherwise unchanged gesture discards its
        // deferred rebuild, but this font can restore an already-playing track immediately.
        self.rebuild_graph();
        id
    }

    /// Shares library availability with snapshots; the caller decides when to rebuild.
    fn adopt_loaded_library_font(&mut self, path: &Path, font: Arc<SoundFont>) -> SoundFontId {
        self.cache_font(path, Arc::clone(&font), true);
        let name = font_name(&font, path);
        let size = byte_size(path);
        self.adopt_library_reference(path, &name, size, Some(&font))
    }

    /// Adds availability to every history branch, reserving ids above all of them.
    fn adopt_library_reference(
        &mut self,
        path: &Path,
        name: &str,
        size: u64,
        samples: Option<&Arc<SoundFont>>,
    ) -> SoundFontId {
        let folder = self.project_folder().map(Path::to_path_buf);

        // Reserve above every branch, including Redo: the live counter may have gone backwards
        // with Undo. Probing a clone leaves every document's allocation state untouched.
        let mut next = self.project.clone().next_effect_slot_id().0;
        let mut inspect = |project: &mut Project| {
            next = next.max(project.clone().next_effect_slot_id().0);
        };
        self.history.for_each_project_mut(&mut inspect);
        inspect(&mut self.saved_edit_project);
        if let Some(transaction) = &mut self.transaction {
            inspect(&mut transaction.before);
        }
        let reserve = SoundFontId(next);
        let install = |project: &mut Project| {
            install_library_reference(project, folder.as_deref(), path, name, size, reserve)
        };
        let ids = install(&mut self.project);
        if let Some(samples) = samples {
            for id in &ids {
                self.fonts.insert(*id, Arc::clone(samples));
            }
        }
        self.history.for_each_project_mut(|project| {
            install(project);
        });
        install(&mut self.saved_edit_project);
        if let Some(transaction) = &mut self.transaction {
            install(&mut transaction.before);
        }
        ids[0]
    }

    /// Puts shared and shipped SoundFonts into the document, so their sounds are in
    /// the library from the moment a project opens.
    ///
    /// Called wherever a document is created or opened rather than once at start-up, because a
    /// document is what holds the reference and every new one needs its own.
    ///
    /// Not an edit. The built-in instruments are not in the history either, and for the same
    /// reason: they are what this installation *has*, not something the user did. So no undo step
    /// is recorded, the dirty flag is left exactly as it was, and a new document that has only
    /// ever been looked at still counts as unmodified.
    ///
    /// A font already in the document under the same path keeps its id, which is what makes this
    /// safe on a project that was saved with one.
    ///
    /// Only files already available on disk are read here. A font acquired later arrives through
    /// [`Self::install_shipped_soundfont`].
    ///
    /// The graph is not rebuilt here: every caller rebuilds once afterwards, and a second rebuild
    /// straight after the first loads each hosted plugin again, because the first graph still holds
    /// the instances it was given — two Surge XTs added over half a second to opening a song.
    pub(super) fn install_library_fonts(&mut self) {
        let dirty = self.dirty;
        if self.shipped_library {
            for (font, path) in crate::library::installed_fonts() {
                if self.adopt_font(&path).is_none() {
                    log::warn!("could not read the shipped {}", font.name);
                }
            }
        }
        if let Some(library) = self.soundfont_library.clone() {
            match crate::library::soundfonts::read(&library) {
                Ok(fonts) => {
                    let listed: Vec<PathBuf> = fonts.iter().map(|font| font.path.clone()).collect();
                    self.drop_unlisted_fonts(&listed);
                    for font in fonts {
                        if self.adopt_font(&font.path).is_none() {
                            self.adopt_library_reference(
                                &font.path,
                                &font.name,
                                font.byte_size,
                                None,
                            );
                        }
                    }
                }
                Err(error) => log::warn!("{error}"),
            }
        }
        self.dirty = dirty;
    }

    /// Reads a library font into the document without recording an edit.
    ///
    /// The samples are cached by path in `font_cache`, so the second call — after a
    /// **File → New**, which empties the id-keyed bank — costs a map lookup rather than two
    /// hundred megabytes of file.
    pub(super) fn adopt_font(&mut self, path: &Path) -> Option<SoundFontId> {
        let font = self.library_font_data(path)?;
        Some(self.adopt_loaded_library_font(path, font))
    }

    /// A library font's samples, read from the file the first time and cached after that.
    fn library_font_data(&mut self, path: &Path) -> Option<Arc<SoundFont>> {
        if let Some(font) = self.font_cache.get(path) {
            return Some(Arc::clone(&font.samples));
        }
        let font = match shared_library_font(path) {
            Ok(font) => font,
            Err(error) => {
                log::warn!("{}: {error}", path.display());
                self.font_errors.insert(path.to_path_buf(), error);
                return None;
            }
        };
        self.font_errors.remove(path);
        self.cache_font(path, Arc::clone(&font), true);
        Some(font)
    }

    /// Why the font a document names has no sounds in this session, or `None` when it has them.
    pub fn soundfont_load_error(&self, id: SoundFontId) -> Option<String> {
        if self.fonts.contains(id) {
            return None;
        }
        let reference = self.project.soundfonts.get(&id)?;
        let Some(path) = reference.path.resolve(self.project_folder()) else {
            return Some(format!(
                "SoundFont \"{}\" has no file location this project can resolve",
                reference.name
            ));
        };
        let reason =
            self.font_errors
                .get(&path)
                .cloned()
                .unwrap_or_else(|| match path.try_exists() {
                    Ok(true) => "the file exists but was not loaded".to_string(),
                    Ok(false) => "the file does not exist".to_string(),
                    Err(error) => error.to_string(),
                });
        Some(format!(
            "SoundFont \"{}\" (font {}, {}) is not loaded, so none of its sounds can be used: {reason}",
            reference.name,
            id.0,
            path.display()
        ))
    }

    /// Keeps the file identity alongside an id that a different history branch may reuse.
    pub(super) fn cache_font(&mut self, path: &Path, samples: Arc<SoundFont>, shared: bool) {
        let shared = shared || self.font_cache.get(path).is_some_and(|font| font.shared);
        self.font_cache
            .insert(path.to_path_buf(), CachedFont { samples, shared });
    }

    /// Restores the current snapshot's font identities before its graph is rebuilt.
    pub(super) fn restore_cached_fonts(&mut self) {
        for reference in self.project.soundfonts.values() {
            let Some(path) = reference.path.resolve(self.project_folder()) else {
                continue;
            };
            if let Some(font) = self.font_cache.get(&path).or_else(|| {
                std::fs::canonicalize(&path)
                    .ok()
                    .and_then(|path| self.font_cache.get(&path))
            }) {
                self.fonts.insert(reference.id, Arc::clone(&font.samples));
            } else {
                self.fonts.remove(reference.id);
            }
        }
    }

    /// The same font, into the document that is already open.
    ///
    /// [`Self::accompany`] is the caller: it adds parts *beside* what a person has written rather
    /// than replacing the document, so its tracks need a font the open project names. Through
    /// [`Self::adopt_font`], so pressing it twice finds the font already there instead of writing
    /// a second reference to the same two hundred megabytes.
    pub(super) fn adopt_general_midi_here(&mut self) -> Option<SoundFontId> {
        if !self.shipped_library {
            return None;
        }
        let font = crate::library::shipped(crate::library::GENERAL_MIDI)?;
        let path = crate::library::installed(font)?;
        self.adopt_font(&path)
    }

    /// Every SoundFont the project knows about, whether or not its file is still there.
    pub fn soundfonts(&self) -> impl Iterator<Item = &SoundFontRef> {
        self.project.soundfonts.values()
    }

    /// `true` when a font's samples are actually in memory, so a track naming it will sound.
    pub fn soundfont_is_loaded(&self, id: SoundFontId) -> bool {
        self.fonts.contains(id)
    }

    /// How many sounds an imported font offers, without building the list.
    pub fn soundfont_preset_count(&self, id: SoundFontId) -> usize {
        self.fonts
            .get(id)
            .map(|font| preset_count(&font))
            .unwrap_or(0)
    }

    /// What the sound a track plays is called in its font, for a label beside the track.
    ///
    /// `None` when the track plays no SoundFont sound, or names one its font — missing, unread
    /// or simply without that bank and patch — cannot put a name to. That is the same set of
    /// tracks [`Self::playback_readiness`] reports as
    /// [`MissingSoundfont`](crate::prelude::PlaybackState::MissingSoundfont), and a frontend should say
    /// so rather than show a name that will not play.
    pub fn track_preset_name(&self, track: TrackId) -> Option<String> {
        let preset = self.track_preset(track)?;
        let font = self.fonts.get(preset.font)?;
        preset_name(&font, preset.bank, preset.patch).filter(|name| !name.is_empty())
    }

    /// Every sound one imported font offers, in bank and patch order.
    ///
    /// Empty for a font whose file could not be read, which is the same thing a font with no
    /// presets would give — and a library showing nothing under a name is already the message.
    pub fn soundfont_presets(&self, id: SoundFontId) -> Vec<SoundFontPreset> {
        self.fonts
            .get(id)
            .map(|font| presets(&font))
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SaveAsPolicy {
    RefuseReplacement,
    Replace,
}

fn rebase_curve(points: &[CurvePoint], first: Ticks, last: Ticks) -> Vec<CurvePoint> {
    let mut rebased: Vec<_> = points
        .iter()
        .filter(|point| point.at >= first && point.at <= last)
        .map(|point| CurvePoint {
            at: point.at - first,
            ..*point
        })
        .collect();
    // Curves are channel state. Carry the latest value before the first note into the clip when
    // no point exists exactly at that note.
    if !rebased.iter().any(|point| point.at == Ticks::ZERO)
        && let Some(point) = points
            .iter()
            .filter(|point| point.at < first)
            .max_by_key(|point| point.at)
    {
        rebased.insert(
            0,
            CurvePoint {
                at: Ticks::ZERO,
                value: point.value,
            },
        );
    }
    rebased
}

/// Adds library availability to one snapshot while preserving references the document owns.
fn install_library_reference(
    project: &mut Project,
    folder: Option<&Path>,
    path: &Path,
    name: &str,
    size: u64,
    reserve: SoundFontId,
) -> Vec<SoundFontId> {
    let mut ids = Vec::new();
    for reference in project.soundfonts.values_mut() {
        let resolved = reference.path.resolve(folder);
        if resolved
            .as_deref()
            .is_some_and(|file| same_font_file(file, path))
        {
            ids.push(reference.id);
        } else if reference.path.file_name() == path.file_name()
            && path.is_file()
            && match resolved.filter(|file| file.is_file()) {
                // Gone from where the document says: the recorded size is the only fingerprint.
                None => reference.byte_size == 0 || reference.byte_size == size,
                // Still there, outside the project: the file the library placed this font from,
                // or a document written before fonts were placed. It is re-aimed at the library's
                // copy, which is the one that will still be there. A font the project collected
                // is its own and keeps its reference.
                Some(file) => !reference.path.is_inside() && byte_size(&file) == size,
            }
        {
            reference.path = AssetPath::external(path);
            reference.byte_size = size;
            ids.push(reference.id);
        }
    }
    if ids.is_empty() {
        project.soundfonts.insert(
            reserve,
            SoundFontRef {
                id: reserve,
                name: name.to_string(),
                path: AssetPath::external(path),
                byte_size: size,
            },
        );
        project.repair_id_counter();
        ids.push(reserve);
    }
    ids
}

/// Recognises existing project references written before library paths were canonicalised.
pub(super) fn same_font_file(left: &Path, right: &Path) -> bool {
    left == right
        || std::fs::canonicalize(left)
            .ok()
            .zip(std::fs::canonicalize(right).ok())
            .is_some_and(|(left, right)| left == right)
}

/// How long a saving thread waits between attempts on another process's lock.
///
/// Fifty milliseconds. Short enough that a cancel is answered while the dialog that asked for it
/// is still closing, long enough that waiting out a large save next door costs nothing anyone
/// could measure.
const WRITE_LOCK_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// Opens the lock file beside a document, without taking the lock.
/// The document path a session keeps: `path` made absolute against the current directory.
///
/// A bare file name has no directory part, so [`auris_io::project_folder`] cannot name its folder
/// and [`Session::project_folder`] would fall back to the session's private working folder —
/// which is how `auris render Song.auris`, typed inside the project folder, used to report every
/// take in `Audio/` as missing and render the song without them. Anchoring the path once, at the
/// door, also keeps the folder the same if the process later changes directory. Nothing is
/// touched on disk; when the current directory cannot be read the path is kept as given.
fn document_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn open_write_lock_file(path: &Path) -> Result<(PathBuf, std::fs::File), SessionError> {
    let folder = path.parent().ok_or(SessionError::NoPath)?;
    let lock_path = folder.join(".auris-write.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|error| IoError::from_fs(&lock_path, error))?;
    Ok((lock_path, file))
}

/// Serialises cooperating writers across processes, including the optimistic disk check.
///
/// Blocking, for a caller with nothing to cancel. A caller that can be cancelled wants
/// [`project_write_lock_until`] instead.
pub(super) fn project_write_lock(path: &Path) -> Result<std::fs::File, SessionError> {
    let (lock_path, file) = open_write_lock_file(path)?;
    file.lock()
        .map_err(|error| IoError::from_fs(&lock_path, error))?;
    Ok(file)
}

/// [`project_write_lock`], but answering `cancelled` while another process holds it.
///
/// `None` when the flag was set before the lock could be taken.
///
/// Polled rather than blocking. [`SaveJob::run`] is built around cancellation and checks the flag
/// on either side of taking this lock — but a blocking `lock()` cannot be interrupted, so a
/// second Auris holding it left the save hanging on the worker with the flag going unread: the
/// window stayed responsive, the save never finished, and Cancel did nothing. `try_lock` in a
/// loop is how `autosave` and `workshop` already take theirs.
pub(super) fn project_write_lock_until(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<std::fs::File>, SessionError> {
    let (lock_path, file) = open_write_lock_file(path)?;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(WRITE_LOCK_POLL),
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(IoError::from_fs(&lock_path, error).into());
            }
        }
    }
}

/// Library fonts already decoded by any session in this process, by path.
///
/// The song workshop runs up to three composer sessions beside the window's own, and every one
/// of them adopts the same library. Without this each would decode its own copy of a font that can
/// be hundreds of megabytes; with it they share one, and it is dropped when the last session
/// holding it lets go. The file's size and modification time guard against a font replaced on
/// disk under the same name.
type SharedFonts = std::collections::HashMap<
    PathBuf,
    (
        u64,
        Option<std::time::SystemTime>,
        std::sync::Weak<SoundFont>,
    ),
>;

static SHARED_LIBRARY_FONTS: std::sync::OnceLock<std::sync::Mutex<SharedFonts>> =
    std::sync::OnceLock::new();

/// Reads a library font, or hands back the copy another session already decoded.
fn shared_library_font(path: &Path) -> Result<Arc<SoundFont>, String> {
    let stamp = std::fs::metadata(path)
        .map(|metadata| (metadata.len(), metadata.modified().ok()))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let shared = SHARED_LIBRARY_FONTS.get_or_init(Default::default);
    if let Ok(mut fonts) = shared.lock() {
        fonts.retain(|_, (_, _, font)| font.strong_count() > 0);
        if let Some(font) = fonts
            .get(path)
            .filter(|(len, modified, _)| (*len, *modified) == stamp)
            .and_then(|(_, _, font)| font.upgrade())
        {
            return Ok(font);
        }
    }
    let font = load_soundfont(path).map_err(|error| error.to_string())?;
    if let Ok(mut fonts) = shared.lock() {
        fonts.insert(
            path.to_path_buf(),
            (stamp.0, stamp.1, Arc::downgrade(&font)),
        );
    }
    Ok(font)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    use super::*;
    use crate::session::fixtures::{Scratch, named_font, session};
    use auris_core::project::TrackKind;
    use auris_io::AUDIO_DIR;

    #[test]
    fn a_bare_document_name_is_anchored_to_the_current_directory() {
        let bare = document_path(std::path::Path::new("Song.auris"));
        assert!(bare.is_absolute());
        assert_eq!(
            bare.parent(),
            Some(std::env::current_dir().unwrap().as_path())
        );
        assert!(
            auris_io::project_folder(&bare).is_some(),
            "a bare name must still have a folder for `Audio/` to resolve against"
        );
        let absolute = std::env::temp_dir().join("Song").join("Song.auris");
        assert_eq!(document_path(&absolute), absolute);
    }

    fn directory_entries(path: &Path) -> Vec<PathBuf> {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        entries
    }

    #[test]
    fn a_held_lock_does_not_make_a_save_uncancellable() {
        // The lock used to be taken with a blocking `lock()`, which cannot be interrupted: with
        // another process holding it, `SaveJob::run` sat inside the call and never read the flag
        // again. The window stayed responsive, the save never finished, and Cancel did nothing.
        let scratch = Scratch::new("cancel-under-a-held-lock");
        let chosen = scratch.join("Held.auris");
        let document = document_in_folder(&chosen);
        std::fs::create_dir_all(document.parent().unwrap()).unwrap();
        let blocker = project_write_lock(&document).expect("the test holds the project lock");

        let cancelled = Arc::new(AtomicBool::new(false));
        let waiting = Arc::new(Barrier::new(2));
        let worker = {
            let cancelled = Arc::clone(&cancelled);
            let waiting = Arc::clone(&waiting);
            let document = document.clone();
            std::thread::spawn(move || {
                waiting.wait();
                project_write_lock_until(&document, &cancelled)
            })
        };

        // Let it reach the lock and find it taken, then cancel while it is still waiting.
        waiting.wait();
        std::thread::sleep(WRITE_LOCK_POLL * 3);
        cancelled.store(true, Ordering::Relaxed);

        let answered = worker.join().expect("the waiting thread finishes");
        assert!(
            matches!(answered, Ok(None)),
            "a cancelled wait should report cancellation, not a lock or an error"
        );
        // The lock was never taken from the holder, which is the other half of the contract.
        drop(blocker);
    }

    #[test]
    fn detached_open_cancels_without_io_and_rejects_a_result_after_an_edit() {
        let scratch = Scratch::new("detached-open-stale");
        let document = scratch.join("Other.auris");
        let mut stored = session();
        stored.add_default_instrument_track("Stored").unwrap();
        stored.save(&document).unwrap();

        let mut live = session();
        live.add_default_instrument_track("Live").unwrap();
        let before_cancel = live.project().clone();
        let cancelled = AtomicBool::new(true);
        assert!(
            live.begin_open_project(&document)
                .run(&cancelled)
                .unwrap()
                .is_none()
        );
        assert_eq!(live.project(), &before_cancel);

        let job = live.begin_open_project(&document);
        live.add_default_instrument_track("Newer live edit")
            .unwrap();
        let edited = live.project().clone();
        let result = std::thread::spawn(move || job.run(&AtomicBool::new(false)))
            .join()
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(live.continue_open_project(result).is_none());
        assert_eq!(live.project(), &edited);
        assert!(
            live.can_undo(),
            "rejecting a stale open erased live history"
        );
    }

    #[test]
    fn detached_save_publishes_only_after_a_current_session_accepts_it() {
        let scratch = Scratch::new("detached-save-stale");
        let chosen = scratch.join("Song.auris");
        let mut live = session();
        live.add_default_instrument_track("Saved baseline").unwrap();
        let document = live.save_as(&chosen).unwrap().document;
        live.add_default_instrument_track("Captured edit").unwrap();
        let before = std::fs::read(&document).unwrap();

        let result = live
            .begin_save_in_place()
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(&document).unwrap(),
            before,
            "the worker must not publish its staged document"
        );

        live.add_default_instrument_track("Newer edit").unwrap();
        assert!(live.continue_save(result).is_none());
        assert_eq!(
            std::fs::read(&document).unwrap(),
            before,
            "rejecting stale work must leave the visible document untouched"
        );
        assert!(live.is_dirty());
    }

    #[test]
    fn detached_save_as_cancellation_does_not_create_a_document() {
        let scratch = Scratch::new("detached-save-cancel");
        let chosen = scratch.join("Cancelled.auris");
        let document = document_in_folder(&chosen);
        let mut live = session();
        live.add_default_instrument_track("Unsaved").unwrap();

        let cancelled = AtomicBool::new(true);
        assert!(
            live.begin_save_as(&chosen)
                .unwrap()
                .run(&cancelled)
                .unwrap()
                .is_none()
        );
        assert!(!document.exists());
        assert!(live.path().is_none());
        assert!(live.is_dirty());
    }

    #[test]
    fn detached_midi_import_rejects_a_result_after_an_edit() {
        let scratch = Scratch::new("detached-midi-stale");
        let midi = scratch.join("Part.mid");
        let mut source = Project::new("Part", 48_000.0);
        let track = source.add_instrument_track("MIDI", "fixture.instrument");
        let clip = source
            .add_midi_clip(track, "MIDI", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        source
            .midi_clip_mut(clip)
            .unwrap()
            .notes
            .push(Note::new(60, Ticks::ZERO, Ticks::QUARTER));
        auris_io::write_midi_file(&midi, &source, gm_programs()).unwrap();

        let mut live = session();
        let job = live.begin_midi_import(&midi).unwrap();
        live.add_default_instrument_track("Edit during import")
            .unwrap();
        let edited = live.project().clone();
        let result = std::thread::spawn(move || job.run(&AtomicBool::new(false)))
            .join()
            .unwrap()
            .unwrap()
            .unwrap();

        assert!(live.continue_midi_import(result).is_none());
        assert_eq!(live.project(), &edited);
        assert!(live.can_undo());
    }

    #[test]
    fn midi_import_expires_discovery_handles_from_the_replaced_unsaved_document() {
        let mut live = session();
        let previous_sound_scope = live.sound_scope.clone();
        let result = MidiImportResult {
            owner: Arc::clone(&live.registry),
            revision: live.revision,
            project: Project::new("Imported", 48_000.0),
            report: MidiReport {
                tracks: 0,
                notes: 0,
                length: Ticks::ZERO,
            },
        };

        assert!(live.continue_midi_import(result).is_some());
        assert_ne!(live.sound_scope, previous_sound_scope);
        assert!(live.path().is_none());
    }

    #[test]
    fn detached_midi_export_only_replaces_bytes_after_current_uncancelled_continuation() {
        let scratch = Scratch::new("detached-midi-export");
        let cancelled_path = scratch.join("cancelled.mid");
        let stale_path = scratch.join("stale.mid");
        let current_path = scratch.join("current.mid");
        for path in [&cancelled_path, &stale_path, &current_path] {
            std::fs::write(path, b"previous MIDI bytes").unwrap();
        }
        let mut live = session();
        let track = live.add_default_instrument_track("MIDI").unwrap();
        let clip = live
            .add_midi_clip(track, "MIDI", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        live.add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();

        assert!(
            live.begin_midi_export(&cancelled_path)
                .run(&AtomicBool::new(true))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            std::fs::read(&cancelled_path).unwrap(),
            b"previous MIDI bytes"
        );

        let before_staging = directory_entries(stale_path.parent().unwrap());
        let job = live.begin_midi_export(&stale_path);
        live.add_default_instrument_track("Edit during export")
            .unwrap();
        let result = std::thread::spawn(move || job.run(&AtomicBool::new(false)))
            .join()
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(&stale_path).unwrap(),
            b"previous MIDI bytes",
            "the worker must not publish before session revalidation"
        );
        assert!(
            live.continue_midi_export(result, &AtomicBool::new(false))
                .unwrap()
                .is_none()
        );
        assert_eq!(std::fs::read(&stale_path).unwrap(), b"previous MIDI bytes");
        assert_eq!(
            directory_entries(stale_path.parent().unwrap()),
            before_staging
        );

        let cancelled_after_staging = AtomicBool::new(false);
        let result = live
            .begin_midi_export(&current_path)
            .run(&cancelled_after_staging)
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(&current_path).unwrap(),
            b"previous MIDI bytes"
        );
        cancelled_after_staging.store(true, Ordering::Relaxed);
        assert!(
            live.continue_midi_export(result, &cancelled_after_staging)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            std::fs::read(&current_path).unwrap(),
            b"previous MIDI bytes"
        );

        let result = live
            .begin_midi_export(&current_path)
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(&current_path).unwrap(),
            b"previous MIDI bytes"
        );
        let report = live
            .continue_midi_export(result, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(report.path, current_path.clone());
        assert_eq!(report.notes, 1);
        assert_eq!(report.duration_ticks, Ticks::QUARTER);
        assert_eq!(report.ticks_per_quarter, 960);
        assert_eq!(&std::fs::read(&current_path).unwrap()[..4], b"MThd");
        assert_eq!(
            directory_entries(current_path.parent().unwrap()),
            before_staging
        );
    }

    #[test]
    fn failed_midi_export_preserves_existing_bytes_without_scratch_residue() {
        let scratch = Scratch::new("failed-midi-export");
        let path = scratch.join("existing.mid");
        std::fs::write(&path, b"previous MIDI bytes").unwrap();
        let before = directory_entries(path.parent().unwrap());
        let mut live = session();
        let track = live.add_default_instrument_track("MIDI").unwrap();
        let clip = live
            .add_midi_clip(track, "Too far away", Ticks(0x1000_0000), Ticks::QUARTER)
            .unwrap();
        live.add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();

        assert!(
            live.begin_midi_export(&path)
                .run(&AtomicBool::new(false))
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"previous MIDI bytes");
        assert_eq!(directory_entries(path.parent().unwrap()), before);
    }

    #[test]
    fn detached_collect_reports_progress_and_only_rewrites_an_unchanged_document() {
        let scratch = Scratch::new("detached-collect");
        let loose = scratch.tone("loose.wav");
        let document = scratch.join("Song.auris");
        let mut live = session();
        live.import_audio(&loose, Ticks::ZERO).unwrap();
        live.save(&document).unwrap();
        let source = live.project().audio_sources.values().next().unwrap().id;
        assert!(!live.project().audio_sources[&source].path.is_inside());

        let job = live.begin_collect_assets().unwrap();
        let mut progress = Vec::new();
        let result = job
            .run(&AtomicBool::new(false), |fraction| progress.push(fraction))
            .unwrap();
        assert_eq!(progress.last(), Some(&1.0));
        live.add_default_instrument_track("Edit during copy")
            .unwrap();
        let edited = live.project().clone();
        assert!(live.continue_collect_assets(result).is_none());
        assert_eq!(live.project(), &edited);
        assert!(!live.project().audio_sources[&source].path.is_inside());

        let result = live
            .begin_collect_assets()
            .unwrap()
            .run(&AtomicBool::new(false), |_| {})
            .unwrap();
        assert_eq!(live.continue_collect_assets(result).unwrap().unwrap(), 1);
        assert!(live.project().audio_sources[&source].path.is_inside());
        assert!(live.is_dirty());
    }

    #[test]
    fn detached_collect_observes_cancellation_before_copying() {
        let scratch = Scratch::new("detached-collect-cancel");
        let loose = scratch.tone("loose.wav");
        let document = scratch.join("Song.auris");
        let mut live = session();
        live.import_audio(&loose, Ticks::ZERO).unwrap();
        live.save(&document).unwrap();
        let cancelled = AtomicBool::new(true);

        assert!(
            live.begin_collect_assets()
                .unwrap()
                .run(&cancelled, |_| {})
                .is_none()
        );
        assert!(!document.parent().unwrap().join(AUDIO_DIR).exists());
        assert!(
            live.project()
                .audio_sources
                .values()
                .all(|source| !source.path.is_inside())
        );
    }

    #[test]
    fn a_downloaded_font_reuses_its_samples_without_becoming_an_edit() {
        let scratch = Scratch::new("downloaded-font");
        let path = scratch.soundfont("GM.sf2");
        let loaded = read_soundfont(&path).unwrap();
        let samples = Arc::clone(&loaded.0);
        let mut session = session();
        let font = session.install_shipped_soundfont(&path, loaded);
        assert!(!session.is_dirty());
        assert!(!session.can_undo());
        assert_eq!(session.soundfont_preset_count(font), 1);
        assert_eq!(session.soundfont_presets(font)[0].name, "Test Piano");
        assert!(Arc::ptr_eq(&session.fonts.get(font).unwrap(), &samples));

        // A later document has a fresh id bank, but cannot reread the now-invalid file.
        std::fs::write(&path, b"not a font").unwrap();
        session.new_project();
        let font = session.adopt_font(&path).unwrap();
        assert!(Arc::ptr_eq(&session.fonts.get(font).unwrap(), &samples));
        assert!(Arc::ptr_eq(
            &session.font_cache.get(&path).unwrap().samples,
            &samples
        ));
        assert!(!session.is_dirty());
    }

    #[test]
    fn a_download_finishing_after_undo_survives_both_branches_and_keeps_the_saved_state_clean() {
        let scratch = Scratch::new("download-after-undo");
        let path = scratch.soundfont("GM.sf2");
        let mut session = session();
        session.forget_history();
        let first = session.add_default_instrument_track("First").unwrap();
        let second = session.add_default_instrument_track("Second").unwrap();
        session.undo().unwrap();
        let font = session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert!(font.0 > second.0, "the redo branch already owns that id");
        assert!(session.is_dirty());
        assert!(session.can_redo());

        session.undo().unwrap();
        assert!(!session.is_dirty());
        assert!(session.project().track(first).is_none());
        assert!(session.project().soundfonts.contains_key(&font));
        assert!(session.soundfont_is_loaded(font));
        session.redo().unwrap();
        session.redo().unwrap();
        assert!(session.project().track(second).is_some());
        assert!(session.project().soundfonts.contains_key(&font));
        assert!(session.soundfont_is_loaded(font));
        assert!(session.is_dirty());
    }

    #[test]
    fn a_download_during_a_gesture_is_retained_when_the_gesture_is_reverted_or_unchanged() {
        let scratch = Scratch::new("download-during-gesture");
        let path = scratch.soundfont("GM.sf2");
        let mut session = session();
        let track = session.add_default_instrument_track("Original").unwrap();
        session.forget_history();
        session.begin_transaction(Edit::RenameTrack);
        session.rename_track(track, "Dragging").unwrap();
        let font = session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert!(session.is_dirty());
        assert!(session.revert_transaction());
        assert_eq!(session.project().track(track).unwrap().name, "Original");
        assert!(session.soundfont_is_loaded(font));
        assert!(session.project().soundfonts.contains_key(&font));
        assert!(!session.is_dirty());
        assert!(!session.can_undo());

        session.begin_transaction(Edit::RenameTrack);
        session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert!(!session.end_transaction());
        assert!(!session.is_dirty());
        assert!(!session.can_undo());
    }

    #[test]
    fn library_arrival_does_not_change_the_disk_conflict_baseline() {
        let scratch = Scratch::new("download-disk-baseline");
        let path = scratch.soundfont("GM.sf2");
        let document = scratch.join("Song.auris");
        let mut session = session();
        session.save(&document).unwrap();
        let disk = load_project(&document).unwrap();
        session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert_eq!(session.saved_project, disk);
        assert!(!session.is_dirty());
        session.add_default_instrument_track("Lead").unwrap();
        session.undo().unwrap();
        assert!(!session.is_dirty());
        session.save_in_place().unwrap();

        let mut outside = load_project(&document).unwrap();
        outside.name = "Someone else's edit".into();
        save_project(&document, &mut outside).unwrap();
        session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert!(matches!(
            session.save_in_place(),
            Err(SessionError::ExternalChanges(_))
        ));
    }

    #[test]
    fn a_download_recovers_a_missing_saved_font_under_its_original_id() {
        let scratch = Scratch::new("download-missing-reference");
        let path = scratch.soundfont("GM.sf2");
        let old_path = scratch.join("another-machine/GM.sf2");
        let document = scratch.join("Song.auris");
        let mut session = session();
        let original = session.project.add_soundfont(
            "Saved GM",
            AssetPath::external(&old_path),
            byte_size(&path),
        );
        session.save(&document).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        // Absent, and not reported: no track plays it, so the song has lost nothing.
        assert_eq!(session.open(&document).unwrap(), Vec::new());
        assert!(!session.soundfont_is_loaded(original));
        std::fs::write(&path, bytes).unwrap();
        let loaded = read_soundfont(&path).unwrap();
        let samples = Arc::clone(&loaded.0);
        let installed = session.install_shipped_soundfont(&path, loaded);
        assert_eq!(installed, original);
        assert_eq!(session.soundfonts().count(), 1);
        assert_eq!(
            session.project().soundfonts[&original].path,
            AssetPath::external(&path)
        );
        assert!(Arc::ptr_eq(&session.fonts.get(original).unwrap(), &samples));
        assert!(!session.is_dirty());
        session.add_default_instrument_track("Lead").unwrap();
        session.undo().unwrap();
        assert!(!session.is_dirty());
        assert_eq!(session.soundfonts().count(), 1);
        session.save_in_place().unwrap();
    }

    #[test]
    fn a_download_does_not_replace_a_same_named_font_of_a_different_size() {
        let scratch = Scratch::new("download-wrong-reference");
        let path = scratch.soundfont("GM.sf2");
        let mut session = session();
        let missing = session.project.add_soundfont(
            "Another GM",
            AssetPath::external(scratch.join("elsewhere/GM.sf2")),
            byte_size(&path) + 1,
        );
        session.forget_history();
        let font = session.install_shipped_soundfont(&path, read_soundfont(&path).unwrap());
        assert_ne!(font, missing);
        assert_eq!(session.soundfonts().count(), 2);
        assert!(!session.soundfont_is_loaded(missing));
        assert!(session.soundfont_is_loaded(font));
    }

    #[test]
    fn historical_font_ids_cannot_overwrite_the_current_fonts_samples() {
        let scratch = Scratch::new("download-reused-font-id");
        let shipped = scratch.soundfont("GM.sf2");
        let other = scratch.soundfont("Other.sf2");
        let mut session = session();
        let old_id = session.project.add_soundfont(
            "Missing GM",
            AssetPath::external(scratch.join("elsewhere/GM.sf2")),
            byte_size(&shipped),
        );
        session
            .history
            .push(Edit::ImportSoundFont, &session.project);
        // Snapshots can come from different saved versions, whose independent allocators gave
        // this id to different files. The loaded bank can only hold one meaning at a time.
        let mut other_version = Project::new("Other version", 48_000.0);
        let other_id =
            other_version.add_soundfont("Other", AssetPath::external(&other), byte_size(&other));
        assert_eq!(old_id, other_id);
        session.replace_project(other_version);
        session.import_soundfont(&other).unwrap();
        let other_samples = session.fonts.get(other_id).unwrap();
        let loaded = read_soundfont(&shipped).unwrap();
        let shipped_samples = Arc::clone(&loaded.0);
        session.install_shipped_soundfont(&shipped, loaded);
        assert!(Arc::ptr_eq(
            &session.fonts.get(other_id).unwrap(),
            &other_samples
        ));

        // Neither restoration may touch the disk, even though the two paths share an id.
        std::fs::write(&shipped, b"unreadable now").unwrap();
        std::fs::write(&other, b"unreadable now").unwrap();
        session.undo().unwrap();
        assert!(Arc::ptr_eq(
            &session.fonts.get(old_id).unwrap(),
            &shipped_samples
        ));
        session.redo().unwrap();
        assert!(Arc::ptr_eq(
            &session.fonts.get(other_id).unwrap(),
            &other_samples
        ));
        session.new_project();
        assert!(session.font_cache.contains_key(&shipped));
        assert!(!session.font_cache.contains_key(&other));
    }

    #[test]
    fn a_collected_font_keeps_its_cached_samples_after_undo() {
        let scratch = Scratch::new("collected-font-undo");
        let path = scratch.soundfont("GM.sf2");
        let mut session = session();
        let font = session.import_soundfont(&path).unwrap();
        let samples = session.fonts.get(font).unwrap();
        session.save_as(&scratch.join("Song.auris")).unwrap();
        assert_eq!(session.collect_assets().unwrap(), 1);
        session.save_in_place().unwrap();
        assert_eq!(
            session.project().soundfonts[&font].path,
            AssetPath::inside("Audio/GM.sf2")
        );
        let collected = session.project().soundfonts[&font]
            .path
            .resolve(session.project_folder())
            .unwrap();
        std::fs::write(&collected, b"unreadable now").unwrap();
        session.add_default_instrument_track("Lead").unwrap();
        session.undo().unwrap();
        assert!(Arc::ptr_eq(&session.fonts.get(font).unwrap(), &samples));
        assert!(!session.is_dirty());
    }

    #[test]
    fn external_reload_still_marks_relocated_audio_dirty() {
        let scratch = Scratch::new("external-relocated-audio");
        let audio = scratch.tone("Tone.wav");
        let document = scratch.join("Song.auris");
        let mut session = session();
        session.import_audio(&audio, Ticks::ZERO).unwrap();
        session.save(&document).unwrap();
        let directory = scratch.join(AUDIO_DIR);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::rename(&audio, directory.join("Tone.wav")).unwrap();
        let mut outside = load_project(&document).unwrap();
        outside.name = "Outside edit".into();
        save_project(&document, &mut outside).unwrap();
        assert!(session.reload_external_changes().unwrap().is_empty());
        assert!(session.is_dirty());
        assert_eq!(
            session
                .project()
                .audio_sources
                .values()
                .next()
                .unwrap()
                .path,
            AssetPath::inside("Audio/Tone.wav")
        );
        session.save_in_place().unwrap();
    }

    #[test]
    fn external_edits_cannot_be_overwritten_and_acceptance_preserves_both_versions() {
        let scratch = Scratch::new("external-edit");
        let path = scratch.join("Song.auris");
        let mut window = session();
        window.save(&path).unwrap();
        let mut agent = session();
        agent.open(&path).unwrap();
        window.add_default_instrument_track("Local").unwrap();
        let local = window.project().clone();
        agent.add_default_instrument_track("Agent").unwrap();
        agent.save_in_place().unwrap();
        let disk = agent.project().clone();
        assert!(matches!(
            window.save_in_place(),
            Err(SessionError::ExternalChanges(_))
        ));
        assert_eq!(load_project(&path).unwrap(), disk);
        window.reload_external_changes().unwrap();
        assert_eq!(window.project(), &disk);
        assert_eq!(window.undo(), Some(crate::Edit::ExternalChanges));
        assert_eq!(window.project(), &local);
        assert!(window.is_dirty());
        assert_eq!(window.redo(), Some(crate::Edit::ExternalChanges));
        assert_eq!(window.project(), &disk);
        assert!(!window.is_dirty());
        window.undo();
        window.undo();
        assert!(
            !window
                .project()
                .tracks
                .iter()
                .any(|track| track.name == "Local")
        );
    }

    #[test]
    fn failed_reload_keeps_the_document_and_undo_history() {
        let scratch = Scratch::new("failed-external-edit");
        let path = scratch.join("Song.auris");
        let mut window = session();
        window.save(&path).unwrap();
        window.add_default_instrument_track("Local").unwrap();
        let before = window.project().clone();
        std::fs::write(&path, "not a project").unwrap();
        assert!(window.reload_external_changes().is_err());
        assert_eq!(window.project(), &before);
        assert!(window.can_undo());
    }

    #[test]
    fn audio_read_somewhere_else_lands_exactly_as_importing_it_would() {
        // The two halves together have to be the whole of the one call: a frontend that decodes on
        // a worker thread must not get a quieter version of an import.
        let scratch = Scratch::new("placed");
        let file = scratch.tone("kick.wav");

        let mut whole = session();
        let expected = whole.import_audio(&file, Ticks::ZERO).expect("imports");

        let mut split = session();
        let buffer = decode_audio(&file, split.project().sample_rate).expect("decodes");
        let clip = split
            .place_audio(&file, buffer, Ticks::ZERO)
            .expect("places");

        assert_eq!(clip, expected, "the same clip id, made the same way");
        assert_eq!(split.project(), whole.project());
        assert!(split.can_undo(), "an import is one undo step either way");
    }

    #[test]
    fn audio_decoded_against_a_rate_the_document_no_longer_has_is_decoded_again() {
        // What the split makes possible: the document can move while the file is being read. A
        // buffer at yesterday's rate would play at the wrong pitch and the wrong length, so it is
        // the buffer that is thrown away rather than the import that is refused.
        let scratch = Scratch::new("restale");
        let file = scratch.tone("kick.wav");

        let mut session = session();
        let stale = decode_audio(&file, session.project().sample_rate / 2.0).expect("decodes");
        assert_ne!(stale.sample_rate(), session.project().sample_rate);

        session
            .place_audio(&file, stale, Ticks::ZERO)
            .expect("places");
        let source = session
            .project()
            .audio_sources
            .values()
            .next()
            .expect("one");
        assert_eq!(source.sample_rate, session.project().sample_rate);
    }

    #[test]
    fn importing_a_soundfont_that_is_not_there_changes_nothing() {
        // The picker hands over whatever the user chose, and a file can be gone by the time it
        // is opened. Failing has to leave the document exactly as it was.
        let mut session = session();
        session.forget_history();

        let refused = session.import_soundfont(Path::new("no-such-soundfont.sf2"));
        assert!(refused.is_err());
        assert_eq!(session.soundfonts().count(), 0);
        assert!(!session.can_undo(), "a failed import left a step behind");
        assert!(!session.is_dirty());
    }

    #[test]
    fn a_track_names_its_sound_only_when_the_font_can() {
        let scratch = Scratch::new("track-preset-name");
        let path = scratch.soundfont("GM.sf2");
        let mut session = session();
        let font = session.import_soundfont(&path).unwrap();
        let track = session
            .add_instrument_track("Piano", auris_sampler::SAMPLER_ID)
            .unwrap();
        assert_eq!(
            session.track_preset_name(track),
            None,
            "no sound chosen yet"
        );

        let preset = session.soundfont_presets(font)[0].clone();
        session
            .set_track_preset(
                track,
                auris_core::PresetRef {
                    font,
                    bank: preset.bank,
                    patch: preset.patch,
                },
            )
            .unwrap();
        assert_eq!(
            session.track_preset_name(track).as_deref(),
            Some("Test Piano")
        );

        // A patch the font does not have plays nothing, so it has no name either.
        session
            .set_track_preset(
                track,
                auris_core::PresetRef {
                    font,
                    bank: preset.bank,
                    patch: preset.patch + 1,
                },
            )
            .unwrap();
        assert_eq!(session.track_preset_name(track), None);

        // Nor does a font the project names but never loaded.
        let missing = named_font(&mut session, "Orchestra");
        session
            .set_track_preset(
                track,
                auris_core::PresetRef {
                    font: missing,
                    bank: 0,
                    patch: 0,
                },
            )
            .unwrap();
        assert_eq!(session.track_preset_name(track), None);
    }

    #[test]
    fn a_font_the_project_names_but_has_not_loaded_is_reported_as_such() {
        // What a library panel needs in order to say "this file has moved" rather than showing
        // an empty list of sounds and leaving the user to guess.
        let mut session = session();
        let font = named_font(&mut session, "Orchestra");
        assert_eq!(session.soundfonts().count(), 1);
        assert!(!session.soundfont_is_loaded(font));
        assert!(session.soundfont_presets(font).is_empty());
    }

    #[test]
    fn a_shipped_font_named_at_a_windows_path_is_this_machines_copy() {
        // A composed project saved on Windows names the shipped font where that machine keeps
        // it. Opened anywhere else, the font must be recognised by its name and keep its id, or
        // every track playing it goes silent.
        let scratch = Scratch::new("windows-font-path");
        let local = scratch.join("GeneralUser GS v2.0.2.sf2");
        std::fs::write(&local, vec![0u8; 64]).unwrap();
        let mut project = Project::new("From Windows", 48_000.0);
        let saved = project.add_soundfont(
            "GeneralUser GS",
            AssetPath::external(
                r"C:\Users\bob\AppData\Roaming\auris-studio\SoundFonts\GeneralUser GS v2.0.2.sf2",
            ),
            64,
        );

        let ids = install_library_reference(
            &mut project,
            None,
            &local,
            "GeneralUser GS",
            64,
            SoundFontId(999),
        );

        assert_eq!(ids, [saved]);
        assert_eq!(project.soundfonts.len(), 1);
        assert_eq!(project.soundfonts[&saved].path, AssetPath::external(&local));
    }

    #[test]
    fn saving_over_another_project_is_refused_until_it_is_agreed_to() {
        // The system save dialog offers to replace the *name* that was typed. A project is
        // written one folder deeper than that, so the dialog never saw the document that would
        // actually be destroyed and asked nothing.
        let scratch = Scratch::new("would-replace");
        let mut first = session();
        first.add_default_instrument_track("Old").unwrap();
        let existing = first
            .save_as(&scratch.join("Ballad.auris"))
            .expect("saves")
            .document;
        assert!(existing.exists());

        let mut second = session();
        second.add_default_instrument_track("New").unwrap();
        let refused = second.save_as(&scratch.join("Ballad.auris")).unwrap_err();
        assert!(
            matches!(&refused, SessionError::WouldReplace(path) if *path == existing),
            "the error names the document that would go, not the name that was typed",
        );
        assert!(
            second.is_dirty(),
            "nothing was written, so nothing is saved"
        );
        assert_eq!(
            load_project(&existing).unwrap().tracks[0].name,
            "Old",
            "refusing replacement must leave the existing document untouched"
        );

        // And with the replacement agreed to it goes ahead.
        second
            .save_as_replacing(&scratch.join("Ballad.auris"))
            .expect("replaces");
        let reopened = {
            let mut session = session();
            session.open(&existing).expect("opens");
            session.project().tracks[0].name.clone()
        };
        assert_eq!(reopened, "New");
    }

    #[test]
    fn simultaneous_first_saves_cannot_both_claim_the_same_project() {
        #[derive(Debug)]
        enum Outcome {
            Saved(String),
            Refused(String),
        }

        let scratch = Scratch::new("simultaneous-save-as");
        let chosen = scratch.join("Ballad.auris");
        let document = document_in_folder(&chosen);
        std::fs::create_dir_all(document.parent().unwrap()).unwrap();
        let blocker = project_write_lock(&document).expect("the test holds the project lock");
        let start = Arc::new(Barrier::new(3));

        let handles: Vec<_> = ["First", "Second"]
            .into_iter()
            .map(|name| {
                let chosen = chosen.clone();
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    let mut session = session();
                    session.add_default_instrument_track(name).unwrap();
                    start.wait();
                    match session.save_as(&chosen) {
                        Ok(_) => Outcome::Saved(name.to_string()),
                        Err(SessionError::WouldReplace(_)) => Outcome::Refused(name.to_string()),
                        Err(error) => panic!("unexpected save error: {error}"),
                    }
                })
            })
            .collect();

        start.wait();
        // Both callers can finish the old check-before-lock path while this lock is held. The
        // assertion remains scheduling-independent after the check moves under the lock.
        std::thread::sleep(Duration::from_millis(100));
        drop(blocker);
        let outcomes: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("save thread finishes"))
            .collect();

        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| matches!(outcome, Outcome::Saved(_)))
                .count(),
            1,
            "exactly one caller may create a previously absent project: {outcomes:?}"
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| matches!(outcome, Outcome::Refused(_)))
                .count(),
            1,
            "the losing caller must be told that replacement needs consent: {outcomes:?}"
        );
        let winner = outcomes
            .iter()
            .find_map(|outcome| match outcome {
                Outcome::Saved(name) => Some(name),
                Outcome::Refused(_) => None,
            })
            .unwrap();
        let refused = outcomes
            .iter()
            .find_map(|outcome| match outcome {
                Outcome::Refused(name) => Some(name),
                Outcome::Saved(_) => None,
            })
            .unwrap();
        let stored = load_project(&document).unwrap();
        assert!(stored.tracks.iter().any(|track| &track.name == winner));
        assert!(!stored.tracks.iter().any(|track| &track.name == refused));
    }

    #[test]
    fn a_failed_save_as_rolls_back_to_the_previous_location() {
        let scratch = Scratch::new("failed-save-as-dirty");
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        session.save_as(&scratch.join("Original.auris")).unwrap();
        assert!(!session.is_dirty());

        let chosen = scratch.join("Blocked.auris");
        let document = document_in_folder(&chosen);
        std::fs::create_dir_all(&document).unwrap();

        assert!(session.save_as_replacing(&chosen).is_err());
        let original = document_in_folder(&scratch.join("Original.auris"));
        assert_eq!(session.path(), Some(original.as_path()));
        assert!(
            !session.is_dirty(),
            "a failed save must not mutate live state"
        );
        std::fs::remove_dir(&document).unwrap();
        session
            .save_as_replacing(&chosen)
            .expect("retry at the requested destination");
        assert_eq!(session.path(), Some(document.as_path()));
        assert!(!session.is_dirty());
    }

    #[test]
    fn saving_back_over_this_project_is_not_a_replacement() {
        let scratch = Scratch::new("save-over-itself");
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        let document = session
            .save_as(&scratch.join("Ballad.auris"))
            .expect("saves")
            .document;

        session.add_default_instrument_track("Bass").unwrap();
        let again = session.save_as(&document).expect("saves over itself");
        assert_eq!(again.document, document);
    }

    #[test]
    fn saving_back_over_this_project_detects_external_changes() {
        let scratch = Scratch::new("save-over-itself-external");
        let mut live = session();
        let chosen = scratch.join("Ballad.auris");
        let document = live.save_as(&chosen).expect("saves").document;
        let mut outside = session();
        outside.open(&document).unwrap();
        outside.add_default_instrument_track("Outside").unwrap();
        outside.save_in_place().unwrap();

        let external = load_project(&document).unwrap();
        for destination in [&chosen, &document] {
            assert!(matches!(
                live.save_as(destination),
                Err(SessionError::ExternalChanges(path)) if path == document
            ));
            assert_eq!(load_project(&document).unwrap(), external);
        }
        live.save_as_replacing(&document)
            .expect("explicit replacement permits the overwrite");
    }

    #[test]
    fn midi_import_preserves_the_pedal_tail_after_the_last_key_release() {
        let scratch = Scratch::new("midi-import-pedal-tail");
        let midi = scratch.join("Pedal.mid");
        // Format 0, 480 PPQ: press at beat 1, release the key at beat 2,
        // and lift the pedal 4.5 beats later, as in a piano ending.
        let events = [
            0x83, 0x60, 0xb0, 64, 127, 0, 0x90, 60, 100, 0x83, 0x60, 0x80, 60, 0, 0x90, 0x70, 0xb0,
            64, 0, 0, 0xff, 0x2f, 0,
        ];
        let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk".to_vec();
        bytes.extend_from_slice(&(events.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&events);
        std::fs::write(&midi, bytes).unwrap();

        let mut live = session();
        let report = live.import_midi(&midi).unwrap();
        let clip = &live.project().tracks[0].kind.as_instrument().unwrap().clips[0];
        let end = Ticks::from_beats(6.5);
        assert_eq!(report.length, end);
        assert_eq!(live.project().end_tick(), end);
        assert_eq!(clip.start, Ticks::QUARTER);
        assert_eq!(clip.length, Ticks::from_beats(5.5));
        assert_eq!(clip.notes[0].length, Ticks::QUARTER);
        let pedal = clip.sounding_performance_curve_events(
            auris_core::project::ClipCurve::Controller(64),
            auris_core::project::CURVE_STEP,
            &live.project().tempo_map,
            &live.project().signatures,
        );
        assert!(pedal.contains(&(clip.length, 0.0)));
        assert!(
            pedal
                .iter()
                .all(|(at, value)| { *value == if *at < clip.length { 1.0 } else { 0.0 } }),
            "the pedal must stay down until its authored release: {pedal:?}"
        );
    }

    #[test]
    fn midi_import_carries_curve_state_into_the_first_note() {
        let scratch = Scratch::new("midi-import-curve-state");
        let midi = scratch.join("State.mid");
        let mut source = Project::new("State", 48_000.0);
        let track = source.add_instrument_track("MIDI", "fixture.instrument");
        let clip = source
            .add_midi_clip(track, "MIDI", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        let first = Ticks::from_beats(2.0);
        source
            .midi_clip_mut(clip)
            .unwrap()
            .notes
            .push(Note::new(60, first, Ticks::QUARTER));
        source.midi_clip_mut(clip).unwrap().bend = vec![CurvePoint {
            at: Ticks::ZERO,
            value: 3.0,
        }];
        source.midi_clip_mut(clip).unwrap().controllers.insert(
            1,
            vec![CurvePoint {
                at: Ticks::ZERO,
                value: 0.75,
            }],
        );
        auris_io::write_midi_file(&midi, &source, gm_programs()).unwrap();

        let live = session();
        let result = live
            .begin_midi_import(&midi)
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        let imported = result.project;
        let clip = imported
            .tracks
            .iter()
            .find_map(|track| match &track.kind {
                TrackKind::Instrument(track) | TrackKind::Drum(track) => track.clips.first(),
                _ => None,
            })
            .unwrap();
        assert_eq!(clip.bend.first().map(|point| point.at), Some(Ticks::ZERO));
        assert_eq!(clip.bend.first().map(|point| point.value), Some(3.0));
        // The MIDI wire quantises the authored 0.75 to the closest seven-bit value.
        assert_eq!(
            clip.controllers
                .get(&1)
                .and_then(|points| points.first())
                .map(|point| point.value),
            Some(95.0 / 127.0)
        );
    }

    #[test]
    fn midi_curve_rebase_carries_latest_prior_state() {
        let first = Ticks::from_beats(2.0);
        let points = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: 1.0,
            },
            CurvePoint {
                at: Ticks::from_beats(1.0),
                value: 3.0,
            },
            CurvePoint {
                at: first + Ticks::QUARTER,
                value: 5.0,
            },
        ];
        assert_eq!(
            rebase_curve(&points, first, first + Ticks::from_beats(2.0)),
            vec![
                CurvePoint {
                    at: Ticks::ZERO,
                    value: 3.0
                },
                CurvePoint {
                    at: Ticks::QUARTER,
                    value: 5.0
                },
            ]
        );
    }

    #[test]
    fn midi_curve_rebase_exact_first_point_wins_over_prior_state() {
        let first = Ticks::from_beats(2.0);
        let points = vec![
            CurvePoint {
                at: Ticks::from_beats(1.0),
                value: 3.0,
            },
            CurvePoint {
                at: first,
                value: 7.0,
            },
        ];
        assert_eq!(
            rebase_curve(&points, first, first + Ticks::QUARTER),
            vec![CurvePoint {
                at: Ticks::ZERO,
                value: 7.0
            }]
        );
    }

    #[test]
    fn a_project_round_trips_through_a_file() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        session.set_bpm(96.0);

        let path = std::env::temp_dir().join("auris-session-round-trip.auris");
        session.save(&path).unwrap();
        assert!(!session.is_dirty());
        let saved = session.project().clone();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&path).unwrap();
        assert!(missing.is_empty());
        assert_eq!(reopened.project(), &saved);
        assert!(!reopened.can_undo(), "opening must not be undoable");

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn opening_another_document_clears_arms_and_monitors_even_when_ids_collide() {
        let scratch = Scratch::new("open-clears-device-bindings");
        let mut other = session();
        let other_track = other.add_audio_track("Other");
        let path = other
            .save_as(&scratch.join("Other.auris"))
            .unwrap()
            .document;

        let mut current = session();
        let current_track = current.add_audio_track("Current");
        assert_eq!(
            current_track, other_track,
            "the reproduction needs reused ids"
        );
        current.arm_track(current_track, None).unwrap();
        current.set_track_monitoring(current_track, true).unwrap();

        current.open(&path).unwrap();

        assert!(current.armed_tracks().is_empty());
        assert!(current.monitored_tracks().is_empty());
    }

    #[test]
    fn saving_under_a_new_name_gathers_the_song_into_one_folder() {
        let scratch = Scratch::new("gather");
        let loose = scratch.tone("kick.wav");

        let mut session = session();
        session.import_audio(&loose, Ticks::ZERO).expect("imports");
        let document = session
            .save_as(&scratch.join("MySong.auris"))
            .expect("saves")
            .document;

        assert_eq!(document, scratch.join("MySong").join("MySong.auris"));
        assert!(
            scratch
                .join("MySong")
                .join("Audio")
                .join("kick.wav")
                .is_file(),
            "the audio has to travel with the document"
        );
        let source = session.project().audio_sources.values().next().unwrap();
        assert_eq!(
            source.path,
            AssetPath::inside(Path::new("Audio").join("kick.wav")),
            "and the document has to refer to its own copy"
        );
    }

    #[test]
    fn a_project_folder_that_has_been_moved_still_opens() {
        // The whole reason for relative references. Nothing here touches the document: the folder
        // is renamed underneath it, which is what a person dragging it somewhere else does.
        let scratch = Scratch::new("moved");
        let loose = scratch.tone("kick.wav");

        let mut session = session();
        session.import_audio(&loose, Ticks::ZERO).expect("imports");
        assert_eq!(
            session
                .save_as(&scratch.join("Before.auris"))
                .expect("saves")
                .document,
            scratch.join("Before").join("Before.auris")
        );
        drop(session);
        std::fs::remove_file(&loose).expect("the file it was imported from goes away too");

        let moved = scratch.join("After");
        std::fs::rename(scratch.join("Before"), &moved).expect("the folder moves");

        let mut reopened = self::tests::session();
        let missing = reopened
            .open(&moved.join("Before.auris"))
            .expect("the moved project opens");
        assert!(missing.is_empty(), "nothing should be missing: {missing:?}");
        assert_eq!(reopened.project().audio_sources.len(), 1);
    }

    #[test]
    fn a_copy_that_fails_during_save_as_leaves_a_reference_that_still_opens() {
        // The document belongs to the new folder before a single file has been copied there, so an
        // `Inside` reference left untouched by a failed copy stops naming the file it was written
        // for and starts naming one that was never made. Silent track, and no way back: the repair
        // command only looks at references that are *not* inside.
        let scratch = Scratch::new("save-as-copy-fails");
        let mut session = session();
        session
            .save_as(&scratch.join("First.auris"))
            .expect("the first save works");
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .expect("imports");
        let owned = scratch.join("First").join(AUDIO_DIR).join("kick.wav");
        assert!(owned.is_file(), "the first save owns its copy");

        // A file where the new folder's `Audio/` directory needs to go: `copy_into` starts with
        // `create_dir_all`, so every copy into this folder fails while the originals stay put.
        std::fs::create_dir_all(scratch.join("Second")).unwrap();
        std::fs::write(scratch.join("Second").join(AUDIO_DIR), b"in the way").unwrap();

        let report = session
            .save_as(&scratch.join("Second.auris"))
            .expect("the document still saves — a missing asset is reported, never fatal");
        assert_eq!(report.uncollected, vec![owned.clone()]);

        let source = session.project().audio_sources.values().next().unwrap();
        assert!(
            !source.path.is_inside(),
            "an inside reference here would be read against the folder the copy never reached"
        );
        assert_eq!(
            source.path.resolve(session.project_folder()),
            Some(owned),
            "the file it was resolved from is still there, so that is what to name"
        );

        // The whole point of the fallback: `SaveReport` promises the project opens on this machine.
        let mut reopened = self::tests::session();
        let missing = reopened
            .open(&report.document)
            .expect("the saved project opens");
        assert!(missing.is_empty(), "nothing should be missing: {missing:?}");
        assert_eq!(reopened.project().audio_sources.len(), 1);
    }

    #[test]
    fn audio_imported_into_a_saved_project_is_copied_in_at_once() {
        let scratch = Scratch::new("import-after-save");
        let mut session = session();
        session
            .save_as(&scratch.join("MySong.auris"))
            .expect("saves");

        let loose = scratch.tone("snare.wav");
        session.import_audio(&loose, Ticks::ZERO).expect("imports");

        assert!(
            scratch
                .join("MySong")
                .join("Audio")
                .join("snare.wav")
                .is_file()
        );
        let source = session.project().audio_sources.values().next().unwrap();
        assert!(source.path.is_inside());
    }

    #[test]
    fn a_soundfont_is_referred_to_where_it_lies() {
        // The policy that pays for itself: a font is a library, and twenty projects using one
        // must not mean twenty copies of it.
        let scratch = Scratch::new("font-external");
        let font = scratch.join("GM.sf2");
        std::fs::write(&font, b"not a real font").unwrap();

        let mut session = session();
        // The file is not a SoundFont, so the import fails — but the document must not have
        // gained a reference to it either way.
        assert!(session.import_soundfont(&font).is_err());

        session
            .project
            .add_soundfont("GM", AssetPath::external(&font), auris_io::byte_size(&font));
        let stored = session.project().soundfonts.values().next().unwrap();
        assert!(!stored.path.is_inside());
        assert_eq!(stored.byte_size, 15);
    }

    #[test]
    fn collecting_ignores_files_that_never_decoded_as_assets() {
        let scratch = Scratch::new("collect-untrusted");
        let secret = scratch.join("secret.txt");
        std::fs::write(&secret, b"not audio and not a SoundFont").unwrap();

        let mut session = session();
        session
            .save_as(&scratch.join("MySong.auris"))
            .expect("saves");
        session
            .project
            .add_audio_source("Private", AssetPath::external(&secret), 1, 48_000.0, 1);
        session.project.add_soundfont(
            "Private",
            AssetPath::external(&secret),
            auris_io::byte_size(&secret),
        );

        assert_eq!(session.collect_assets().expect("skips undecoded files"), 0);
        assert!(
            !scratch
                .join("MySong")
                .join("Audio")
                .join("secret.txt")
                .exists(),
            "a document reference alone must not turn an arbitrary local file into an asset"
        );
        assert!(
            session
                .project()
                .audio_sources
                .values()
                .all(|source| !source.path.is_inside())
        );
        assert!(
            session
                .project()
                .soundfonts
                .values()
                .all(|font| !font.path.is_inside())
        );
    }

    #[test]
    fn saving_under_a_new_name_takes_a_font_the_project_already_owns_with_it() {
        // A collected font lives in the *old* folder. Carrying its reference across unchanged
        // reported success, went on sounding here from the samples already in memory, and opened
        // silent on the machine the copy was made for.
        let scratch = Scratch::new("font-travels");
        let library = scratch.join("GM.sf2");
        std::fs::write(&library, b"stand-in for a very large font").unwrap();

        let mut session = session();
        session
            .save_as(&scratch.join("First.auris"))
            .expect("saves");
        let font = session.project.add_soundfont(
            "GM",
            AssetPath::external(&library),
            auris_io::byte_size(&library),
        );
        // This test is about carrying an already-owned file across Save As. The low-level copy
        // establishes that state without pretending the stand-in bytes decoded as a SoundFont.
        session
            .collect_font(font, &library)
            .expect("collects fixture");
        // The library it came from goes away, so nothing below can be reading the original.
        std::fs::remove_file(&library).unwrap();

        let report = session
            .save_as(&scratch.join("Second.auris"))
            .expect("saves again");
        assert!(
            report.uncollected.is_empty(),
            "nothing should have been left behind: {:?}",
            report.uncollected
        );

        let second = scratch.join("Second");
        assert!(
            second.join(AUDIO_DIR).join("GM.sf2").is_file(),
            "a font the project owns has to travel with it"
        );
        assert!(
            scratch
                .join("First")
                .join(AUDIO_DIR)
                .join("GM.sf2")
                .is_file(),
            "and Save As copies rather than moves, so the project saved from still has its own"
        );
        let stored = session.project().soundfonts.values().next().unwrap();
        assert_eq!(
            stored.path.resolve(session.project_folder()),
            Some(second.join(AUDIO_DIR).join("GM.sf2")),
            "the stored reference has to resolve to the copy in the new folder"
        );
    }

    #[test]
    fn saving_under_a_new_name_leaves_a_font_in_its_library_alone() {
        // The policy Save As must not quietly change: a font is shared by every project that uses
        // it, and `collect_assets` is the opt-in that pays for a copy.
        let scratch = Scratch::new("font-stays");
        let library = scratch.join("GM.sf2");
        std::fs::write(&library, b"stand-in for a very large font").unwrap();

        let mut session = session();
        session.project.add_soundfont(
            "GM",
            AssetPath::external(&library),
            auris_io::byte_size(&library),
        );
        session
            .save_as(&scratch.join("MySong.auris"))
            .expect("saves");

        assert!(
            !scratch
                .join("MySong")
                .join(AUDIO_DIR)
                .join("GM.sf2")
                .exists(),
            "hundreds of megabytes per save is what this policy exists to avoid"
        );
        assert_eq!(
            session.project().soundfonts.values().next().unwrap().path,
            AssetPath::external(&library)
        );
    }

    fn write_voicevox_connection(path: &Path) {
        std::fs::write(
            path,
            r#"{"format_version":1,"name":"Test singer","styles":[{"name":"Ritsu","query_style_id":6000,"decode_style_id":3009}]}"#,
        )
        .unwrap();
    }

    #[test]
    fn shared_copy_excludes_workspace_even_if_analysis_starts_after_review() {
        let scratch = Scratch::new("share-workspace");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        live.import_audio(&scratch.tone("used.wav"), Ticks::ZERO)
            .unwrap();
        let job = live.begin_save_as(&scratch.join("Share.auris")).unwrap();
        assert!(!job.has_workspace_entries());
        let job = job.without_workspace();
        let root = live.workspace_folder();
        let temporary = crate::copy_audio_attachment_in(
            &scratch.tone("private.wav"),
            &crate::AnalysisControl::default(),
            Some(&root),
        )
        .unwrap();
        std::fs::write(root.join("notes.txt"), "private notes").unwrap();
        let full = live.begin_save_as(&scratch.join("Full.auris")).unwrap();
        assert!(full.has_workspace_entries());
        let cancel = AtomicBool::new(false);
        let saved = job
            .without_voice_connections()
            .write_copy_without_voice_banks(&cancel)
            .unwrap()
            .unwrap();
        assert!(saved.uncollected.is_empty());
        assert!(
            !saved
                .document
                .parent()
                .unwrap()
                .join(auris_io::WORKSPACE_DIR)
                .exists()
        );
        let mut reopened = session();
        assert!(reopened.open(&saved.document).unwrap().is_empty());
        assert_eq!(reopened.project().audio_sources.len(), 1);
        let saved = full.write_copy(&cancel).unwrap().unwrap();
        let copied = saved
            .document
            .parent()
            .unwrap()
            .join(auris_io::WORKSPACE_DIR);
        assert_eq!(
            std::fs::read_to_string(copied.join("notes.txt")).unwrap(),
            "private notes"
        );
        let exported = copied.join(temporary.path().file_name().unwrap());
        assert_eq!(
            std::fs::read(&exported).unwrap(),
            std::fs::read(temporary.path()).unwrap()
        );
        let original = temporary.path().to_owned();
        drop(temporary);
        assert!(!original.exists());
        assert!(exported.exists());
        assert!(root.join("notes.txt").exists());
    }

    #[test]
    fn shared_copy_can_omit_voicevox_connections_without_losing_style_or_source() {
        let scratch = Scratch::new("share-voicevox");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let original = scratch.join("First/test.voicevox.json");
        write_voicevox_connection(&original);
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();
        live.set_singer_speaker(track, Some("Ritsu")).unwrap();
        let job = live.begin_save_as(&scratch.join("Share.auris")).unwrap();
        assert!(job.voice_bank_entries().is_empty());
        let entries = job.voice_connection_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].2, AssetPath::inside("test.voicevox.json"));
        let saved = job
            .without_voice_connections()
            .write_copy_without_voice_banks(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert!(saved.uncollected.is_empty());
        assert!(original.is_file());
        assert!(
            !saved
                .document
                .parent()
                .unwrap()
                .join("test.voicevox.json")
                .exists()
        );
        let mut reopened = session();
        reopened.open(&saved.document).unwrap();
        let voice = reopened.singer_voice(track).unwrap().unwrap();
        assert_eq!(voice.path, AssetPath::inside("test.voicevox.json"));
        assert_eq!(voice.speaker.as_deref(), Some("Ritsu"));
    }

    #[test]
    fn save_as_copies_a_project_local_voicevox_connection_and_reopens_it() {
        let scratch = Scratch::new("save-as-voicevox");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let original = scratch.join("First/test.voicevox.json");
        write_voicevox_connection(&original);
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();
        live.set_singer_speaker(track, Some("Ritsu")).unwrap();

        let saved = live.save_as(&scratch.join("Second.auris")).unwrap();
        assert!(saved.uncollected.is_empty());
        assert!(original.is_file(), "Save As must leave the original intact");
        std::fs::remove_file(&original).unwrap();
        let mut reopened = session();
        reopened.open(&saved.document).unwrap();
        assert_eq!(reopened.singer_speakers(track).unwrap(), ["Ritsu"]);
        let voice = reopened.singer_voice(track).unwrap().unwrap();
        assert_eq!(voice.path, AssetPath::inside("test.voicevox.json"));
        assert_eq!(voice.speaker.as_deref(), Some("Ritsu"));
    }

    #[test]
    fn save_as_does_not_overwrite_another_voicevox_connection() {
        let scratch = Scratch::new("save-as-voicevox-collision");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let original = scratch.join("First/test.voicevox.json");
        write_voicevox_connection(&original);
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();
        std::fs::create_dir_all(scratch.join("Second")).unwrap();
        let existing = scratch.join("Second/test.voicevox.json");
        std::fs::write(&existing, b"an unrelated connection").unwrap();

        live.save_as(&scratch.join("Second.auris")).unwrap();

        assert_eq!(
            std::fs::read(&existing).unwrap(),
            b"an unrelated connection"
        );
        let path = &live.singer_voice(track).unwrap().unwrap().path;
        assert!(path.is_inside());
        assert_eq!(
            std::fs::read(path.resolve(live.project_folder()).unwrap()).unwrap(),
            std::fs::read(original).unwrap()
        );
        assert_eq!(live.singer_speakers(track).unwrap(), ["Ritsu"]);
    }

    #[test]
    fn save_as_keeps_nested_shared_connections_relative_and_deduplicated() {
        let scratch = Scratch::new("save-as-nested-voice");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        std::fs::create_dir_all(scratch.join("First/Voices")).unwrap();
        let original = scratch.join("First/Voices/波音リツ.VOICEVOX.JSON");
        write_voicevox_connection(&original);
        let lead = live.add_singer_track("Lead");
        let harmony = live.add_singer_track("Harmony");
        live.set_singer_voice(lead, Some(&original)).unwrap();
        live.set_singer_voice(harmony, Some(&original)).unwrap();
        let before = live.project().clone();
        let job = live.begin_save_as(&scratch.join("Second.auris")).unwrap();
        assert_eq!(
            live.project(),
            &before,
            "capturing a save must not edit the live voice"
        );
        let result = job.run(&AtomicBool::new(false)).unwrap().unwrap();
        live.continue_save(result).unwrap().unwrap();

        let expected = AssetPath::inside("Voices/波音リツ.VOICEVOX.JSON");
        assert_eq!(live.singer_voice(lead).unwrap().unwrap().path, expected);
        assert_eq!(live.singer_voice(harmony).unwrap().unwrap().path, expected);
        assert_eq!(directory_entries(&scratch.join("Second/Voices")).len(), 1);
        let document = live.path().unwrap().to_path_buf();
        live.save_as(&document).unwrap();
        assert_eq!(live.singer_voice(lead).unwrap().unwrap().path, expected);
    }

    #[test]
    fn save_as_does_not_collect_an_invalid_connection_reference() {
        let scratch = Scratch::new("save-as-invalid-voice");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let original = scratch.join("First/test.voicevox.json");
        write_voicevox_connection(&original);
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();
        std::fs::write(&original, b"not a voice connection").unwrap();

        let saved = live.save_as(&scratch.join("Second.auris")).unwrap();

        assert_eq!(saved.uncollected, [original]);
        assert!(!scratch.join("Second/test.voicevox.json").exists());
    }

    #[test]
    fn save_as_keeps_external_voices_shared() {
        let scratch = Scratch::new("save-as-external-voice");
        let original = scratch.join("test.voicevox.json");
        write_voicevox_connection(&original);
        let mut live = session();
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();

        live.save_as(&scratch.join("Second.auris")).unwrap();

        assert_eq!(
            live.singer_voice(track).unwrap().unwrap().path,
            AssetPath::external(original)
        );
        assert!(!scratch.join("Second/test.voicevox.json").exists());
    }

    #[test]
    fn save_as_reports_a_missing_local_voice_and_preserves_its_original_location() {
        let scratch = Scratch::new("save-as-missing-voice");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let original = scratch.join("First/test.voicevox.json");
        write_voicevox_connection(&original);
        let track = live.add_singer_track("Vocal");
        live.set_singer_voice(track, Some(&original)).unwrap();
        std::fs::remove_file(&original).unwrap();

        let saved = live.save_as(&scratch.join("Second.auris")).unwrap();

        assert_eq!(
            saved.uncollected.as_slice(),
            std::slice::from_ref(&original)
        );
        assert_eq!(
            live.singer_voice(track).unwrap().unwrap().path,
            AssetPath::external(original)
        );
    }

    #[test]
    fn save_as_keeps_a_multifile_voicebank_at_its_original_location() {
        let scratch = Scratch::new("save-as-voicebank");
        let mut live = session();
        live.save_as(&scratch.join("First.auris")).unwrap();
        let track = live.add_singer_track("Vocal");
        live.project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice = Some(auris_core::SingerVoice {
            path: AssetPath::inside("Voice/dsconfig.yaml"),
            name: "Voicebank".into(),
            consonants: None,
            levels: None,
            speaker: None,
        });

        live.save_as(&scratch.join("Second.auris")).unwrap();

        assert_eq!(
            live.singer_voice(track).unwrap().unwrap().path,
            AssetPath::external(scratch.join("First/Voice/dsconfig.yaml"))
        );
    }

    #[test]
    fn shared_copy_requires_every_track_in_each_model_folder() {
        let scratch = Scratch::new("selected-voice-banks");
        let mut live = session();
        let first = live
            .save_as(&scratch.join("Original.auris"))
            .unwrap()
            .document;
        let cancel = AtomicBool::new(false);
        let mut paths = Vec::new();
        for name in ["Shared", "Solo"] {
            let source = scratch.join(name);
            std::fs::create_dir_all(&source).unwrap();
            std::fs::write(source.join("dsconfig.yaml"), name).unwrap();
            std::fs::write(source.join("LICENSE"), name).unwrap();
            let entry = crate::stage_project_voice_bank(&source, first.parent().unwrap(), &cancel)
                .unwrap()
                .unwrap()
                .publish();
            paths.push(AssetPath::inside(
                entry.strip_prefix(first.parent().unwrap()).unwrap(),
            ));
        }
        let mut tracks = Vec::new();
        for (name, index) in [("Lead", 0), ("Harmony", 0), ("Solo", 1)] {
            let track = live.add_singer_track(name);
            live.project
                .track_mut(track)
                .unwrap()
                .kind
                .as_singer_mut()
                .unwrap()
                .voice = Some(auris_core::SingerVoice {
                path: paths[index].clone(),
                name: name.into(),
                consonants: None,
                levels: None,
                speaker: None,
            });
            tracks.push((track, index));
        }
        live.save_in_place().unwrap();
        let job = live.begin_save_as(&scratch.join("Selected.auris")).unwrap();
        assert_eq!(job.reviewed_voice_bank_entries(&[true, true]), [false; 3]);
        assert_eq!(job.reviewed_voice_bank_entries(&[true; 4]), [false; 3]);
        assert_eq!(
            job.reviewed_voice_bank_entries(&[true, true, false]),
            [true, true, false]
        );
        let checks = [true, false, true];
        assert_eq!(
            job.reviewed_voice_bank_entries(&checks),
            [false, false, true]
        );
        let saved = job
            .write_copy_with_reviewed_voice_banks(&checks, &cancel)
            .unwrap()
            .unwrap();
        assert!(saved.uncollected.is_empty());
        let folder = saved.document.parent();
        assert!(!paths[0].resolve(folder).unwrap().parent().unwrap().exists());
        let included = paths[1].resolve(folder).unwrap();
        assert_eq!(std::fs::read(&included).unwrap(), b"Solo");
        assert_eq!(
            std::fs::read(included.with_file_name("LICENSE")).unwrap(),
            b"Solo"
        );
        let mut copy = session();
        copy.open(&saved.document).unwrap();
        for (id, index) in tracks {
            assert_eq!(copy.singer_voice(id).unwrap().unwrap().path, paths[index]);
            assert!(paths[index].resolve(first.parent()).unwrap().exists());
        }
        assert_eq!(live.path(), Some(first.as_path()));
    }

    #[test]
    fn project_voice_bank_travels_with_all_files_and_keeps_its_relative_entry() {
        let scratch = Scratch::new("project-voice-bank");
        let mut live = session();
        let first = live.save_as(&scratch.join("First.auris")).unwrap().document;
        let source = scratch.join("Example");
        std::fs::create_dir_all(source.join("dsvocoder")).unwrap();
        std::fs::write(source.join("dsconfig.yaml"), b"manifest").unwrap();
        std::fs::write(source.join("dsvocoder/vocoder.onnx.data"), b"weights").unwrap();
        std::fs::write(source.join("LICENSE-ja.txt"), "\u{feff}規約\r\n第二行").unwrap();
        std::fs::write(source.join("dsvocoder/README.md"), "Attribution").unwrap();
        std::fs::write(source.join("NOTICE"), [0xff]).unwrap();
        std::fs::write(source.join("COPYING"), vec![b'a'; 256 * 1024 + 1]).unwrap();
        let not_cancelled = AtomicBool::new(false);
        let bank =
            crate::stage_project_voice_bank(&source, first.parent().unwrap(), &not_cancelled)
                .unwrap()
                .unwrap();
        let entry = bank.publish();
        let reference = AssetPath::inside(entry.strip_prefix(first.parent().unwrap()).unwrap());
        for title in ["Lead", "Harmony"] {
            let track = live.add_singer_track(title);
            live.project
                .track_mut(track)
                .unwrap()
                .kind
                .as_singer_mut()
                .unwrap()
                .voice = Some(auris_core::SingerVoice {
                path: reference.clone(),
                name: "Example".into(),
                consonants: None,
                levels: None,
                speaker: Some("Singer".into()),
            });
        }
        assert_eq!(live.project_voice_banks()[0].1, entry);
        live.save_in_place().unwrap();
        let job = live.begin_save_as(&scratch.join("Share.auris")).unwrap();
        assert_eq!(
            job.voice_bank_entries(),
            vec![
                ("Lead".into(), "Example".into(), reference.clone()),
                ("Harmony".into(), "Example".into(), reference.clone()),
            ]
        );
        let notices = job.voice_bank_notices();
        let library = source.parent().unwrap();
        assert_eq!(
            live.voice_notice_reader(&entry, library).unwrap()(),
            notices
        );
        let local = live
            .voice_notice_reader(&source.join("dsconfig.yaml"), library)
            .unwrap()();
        assert_eq!(
            local[Path::new("Example/LICENSE-ja.txt")].as_deref(),
            Some("規約\n第二行")
        );
        assert!(
            live.voice_notice_reader(&source.join("dsconfig.yaml"), &source)
                .is_none()
        );
        assert!(
            live.voice_notice_reader(&source.join("test.voicevox.json"), library)
                .is_none()
        );
        assert_eq!(notices.len(), 4);
        let root = reference.resolve(Some(Path::new(""))).unwrap();
        let root = root.parent().unwrap();
        assert_eq!(
            notices[&root.join("LICENSE-ja.txt")].as_deref(),
            Some("規約\n第二行")
        );
        assert_eq!(
            notices[&root.join("dsvocoder/README.md")].as_deref(),
            Some("Attribution")
        );
        assert_eq!(notices[&root.join("NOTICE")], None);
        assert_eq!(notices[&root.join("COPYING")], None);
        let shared = job
            .write_copy_without_voice_banks(&not_cancelled)
            .unwrap()
            .unwrap();
        assert!(shared.uncollected.is_empty());
        assert!(!shared.document.parent().unwrap().join("Voices").exists());
        let mut recipient = session();
        recipient.open(&shared.document).unwrap();
        for track in &recipient.project.tracks {
            let voice = recipient.singer_voice(track.id).unwrap().unwrap();
            assert_eq!(voice.path, reference);
            assert_eq!(voice.name, "Example");
            assert_eq!(voice.speaker.as_deref(), Some("Singer"));
        }
        assert_eq!(live.project_voice_banks()[0].1, entry);
        let copied = live
            .begin_save_as(&scratch.join("Second.auris"))
            .unwrap()
            .write_copy(&not_cancelled)
            .unwrap()
            .unwrap();
        assert!(copied.uncollected.is_empty());
        assert_eq!(live.path(), Some(first.as_path()));
        let mut reopened = session();
        reopened.open(&copied.document).unwrap();
        for track in &reopened.project.tracks {
            let voice = reopened.singer_voice(track.id).unwrap().unwrap();
            assert_eq!(voice.path, reference);
            assert_eq!(voice.speaker.as_deref(), Some("Singer"));
        }
        let bank = reference.resolve(copied.document.parent()).unwrap();
        assert_eq!(std::fs::read(bank).unwrap(), b"manifest");
        let parent = copied.document.parent().unwrap();
        assert_eq!(directory_entries(&parent.join("Voices")).len(), 1);
        let companion = reference.resolve(Some(parent)).unwrap();
        assert_eq!(
            std::fs::read(
                companion
                    .with_file_name("dsvocoder")
                    .join("vocoder.onnx.data")
            )
            .unwrap(),
            b"weights"
        );
    }

    #[test]
    fn collecting_needs_somewhere_to_collect_into() {
        let mut session = session();
        assert!(matches!(
            session.collect_assets(),
            Err(SessionError::NoPath)
        ));
    }

    #[test]
    fn new_project_clears_the_history_and_the_path() {
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        session.new_project();
        assert!(!session.can_undo());
        assert!(session.path().is_none());
        assert_eq!(session.project().tracks.len(), 1);
    }

    #[test]
    fn the_door_knows_whose_save_it_is_reading() {
        let scratch = Scratch::new("saved-by");
        let mut session = session();
        // Never saved: there is no save to have come from anywhere.
        assert_eq!(session.saved_by_another_build(), None);

        let path = scratch.join("mine.auris");
        session.save(&path).unwrap();
        let mut reopened = crate::session::fixtures::session();
        reopened.open(&path).unwrap();
        // This build saved it, so the door has nothing to say.
        assert_eq!(reopened.saved_by_another_build(), None);

        // The same file with another build's name on it gets the note, and the note carries
        // the name.
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace(env!("CARGO_PKG_VERSION"), "0.1.0");
        std::fs::write(&path, text).unwrap();
        reopened.open(&path).unwrap();
        assert_eq!(reopened.saved_by_another_build(), Some("0.1.0"));

        // A file from before the record existed is an older build by definition — one that
        // left no name, which is what the empty answer says.
        let unsigned: String = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|line| !line.contains("saved_by"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, unsigned).unwrap();
        reopened.open(&path).unwrap();
        assert_eq!(reopened.saved_by_another_build(), Some(""));
    }
}
