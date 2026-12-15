//! How a saved document finds the files it only names.
//!
//! A project holds [`AssetPath`]s rather than paths, and the whole of this file is the arithmetic
//! that turns one back into a file on this machine: reading everything the document names,
//! searching for what has moved, confirming a candidate by size, copying an asset into the
//! project folder, and writing back into the document whatever the search turned up.
//!
//! It is separate from `files` because the two answer to different people. A command in `files`
//! is something the user asked for and can be refused; nothing here is asked for and nothing here
//! is fatal — a font that cannot be found costs one track its sound and the project still opens.
//! See [`crate::guide::documents`] for why the search runs in two passes and why what it finds is
//! written back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::{
    AssetPath, AudioBuffer, AudioSourceBank, Project, SoundFontId, SourceId, TrackId,
};
use auris_gpu::{WaveformPeaks, compute_peaks};
use auris_io::{
    AUDIO_DIR, SoundFont, byte_size, copy_into, find_named, import_audio_file, load_soundfont,
};

use crate::error::SessionError;
use crate::render::{fill_stretches, source_at_rate};

use super::Session;

/// What kind of file a reference that could not be followed named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingAssetKind {
    /// An audio file: a clip's recording, a sampler's sample, a singer's take.
    Audio,
    /// A SoundFont some track plays a sound from.
    SoundFont,
}

/// One file the document names that this session could not find, or could not read.
///
/// What opening a project hands back, so that a frontend can say which file, what kind of file
/// and — the part a path alone never said — which tracks are silent for the want of it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct MissingAsset {
    /// The reference as the document stores it.
    pub path: PathBuf,
    /// What the file was.
    pub kind: MissingAssetKind,
    /// The tracks that play it, in track order: silent wholly or in part until it comes back.
    /// Empty for an audio file nothing in the arrangement uses any more.
    pub tracks: Vec<TrackId>,
}

impl MissingAsset {
    /// The missing file's name, for a line with no room for the whole path.
    ///
    /// Through [`AssetPath::file_name`], which reads both separators: the path is what some
    /// machine stored, and a file that is missing here is often one a different platform named.
    pub fn file_name(&self) -> String {
        AssetPath::External(self.path.clone())
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

/// The audio sources a load could not find, on their way to becoming [`MissingAsset`]s.
pub(super) type MissingSources = Vec<(SourceId, PathBuf)>;

/// How many samples one waveform bucket covers.
///
/// At 256 a five-minute stereo file's peak data stays under a megabyte while still resolving
/// individual drum hits at normal zoom levels.
const WAVEFORM_BUCKET: u32 = 256;

/// Decoded audio with waveform and render-rate conversion prepared away from the UI.
#[derive(Clone)]
pub struct PreparedAudioSource {
    pub(super) buffer: Arc<AudioBuffer>,
    render: Arc<AudioBuffer>,
    pub(super) render_rate: f64,
    waveform: Arc<WaveformPeaks>,
}

/// Prepare the expensive parts of importing one source without accessing a session.
pub fn prepare_audio_source(
    buffer: AudioBuffer,
    render_rate: f64,
) -> Result<PreparedAudioSource, SessionError> {
    if buffer.frame_count() == 0 {
        return Err(SessionError::MusicAnalysis("Audio source is empty".into()));
    }
    let buffer = Arc::new(buffer);
    let waveform = Arc::new(compute_peaks(None, &buffer, WAVEFORM_BUCKET));
    let render = source_at_rate(SourceId(0), &buffer, render_rate).ok_or_else(|| {
        SessionError::MusicAnalysis(
            "Could not convert the imported audio to the device rate".into(),
        )
    })?;
    Ok(PreparedAudioSource {
        buffer,
        render,
        render_rate,
        waveform,
    })
}

/// File-backed project state decoded without touching a live session.
pub(super) struct PreparedAssets {
    source_locations: Vec<(SourceId, AssetPath, PathBuf)>,
    bank: AudioSourceBank,
    render_bank: AudioSourceBank,
    pub(super) render_rate: f64,
    waveforms: HashMap<SourceId, Arc<WaveformPeaks>>,
    fonts: Vec<(SoundFontId, AssetPath, PathBuf, Arc<SoundFont>)>,
    missing: MissingSources,
}

/// Locates and decodes every asset in `project`, cooperatively stopping between files.
pub(super) fn prepare_project_assets(
    project: &Project,
    folder: Option<&Path>,
    render_rate: f64,
    cancelled: &AtomicBool,
) -> Option<PreparedAssets> {
    let mut search = folder
        .map(|folder| vec![folder.join(AUDIO_DIR), folder.to_path_buf()])
        .unwrap_or_default();
    search.extend(crate::library::library_roots());
    let mut prepared = PreparedAssets {
        source_locations: Vec::new(),
        bank: AudioSourceBank::new(),
        render_bank: AudioSourceBank::new(),
        render_rate,
        waveforms: HashMap::new(),
        fonts: Vec::new(),
        missing: Vec::new(),
    };

    for source in project.audio_sources.values() {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let stored = source.path.clone();
        let Some(found) = locate(&stored, folder, &search, source.byte_size) else {
            prepared
                .missing
                .push((source.id, stored.as_stored().to_path_buf()));
            continue;
        };
        match import_audio_file(&found, project.sample_rate) {
            Ok(buffer) => {
                let buffer = Arc::new(buffer);
                let peaks = compute_peaks(None, &buffer, WAVEFORM_BUCKET);
                prepared.waveforms.insert(source.id, Arc::new(peaks));
                if let Some(at_rate) = source_at_rate(source.id, &buffer, render_rate) {
                    prepared.render_bank.insert(source.id, at_rate);
                }
                prepared.bank.insert(source.id, buffer);
                remember_directory(&mut search, &found);
                prepared.source_locations.push((source.id, stored, found));
            }
            Err(error) => {
                log::warn!("could not reload {}: {error}", found.display());
                prepared
                    .missing
                    .push((source.id, stored.as_stored().to_path_buf()));
            }
        }
    }
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    // Tempo-following audio can take substantially longer than decoding. Prepare those copies on
    // the same worker too; `rebuild_graph` will then find every requested stretch already cached.
    fill_stretches(project, &mut prepared.render_bank);
    for font in project.soundfonts.values() {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let stored = font.path.clone();
        // A font that is not found is not reported from here: see `Session::missing_assets`.
        let Some(found) = locate(&stored, folder, &search, font.byte_size) else {
            continue;
        };
        match load_soundfont(&found) {
            Ok(samples) => {
                remember_directory(&mut search, &found);
                prepared.fonts.push((font.id, stored, found, samples));
            }
            Err(error) => log::warn!("could not reload {}: {error}", found.display()),
        }
    }
    (!cancelled.load(Ordering::Relaxed)).then_some(prepared)
}

impl Session {
    pub(crate) fn source_is_loaded(&self, source: SourceId) -> bool {
        self.bank.get(source).is_some()
    }

    /// Install a worker-prepared source using only short ownership handoffs.
    pub(super) fn install_prepared_audio(&mut self, id: SourceId, prepared: PreparedAudioSource) {
        self.waveforms.insert(id, prepared.waveform);
        self.render_bank.insert(id, prepared.render);
        self.bank.insert(id, prepared.buffer);
    }
    /// Installs assets already read by [`prepare_project_assets`].
    pub(super) fn install_prepared_assets(&mut self, assets: PreparedAssets) -> MissingSources {
        let PreparedAssets {
            source_locations,
            bank,
            render_bank,
            render_rate,
            waveforms,
            fonts,
            missing,
        } = assets;
        for (id, stored, found) in source_locations {
            self.relocate_source(id, &stored, &found);
        }
        // Opening clears sources first. A history restore retains older buffers for Undo.
        for (id, buffer) in bank.iter() {
            self.bank.insert(id, Arc::clone(buffer));
        }
        if self.render_bank_rate != render_rate {
            self.render_bank = AudioSourceBank::new();
        }
        for (id, buffer) in render_bank.iter() {
            self.render_bank.insert(id, Arc::clone(buffer));
        }
        for (id, key) in render_bank.stretches() {
            if let Some(buffer) = render_bank.stretched(id, key) {
                self.render_bank
                    .insert_stretched(id, key, Arc::clone(buffer));
            }
        }
        self.render_bank_rate = render_rate;
        self.waveforms.extend(waveforms);
        for (id, stored, found, font) in fonts {
            self.relocate_font(id, &stored, &found);
            self.cache_font(&found, Arc::clone(&font), false);
            self.fonts.insert(id, font);
        }
        missing
    }

    /// Reads every file the document names, reporting the audio nothing could be found for.
    ///
    /// Two passes, because the second needs what the first learned. Anything whose stored
    /// reference is still true is read straight away; only then is there a set of directories
    /// that assets are demonstrably living in, which is where the ones that moved are looked for.
    ///
    /// Fonts are read here and not reported here: [`Self::missing_assets`] says which of them
    /// are missing, once the library has had its turn.
    pub(super) fn reload_assets(&mut self) -> MissingSources {
        let rate = self.project.sample_rate;
        let folder = self.project_folder().map(Path::to_path_buf);

        let sources: Vec<(SourceId, AssetPath, u64)> = self
            .project
            .audio_sources
            .values()
            .map(|source| (source.id, source.path.clone(), source.byte_size))
            .collect();
        let fonts: Vec<(SoundFontId, AssetPath, u64)> = self
            .project
            .soundfonts
            .values()
            .map(|font| (font.id, font.path.clone(), font.byte_size))
            .collect();

        let mut search = self.search_path();
        let mut missing = Vec::new();

        for (id, stored, size) in sources {
            let Some(found) = locate(&stored, folder.as_deref(), &search, size) else {
                log::warn!("no audio file for {stored}");
                missing.push((id, stored.as_stored().to_path_buf()));
                continue;
            };
            match import_audio_file(&found, rate) {
                Ok(buffer) => {
                    self.relocate_source(id, &stored, &found);
                    remember_directory(&mut search, &found);
                    self.install_source(id, Arc::new(buffer));
                }
                Err(error) => {
                    log::warn!("could not reload {}: {error}", found.display());
                    missing.push((id, stored.as_stored().to_path_buf()));
                }
            }
        }

        for (id, stored, size) in fonts {
            let Some(found) = locate(&stored, folder.as_deref(), &search, size) else {
                continue;
            };
            match load_soundfont(&found) {
                Ok(font) => {
                    self.relocate_font(id, &stored, &found);
                    remember_directory(&mut search, &found);
                    self.cache_font(&found, Arc::clone(&font), false);
                    self.fonts.insert(id, font);
                }
                Err(error) => log::warn!("could not reload {}: {error}", found.display()),
            }
        }

        missing
    }

    /// Decodes whatever `project` names that is not loaded yet, without touching the document.
    ///
    /// For hearing a version: one that played a file since deleted from the song still names
    /// it, and the copy the decoded bank holds went when nothing could undo back to it. Nothing
    /// is relocated, since the reference belongs to the version, not to the document. Returns how
    /// many named files could not be found or read; their tracks play silence.
    pub(super) fn load_assets_for(&mut self, project: &Project) -> usize {
        let rate = self.project.sample_rate;
        let folder = self.project_folder().map(Path::to_path_buf);
        let search = self.search_path();
        let mut missing = 0;
        for source in project.audio_sources.values() {
            if self.bank.get(source.id).is_some() {
                continue;
            }
            let found = locate(&source.path, folder.as_deref(), &search, source.byte_size);
            match found.map(|found| import_audio_file(&found, rate)) {
                Some(Ok(buffer)) => self.install_source(source.id, Arc::new(buffer)),
                _ => missing += 1,
            }
        }
        for font in project.soundfonts.values() {
            if self.fonts.contains(font.id) {
                continue;
            }
            let found = locate(&font.path, folder.as_deref(), &search, font.byte_size);
            match found.map(|found| load_soundfont(&found)) {
                Some(Ok(loaded)) => self.fonts.insert(font.id, loaded),
                _ => missing += 1,
            }
        }
        missing
    }

    /// What the document names and this session does not have, with the tracks that play it.
    ///
    /// `audio` is what [`Self::reload_assets`] or [`Self::install_prepared_assets`] could not
    /// find. The fonts are worked out here instead, from what is loaded *now*, and that is why
    /// this is called after [`Self::install_library_fonts`] rather than folded into the read:
    /// the library changes the answer twice over. It drops a reference no track plays and the
    /// library no longer lists, and it re-aims a reference at the library's own copy of the same
    /// font — and a list drawn up before either reported fonts that were about to be forgotten
    /// or found. Every project saved while a font was on the shelf names that font, so the first
    /// of those warned about a file that had nothing to do with the song, in most songs.
    ///
    /// A font is reported only when a track plays it. One that nothing plays costs the song
    /// nothing by being absent, whatever the reason the document still names it.
    pub(super) fn missing_assets(&self, audio: MissingSources) -> Vec<MissingAsset> {
        let mut missing: Vec<MissingAsset> = audio
            .into_iter()
            .map(|(id, path)| MissingAsset {
                path,
                kind: MissingAssetKind::Audio,
                tracks: source_users(&self.project, id),
            })
            .collect();
        for font in self.project.soundfonts.values() {
            if self.fonts.contains(font.id) {
                continue;
            }
            // The tracks that play it *now*. A track switched to another instrument keeps its
            // preset in its state, and is not silent for the want of this font.
            let tracks: Vec<TrackId> = self
                .project
                .tracks
                .iter()
                .filter(|track| {
                    self.track_preset(track.id)
                        .is_some_and(|preset| preset.font == font.id)
                })
                .map(|track| track.id)
                .collect();
            if tracks.is_empty() {
                continue;
            }
            log::warn!("no SoundFont file for {}", font.path);
            missing.push(MissingAsset {
                path: font.path.as_stored().to_path_buf(),
                kind: MissingAssetKind::SoundFont,
                tracks,
            });
        }
        missing
    }

    /// Directories to look in for a file whose stored path has stopped being true.
    ///
    /// The project folder and its audio directory, which is where a file that travelled with the
    /// project will be. Callers add the directories that assets actually turn up in as they go,
    /// so a document naming twenty fonts in one folder finds all twenty once it has found one.
    ///
    /// Then the shipped library, because a project that names the SoundFont this application came
    /// with names it at the path it had on the machine it was saved on. Every installation has
    /// that file, somewhere of its own — so the one reference most likely to be broken by sending
    /// a project to somebody else is also the one that always has an answer.
    fn search_path(&self) -> Vec<PathBuf> {
        let mut roots = match self.project_folder() {
            Some(folder) => vec![folder.join(AUDIO_DIR), folder.to_path_buf()],
            None => Vec::new(),
        };
        roots.extend(crate::library::library_roots());
        roots
    }

    /// Looks again for the fonts the document could not find, now that `directory` is known to
    /// hold at least one of them.
    pub(super) fn recover_fonts_from(&mut self, directory: &Path) {
        let lost: Vec<(SoundFontId, AssetPath, u64)> = self
            .project
            .soundfonts
            .values()
            .filter(|font| !self.fonts.contains(font.id))
            .map(|font| (font.id, font.path.clone(), font.byte_size))
            .collect();

        let search = [directory.to_path_buf()];
        for (id, stored, size) in lost {
            let Some(name) = stored.file_name() else {
                continue;
            };
            let Some(found) = find_named(name, &search, size) else {
                continue;
            };
            match load_soundfont(&found) {
                Ok(font) => {
                    log::info!("found {} again at {}", stored, found.display());
                    self.relocate_font(id, &stored, &found);
                    self.cache_font(&found, Arc::clone(&font), false);
                    self.fonts.insert(id, font);
                }
                Err(error) => log::warn!("could not read {}: {error}", found.display()),
            }
        }
    }

    /// Copies one audio file into the project folder and points the document at the copy.
    pub(super) fn collect_source(&mut self, id: SourceId, from: &Path) -> Result<(), SessionError> {
        let folder = self
            .project_folder()
            .map(Path::to_path_buf)
            .ok_or(SessionError::NoPath)?;
        let name = copy_into(from, &folder.join(AUDIO_DIR))?;
        if let Some(source) = self.project.audio_sources.get_mut(&id) {
            source.path = AssetPath::inside(Path::new(AUDIO_DIR).join(name));
        }
        // `copy_into` either copied these bytes or found a file already holding them, so the size
        // of the source is the size of the copy the document now names.
        self.record_source_size(id, from);
        Ok(())
    }

    /// Copies one SoundFont into the project folder and points the document at the copy.
    ///
    /// Whether a font *should* be copied is policy and belongs to the callers — a font is a
    /// library shared by every project, so only [`Self::collect_assets`] brings an external one
    /// in, while [`Self::save_as`] carries across the ones this project already owns. This is the
    /// mechanism both of them use, so there is one account of what "the project owns it" means on
    /// disk.
    pub(super) fn collect_font(
        &mut self,
        id: SoundFontId,
        from: &Path,
    ) -> Result<(), SessionError> {
        let folder = self
            .project_folder()
            .map(Path::to_path_buf)
            .ok_or(SessionError::NoPath)?;
        let name = copy_into(from, &folder.join(AUDIO_DIR))?;
        let collected = Path::new(AUDIO_DIR).join(name);
        if let Some(font) = self.project.soundfonts.get_mut(&id) {
            font.path = AssetPath::inside(&collected);
        }
        if let Some(samples) = self.fonts.get(id) {
            self.cache_font(&folder.join(collected), samples, false);
        }
        Ok(())
    }

    /// Records that an audio file turned out to be somewhere other than where it was stored.
    fn relocate_source(&mut self, id: SourceId, stored: &AssetPath, found: &Path) {
        let Some(reference) = self.moved_reference(stored, found) else {
            return;
        };
        if let Some(source) = self.project.audio_sources.get_mut(&id) {
            source.path = reference;
        }
        self.record_source_size(id, found);
        self.dirty = true;
    }

    /// Records that a SoundFont turned out to be somewhere other than where it was stored.
    fn relocate_font(&mut self, id: SoundFontId, stored: &AssetPath, found: &Path) {
        let Some(reference) = self.moved_reference(stored, found) else {
            return;
        };
        if let Some(font) = self.project.soundfonts.get_mut(&id) {
            font.path = reference;
            font.byte_size = byte_size(found);
        }
        self.dirty = true;
    }

    /// Writes down how large the file an audio source names is.
    ///
    /// The fingerprint `Session::reload_assets` confirms a candidate with, so it is refreshed
    /// everywhere the reference is rewritten — a font does the same thing inline in
    /// `Session::relocate_font`, and a source needs it in three places rather than one. A file
    /// that cannot be measured records 0, which means "no fingerprint" and leaves the name to be
    /// taken on trust: the same answer a document written before the field existed gives.
    pub(super) fn record_source_size(&mut self, id: SourceId, file: &Path) {
        if let Some(source) = self.project.audio_sources.get_mut(&id) {
            source.byte_size = byte_size(file);
        }
    }

    /// How the document should refer to a file now found at `found`, or `None` when that is
    /// already what it says and nothing needs writing back.
    fn moved_reference(&self, stored: &AssetPath, found: &Path) -> Option<AssetPath> {
        let reference = match self
            .project_folder()
            .and_then(|folder| found.strip_prefix(folder).ok())
        {
            Some(relative) => AssetPath::inside(relative),
            None => AssetPath::external(found),
        };
        (&reference != stored).then_some(reference)
    }

    /// Stores decoded audio, the peaks used to draw it, and the copy the graph will render.
    pub(super) fn install_source(&mut self, id: SourceId, buffer: Arc<AudioBuffer>) {
        let peaks = compute_peaks(self.gpu.as_deref(), &buffer, WAVEFORM_BUCKET);
        self.waveforms.insert(id, Arc::new(peaks));
        if let Some(at_rate) = source_at_rate(id, &buffer, self.render_bank_rate) {
            self.render_bank.insert(id, at_rate);
        }
        self.bank.insert(id, buffer);
    }

    /// Drops everything decoded: both audio banks, the waveform cache and the fonts.
    pub(super) fn clear_sources(&mut self) {
        self.listening = Default::default();
        self.bank = AudioSourceBank::new();
        self.render_bank = AudioSourceBank::new();
        self.waveforms.clear();
        self.fonts.clear();
        self.font_cache.retain(|_, font| font.shared);
        // Another document's sound handles name its fonts by its ids.
        self.earlier_sound_scopes.clear();
    }

    /// Drops decoded sources that neither the current document nor undo/redo can restore.
    pub(super) fn prune_sources(&mut self) {
        let stale: Vec<SourceId> = self
            .waveforms
            .keys()
            .copied()
            .filter(|id| {
                !self.project.audio_sources.contains_key(id)
                    && !self.history.references_source(*id)
                    && !self
                        .audition
                        .as_ref()
                        .is_some_and(|audition| audition.project.audio_sources.contains_key(id))
            })
            .collect();
        for id in stale {
            self.bank.remove(id);
            self.render_bank.remove(id);
            self.waveforms.remove(&id);
        }
    }
}

/// The tracks that play an audio source: in a clip, as a sampler's sample, or as a sung take.
fn source_users(project: &Project, source: SourceId) -> Vec<TrackId> {
    project
        .tracks
        .iter()
        .filter(|track| {
            if let Some(audio) = track.kind.as_audio() {
                return audio.clips.iter().any(|clip| clip.source == source);
            }
            if let Some(singer) = track.kind.as_singer() {
                return singer
                    .take
                    .as_ref()
                    .is_some_and(|take| take.source == source);
            }
            track.kind.as_instrument().is_some_and(|instrument| {
                auris_sampler::takes_recordings(&instrument.instrument_id)
                    && auris_sampler::stored_zones(&instrument.instrument_state)
                        .iter()
                        .any(|zone| zone.source == source)
            })
        })
        .map(|track| track.id)
        .collect()
}

/// Where an asset's file actually is.
///
/// The stored reference when it is still true, and otherwise the first place a search turns up a
/// file of the right name — confirmed by `expected_size` where the document recorded one, so a
/// different file wearing the same name is not quietly adopted.
fn locate(
    stored: &AssetPath,
    folder: Option<&Path>,
    search: &[PathBuf],
    expected_size: u64,
) -> Option<PathBuf> {
    if let Some(direct) = stored.resolve_for_automatic_access(folder)
        && direct.is_file()
    {
        return Some(direct);
    }
    find_named(stored.file_name()?, search, expected_size)
}

/// Adds the directory holding `found` to the places later searches will look.
fn remember_directory(search: &mut Vec<PathBuf>, found: &Path) {
    let Some(directory) = found.parent() else {
        return;
    };
    if !search.iter().any(|known| known == directory) {
        search.push(directory.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{Scratch, session, write_tone};
    use auris_core::time::Ticks;

    #[test]
    fn an_audio_file_that_moved_next_to_the_project_is_found_again() {
        // A version 1 document names its audio absolutely. Copying the project folder to another
        // machine breaks that path, and the file sitting in `Audio/` is the obvious candidate.
        let scratch = Scratch::new("relocate");
        let folder = scratch.join("MySong");
        std::fs::create_dir_all(folder.join(AUDIO_DIR)).unwrap();

        let mut session = session();
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .unwrap();
        let source = session.project().audio_sources.values().next().unwrap().id;
        session.save(&folder.join("MySong.auris")).unwrap();
        // Put the file where a collected project would have it, and break the stored path.
        std::fs::rename(
            scratch.join("kick.wav"),
            folder.join(AUDIO_DIR).join("kick.wav"),
        )
        .unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&folder.join("MySong.auris")).unwrap();
        assert!(missing.is_empty(), "the file is right there: {missing:?}");
        assert_eq!(
            reopened.project().audio_sources[&source].path,
            AssetPath::inside(Path::new(AUDIO_DIR).join("kick.wav")),
            "and finding it must be written down, so it is found once rather than every time"
        );
        assert!(
            reopened.is_dirty(),
            "the repair is an unsaved change like any other"
        );
    }

    #[test]
    fn a_sample_of_the_wrong_size_wearing_the_name_is_not_adopted() {
        // A plain `save` collects nothing, so the document points outside its own folder — and
        // that file has gone. Something else called `kick.wav` is sitting in `Audio/`. Playing
        // that instead of reporting the sample missing is a wrong answer nobody is told about,
        // and Collect Assets afterwards writes it into the document for good.
        let scratch = Scratch::new("decoy");
        let folder = scratch.join("MySong");
        std::fs::create_dir_all(folder.join(AUDIO_DIR)).unwrap();

        let mut session = session();
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .unwrap();
        let source = session.project().audio_sources.values().next().unwrap().id;
        session.save(&folder.join("MySong.auris")).unwrap();

        std::fs::remove_file(scratch.join("kick.wav")).unwrap();
        write_tone(&folder.join(AUDIO_DIR).join("kick.wav"), 4_800);

        let mut reopened = self::tests::session();
        let missing = reopened.open(&folder.join("MySong.auris")).unwrap();
        assert_eq!(missing.len(), 1, "a different file is not the file");
        assert!(
            !reopened.project().audio_sources[&source].path.is_inside(),
            "and the reference must not be rewritten to point at the impostor"
        );
    }

    #[test]
    fn a_sample_of_the_right_size_wearing_the_name_is_still_found() {
        // The other half of the same rule: the size confirms a candidate, it must not veto one.
        // The copy in `Audio/` is a different file on disk holding the same bytes, which is what
        // a project someone copied folder-first looks like.
        let scratch = Scratch::new("twin");
        let folder = scratch.join("MySong");
        std::fs::create_dir_all(folder.join(AUDIO_DIR)).unwrap();

        let mut session = session();
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .unwrap();
        let source = session.project().audio_sources.values().next().unwrap().id;
        session.save(&folder.join("MySong.auris")).unwrap();

        std::fs::copy(
            scratch.join("kick.wav"),
            folder.join(AUDIO_DIR).join("kick.wav"),
        )
        .unwrap();
        std::fs::remove_file(scratch.join("kick.wav")).unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&folder.join("MySong.auris")).unwrap();
        assert!(missing.is_empty(), "the file is right there: {missing:?}");
        assert_eq!(
            reopened.project().audio_sources[&source].path,
            AssetPath::inside(Path::new(AUDIO_DIR).join("kick.wav")),
            "and finding it is written down, so it is found once rather than every time"
        );
    }

    /// A saved song with one track playing an imported font, and the font's file.
    fn song_playing_a_font(scratch: &Scratch) -> (PathBuf, PathBuf, TrackId) {
        let font_file = scratch.soundfont("Piano.sf2");
        let mut session = session();
        let font = session.import_soundfont(&font_file).unwrap();
        let track = session.add_default_instrument_track("Piano").unwrap();
        session
            .set_track_preset(
                track,
                auris_core::PresetRef {
                    font,
                    bank: 0,
                    patch: 0,
                },
            )
            .unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::project::Note::new(60, Ticks::ZERO, Ticks::QUARTER),
            )
            .unwrap();
        session.save_as(&scratch.join("Song.auris")).unwrap();
        (session.path().unwrap().to_path_buf(), font_file, track)
    }

    #[test]
    fn a_missing_font_is_reported_as_a_font_with_the_tracks_it_silences() {
        let scratch = Scratch::new("missing-font-report");
        let (document, font_file, track) = song_playing_a_font(&scratch);
        std::fs::remove_file(&font_file).unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&document).unwrap();
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(missing[0].kind, MissingAssetKind::SoundFont);
        assert_eq!(missing[0].path, font_file);
        assert_eq!(missing[0].tracks, vec![track]);

        // And the export gate sees the same track, for the same file.
        let silent = reopened.silent_tracks();
        assert_eq!(silent.len(), 1, "{silent:?}");
        assert_eq!(silent[0].track, track);
        assert_eq!(
            silent[0].cause,
            crate::prelude::SilenceCause::MissingSoundfont
        );
        assert_eq!(silent[0].soundfont.as_deref(), Some(font_file.as_path()));
    }

    #[test]
    fn a_missing_file_is_named_the_same_whichever_platform_stored_its_path() {
        for path in [r"C:\Users\me\Downloads\Grand.sf2", "/home/me/Grand.sf2"] {
            let asset = MissingAsset {
                path: path.into(),
                kind: MissingAssetKind::SoundFont,
                tracks: Vec::new(),
            };
            assert_eq!(asset.file_name(), "Grand.sf2", "{path}");
        }
    }

    #[test]
    fn a_missing_font_no_track_plays_is_not_reported() {
        // Every project saved while a font was in the library names that font. Most of them
        // never play it, and a warning about its absence on each is a warning nobody can act on:
        // twenty-seven of thirty-four workshop songs warned, and fourteen of those had no part
        // that could have been silenced by it.
        let scratch = Scratch::new("missing-font-unused");
        let font_file = scratch.soundfont("Piano.sf2");
        let mut session = session();
        session.import_soundfont(&font_file).unwrap();
        let track = session.add_default_instrument_track("Synth").unwrap();
        session.save_as(&scratch.join("Song.auris")).unwrap();
        let document = session.path().unwrap().to_path_buf();
        std::fs::remove_file(&font_file).unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&document).unwrap();
        assert!(missing.is_empty(), "{missing:?}");
        assert!(reopened.silent_tracks().is_empty());
        let _ = track;
    }

    #[test]
    fn a_missing_audio_file_names_the_track_that_plays_it() {
        let scratch = Scratch::new("missing-audio-track");
        let folder = scratch.join("MySong");
        std::fs::create_dir_all(&folder).unwrap();
        let mut session = session();
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .unwrap();
        let track = session.project().tracks.last().unwrap().id;
        session.save(&folder.join("MySong.auris")).unwrap();
        std::fs::remove_file(scratch.join("kick.wav")).unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&folder.join("MySong.auris")).unwrap();
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(missing[0].kind, MissingAssetKind::Audio);
        assert_eq!(missing[0].tracks, vec![track]);
    }

    #[test]
    fn a_file_that_is_really_gone_is_reported_rather_than_guessed_at() {
        let scratch = Scratch::new("gone");
        let folder = scratch.join("MySong");
        std::fs::create_dir_all(&folder).unwrap();

        let mut session = session();
        session
            .import_audio(&scratch.tone("kick.wav"), Ticks::ZERO)
            .unwrap();
        session.save(&folder.join("MySong.auris")).unwrap();
        std::fs::remove_file(scratch.join("kick.wav")).unwrap();

        let mut reopened = self::tests::session();
        let missing = reopened.open(&folder.join("MySong.auris")).unwrap();
        assert_eq!(missing.len(), 1, "the project opens, and says what is gone");
        assert_eq!(reopened.project().tracks.len(), 1);
    }
}
