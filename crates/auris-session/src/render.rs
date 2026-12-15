//! Offline rendering, detached from the session that produced it.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::param::gain_to_db;
use auris_core::project::{TrackKind, UNSTRETCHED, stretch_key};
use auris_core::time::Ticks;
use auris_core::{AudioBuffer, AudioSourceBank, PluginRegistry, Project, SourceId, TrackId};
use auris_dsp::stretch::time_stretch;
use auris_engine::{
    OfflineOptions, OfflineRender, OfflineStreamError, PlacedEffects, PlacedInstruments,
    RENDER_CHANNELS, RenderProgress,
};
use auris_io::{
    AudioExportFormat, AudioExportSettings, AudioExportWriter, WavExportSettings, resample_buffer,
};

use crate::error::SessionError;

/// A snapshot of the open document paths that an audio export must not replace.
///
/// Path resolution and metadata reads happen only when the guard is checked, so a frontend can
/// capture this beside a [`RenderJob`] and run both on the same worker. The snapshot deliberately
/// includes external SoundFonts and singer voices as well as imported audio: choosing one of those
/// files in a save dialog must never turn an export into a destructive edit of the project.
#[derive(Clone, Debug)]
pub struct ExportGuard {
    audio_dir: PathBuf,
    document: Option<PathBuf>,
    assets: Vec<PathBuf>,
}

impl ExportGuard {
    /// Refuses a mix or cycle destination that aliases a project file or lives in its Audio folder.
    pub fn check_file(&self, destination: &Path) -> Result<(), SessionError> {
        let resolved = resolve_destination(destination)?;
        let audio = resolve_destination(&self.audio_dir)?;
        if path_starts_with(&resolved, &audio) {
            return Err(unsafe_export(
                destination,
                "choose a file outside the project's Audio folder",
            ));
        }
        if let Some(document) = &self.document
            && paths_alias(destination, &resolved, document)?
        {
            return Err(unsafe_export(
                destination,
                "this is the open project document; choose another file",
            ));
        }
        for asset in &self.assets {
            if paths_alias(destination, &resolved, asset)? {
                return Err(unsafe_export(
                    destination,
                    "this file is used by the open project; choose another file",
                ));
            }
        }
        Ok(())
    }

    /// Refuses a stem folder containing project assets or any pre-existing planned stem path.
    ///
    /// Stem export has no per-file replacement prompt. Requiring every planned path to be absent
    /// keeps a repeated export from silently truncating a previous delivery.
    pub fn check_stems(&self, folder: &Path, planned: &[PathBuf]) -> Result<(), SessionError> {
        let resolved_folder = resolve_destination(folder)?;
        let audio = resolve_destination(&self.audio_dir)?;
        if path_starts_with(&resolved_folder, &audio) || path_starts_with(&audio, &resolved_folder)
        {
            return Err(unsafe_export(
                folder,
                "choose an empty folder outside the project's Audio folder",
            ));
        }
        if let Some(document) = &self.document {
            let document = resolve_destination(document)?;
            if path_starts_with(&document, &resolved_folder) {
                return Err(unsafe_export(
                    folder,
                    "the folder contains the open project document; choose another folder",
                ));
            }
        }
        for asset in &self.assets {
            let resolved_asset = resolve_destination(asset)?;
            if path_starts_with(&resolved_asset, &resolved_folder) {
                return Err(unsafe_export(
                    folder,
                    "the folder contains a file used by the open project; choose another folder",
                ));
            }
        }
        for path in planned {
            match fs::symlink_metadata(path) {
                Ok(_) => {
                    return Err(unsafe_export(
                        path,
                        "a stem with this name already exists; choose an empty or different folder",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(unsafe_export(
                        path,
                        format!("the destination could not be inspected safely: {error}"),
                    ));
                }
            }
        }
        Ok(())
    }
}

impl crate::Session {
    /// Captures the open project's paths for worker-side audio-export validation.
    pub fn export_guard(&self) -> ExportGuard {
        let folder = self
            .project_folder()
            .expect("every session has a working project folder");
        let mut assets: Vec<PathBuf> = self
            .project()
            .audio_sources
            .values()
            .map(|source| &source.path)
            .chain(self.project().soundfonts.values().map(|font| &font.path))
            .filter_map(|asset| asset.resolve(Some(folder)))
            .collect();
        assets.extend(
            self.project()
                .tracks
                .iter()
                .filter_map(|track| track.kind.as_singer()?.voice.as_ref())
                .filter_map(|voice| voice.path.resolve(Some(folder))),
        );
        ExportGuard {
            audio_dir: folder.join(auris_io::AUDIO_DIR),
            document: self.path().map(Path::to_path_buf),
            assets,
        }
    }
}

fn unsafe_export(path: &Path, reason: impl Into<String>) -> SessionError {
    SessionError::UnsafeExportDestination {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

/// Resolves symlinks through the nearest existing ancestor, including for a new output file.
fn resolve_destination(path: &Path) -> Result<PathBuf, SessionError> {
    let mut cursor = std::path::absolute(path).map_err(|error| {
        unsafe_export(
            path,
            format!("the destination could not be made absolute: {error}"),
        )
    })?;
    let mut missing = Vec::new();
    loop {
        match fs::symlink_metadata(&cursor) {
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(name) = cursor.file_name().map(ToOwned::to_owned) else {
                    return Err(unsafe_export(
                        path,
                        "no existing parent folder could be found",
                    ));
                };
                missing.push(name);
                if !cursor.pop() {
                    return Err(unsafe_export(
                        path,
                        "no existing parent folder could be found",
                    ));
                }
            }
            Err(error) => {
                return Err(unsafe_export(
                    path,
                    format!("the destination could not be inspected safely: {error}"),
                ));
            }
        }
    }
    let mut resolved = cursor.canonicalize().map_err(|error| {
        unsafe_export(
            path,
            format!("the destination could not be resolved safely: {error}"),
        )
    })?;
    for name in missing.into_iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

fn paths_alias(
    destination: &Path,
    resolved_destination: &Path,
    protected: &Path,
) -> Result<bool, SessionError> {
    let resolved_protected = resolve_destination(protected)?;
    if path_eq(resolved_destination, &resolved_protected) {
        return Ok(true);
    }
    same_existing_file(destination, protected).map_err(|error| {
        unsafe_export(
            destination,
            format!("the destination identity could not be checked safely: {error}"),
        )
    })
}

const CASE_INSENSITIVE_PATHS: bool = cfg!(any(target_os = "windows", target_os = "macos"));

fn path_eq(left: &Path, right: &Path) -> bool {
    path_eq_for(left, right, CASE_INSENSITIVE_PATHS)
}

fn path_eq_for(left: &Path, right: &Path, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    } else {
        left == right
    }
}

fn path_starts_with(path: &Path, parent: &Path) -> bool {
    path_starts_with_for(path, parent, CASE_INSENSITIVE_PATHS)
}

fn path_starts_with_for(path: &Path, parent: &Path, case_insensitive: bool) -> bool {
    if case_insensitive {
        let path: Vec<_> = path
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        let parent: Vec<_> = parent
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        path.len() >= parent.len()
            && path
                .iter()
                .zip(parent.iter())
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
    } else {
        path.starts_with(parent)
    }
}

fn same_existing_file(left: &Path, right: &Path) -> io::Result<bool> {
    match same_file::is_same_file(left, right) {
        Ok(same) => Ok(same),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// `buffer` at `rate`, or `None` when it could not be converted.
///
/// The render graph reads a clip's samples one for one against the timeline, so a source has to
/// be at the rate the graph renders at before it is handed over. A buffer already there is shared
/// rather than copied, which is what makes the usual case — a device agreeing with the project —
/// free.
pub(crate) fn source_at_rate(
    id: SourceId,
    buffer: &Arc<AudioBuffer>,
    rate: f64,
) -> Option<Arc<AudioBuffer>> {
    if buffer.sample_rate() == rate {
        return Some(Arc::clone(buffer));
    }
    match resample_buffer(buffer, rate) {
        Ok(resampled) => Some(Arc::new(resampled)),
        // Handing the graph a source at the wrong rate would play it at the wrong speed and
        // finish it in the wrong place, which is worse than not playing it: a clip that is
        // silent is obviously wrong, one that drifts is not. The warning says which it was.
        Err(error) => {
            log::warn!(
                "source {} could not be converted to {rate} Hz ({error}); its clips are silent",
                id.0
            );
            None
        }
    }
}

/// Stretches whatever the project's clips ask for, and drops whatever they no longer do.
///
/// The renderer plays a clip that follows the tempo out of a *stretched copy* of its source, and
/// looks that copy up by the same number the clip works its stretch out to. Making them is this
/// side's job: a time stretcher allocates the whole output and costs tens of operations a sample,
/// which is a thing to do while a graph is being built and never on the audio thread.
///
/// Cached across rebuilds, because a rebuild happens on every structural edit and re-stretching a
/// three-minute source each time somebody moves a clip would be seconds of the window not
/// answering. What is *not* cached is anything the project has stopped asking for — dragging a
/// tempo from 90 to 140 asks for a copy at every value it passes through, and only the last of
/// them is ever played.
pub(crate) fn fill_stretches(project: &Project, bank: &mut AudioSourceBank) {
    let mut wanted: HashSet<(SourceId, u32)> = HashSet::new();
    for track in &project.tracks {
        let Some(audio) = track.kind.as_audio() else {
            continue;
        };
        for clip in &audio.clips {
            let stretch = clip.stretch_in(&project.tempo_map);
            let key = stretch_key(stretch);
            if key == UNSTRETCHED || !wanted.insert((clip.source, key)) {
                continue;
            }
            if bank.stretched(clip.source, key).is_some() {
                continue;
            }
            let Some(source) = bank.get(clip.source) else {
                continue;
            };
            bank.insert_stretched(clip.source, key, Arc::new(time_stretch(source, stretch)));
        }
    }
    bank.retain_stretched(&|source, key| wanted.contains(&(source, key)));
}

/// A copy of `bank` with every source at `rate`.
pub(crate) fn bank_at_rate(bank: &AudioSourceBank, rate: f64) -> AudioSourceBank {
    let mut converted = AudioSourceBank::new();
    for (id, buffer) in bank.iter() {
        if let Some(buffer) = source_at_rate(id, buffer, rate) {
            converted.insert(id, buffer);
        }
    }
    converted
}

/// What an export produced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportSummary {
    /// Length of the rendered audio in seconds, including the effect tail.
    pub seconds: f64,
    /// Frames written per channel.
    pub frames: u64,
    /// Channels written.
    pub channels: usize,
    /// Loudest sample in the render, in dBFS.
    pub peak_db: f32,
}

/// A self-contained copy of everything a render needs.
///
/// Rendering a long project takes seconds, so a GUI runs it off the main thread — but the
/// session is not `Send` in spirit (it owns an audio device) and must stay editable meanwhile.
/// A job captures the document, the sample bank and the registry, all of which are cheap to
/// clone and `Send`, so the render sees a consistent snapshot and later edits cannot disturb it.
///
/// Hosted plugins are the exception that stops this being cloneable. The half of a CLAP plugin
/// that renders is `Send` and travels here happily; the half that could *make* another one is not
/// and stays in the session. So a job carries the effects themselves, and there is exactly one
/// job per set of them.
pub struct RenderJob {
    project: Project,
    bank: AudioSourceBank,
    registry: Arc<PluginRegistry>,
    /// Effects the session built because the registry could not. Taken by the render.
    placed: PlacedEffects,
    /// Instruments the session built, for the same reason.
    instruments: PlacedInstruments,
    /// The rate `placed` and `instruments` were activated at. A hosted plugin learns its rate
    /// once, at activation, and cannot be told another from here; run at any other rate it
    /// plays out of tune rather than failing, so a render at a different rate is refused.
    hosted_rate: f64,
}

impl RenderJob {
    /// Refuse the silent-source and bypass fallbacks that ordinary playback permits.
    pub(crate) fn validate_complete(&self) -> Result<(), SessionError> {
        for strip in self
            .project
            .tracks
            .iter()
            .map(|track| &track.mixer)
            .chain([&self.project.master])
        {
            for slot in &strip.effects {
                let available = if slot.is_hosted() {
                    self.placed.contains_key(&slot.id)
                } else {
                    self.registry.has_effect(&slot.effect_id)
                };
                if !available {
                    return Err(SessionError::RenderSource(format!(
                        "effect {} is unavailable",
                        slot.effect_id
                    )));
                }
            }
        }
        for track in &self.project.tracks {
            if let Some(instrument) = track.kind.as_instrument() {
                let available = if instrument.is_hosted() {
                    self.instruments.contains_key(&track.id)
                } else {
                    self.registry.has_instrument(&instrument.instrument_id)
                };
                if !available {
                    return Err(SessionError::RenderSource(format!(
                        "instrument on {} is unavailable",
                        track.name
                    )));
                }
            }
            let sources: Vec<_> = match &track.kind {
                TrackKind::Audio(audio) => audio.clips.iter().map(|clip| clip.source).collect(),
                TrackKind::Singer(singer) => singer.take.iter().map(|take| take.source).collect(),
                _ => Vec::new(),
            };
            for source in sources {
                let Some(audio) = self.bank.get(source) else {
                    return Err(SessionError::RenderSource(format!(
                        "audio on {} is unavailable",
                        track.name
                    )));
                };
                if !audio.sample_rate().is_finite()
                    || audio.sample_rate() <= 0.0
                    || audio.frame_count() == 0
                    || audio
                        .channels()
                        .iter()
                        .flatten()
                        .any(|sample| !sample.is_finite())
                {
                    return Err(SessionError::RenderSource(format!(
                        "audio on {} is empty or invalid",
                        track.name
                    )));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn restrict_to_source(&mut self, project: Project, track: TrackId) {
        self.project = project;
        self.placed.clear();
        self.instruments.retain(|id, _| *id == track);
    }

    pub(crate) fn has_placed_instrument(&self, track: TrackId) -> bool {
        self.instruments.contains_key(&track)
    }

    pub(crate) fn new(
        project: Project,
        bank: AudioSourceBank,
        registry: Arc<PluginRegistry>,
        placed: PlacedEffects,
        instruments: PlacedInstruments,
    ) -> Self {
        Self {
            hosted_rate: project.sample_rate,
            project,
            bank,
            registry,
            placed,
            instruments,
        }
    }

    /// Records the rate the hosted plugins were activated at, when it is not the project's.
    pub(crate) fn with_hosted_rate(mut self, rate: f64) -> Self {
        self.hosted_rate = rate;
        self
    }

    /// Refuses a render at a rate the hosted plugins were not activated at.
    fn check_hosted_rate(&self, rate: f64) -> Result<(), SessionError> {
        if (self.placed.is_empty() && self.instruments.is_empty())
            || (rate - self.hosted_rate).abs() < 0.5
        {
            return Ok(());
        }
        Err(SessionError::RenderSource(format!(
            "hosted plugins were prepared at {} Hz and cannot render at {} Hz; \
             build the job with Session::render_job_at",
            self.hosted_rate, rate
        )))
    }

    /// The document this job will render.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Fingerprint the decoded buffers actually used by this captured render.
    pub(crate) fn audio_content_identity(&self) -> serde_json::Value {
        use sha2::{Digest, Sha256};
        serde_json::json!(self.project.audio_sources.keys().map(|id|{
            let content=self.bank.get(*id).map(|audio|{
                let mut hash=Sha256::new();
                for channel in audio.channels() { for sample in channel {hash.update(sample.to_le_bytes());} }
                serde_json::json!({"frames":audio.frame_count(),"channels":audio.channels().len(),"sample_rate":audio.sample_rate(),"planar_float32_sha256":hex::encode(hash.finalize())})
            });
            serde_json::json!({"source":id,"loaded":content})
        }).collect::<Vec<_>>())
    }

    /// Captures one repetition of the project's cycle region at the requested render rate.
    /// Instruments and effects are warmed up first; the file has exactly the cycle's length.
    ///
    /// `None` when the project has no region, or the region is empty. Whether cycling is
    /// *enabled* is deliberately not consulted: the region is a marked span of the song, and
    /// exporting that span is meaningful whether or not playback happens to be looping over it
    /// right now.
    pub fn loop_options(&self, options: OfflineOptions) -> Option<OfflineOptions> {
        self.cycle_options(self.project.loop_region?, options)
    }

    fn cycle_options(
        &self,
        (start, end): (Ticks, Ticks),
        options: OfflineOptions,
    ) -> Option<OfflineOptions> {
        let (start, end) = (start.max_zero(), end.max_zero());
        if end <= start {
            return None;
        }
        let rate = options.sample_rate.unwrap_or(self.project.sample_rate);
        let start_frames = self.project.tempo_map.ticks_to_samples(start, rate).raw();
        let end_frames = self.project.tempo_map.ticks_to_samples(end, rate).raw();
        Some(OfflineOptions {
            looping: true,
            include_tail: false,
            ..options.with_range(start_frames, end_frames)
        })
    }

    /// Renders what a listener auditions, at `rate`, and where its playback wraps to.
    ///
    /// A song that plays once is rendered whole, with its tail when `include_tail` asks. A loop
    /// song — looping on, and a region holding all the music — is the lead-in before the region
    /// rendered as written, followed by exactly one cycle captured the way
    /// [`loop_options`](Self::loop_options) captures it: warmed up first, so the reverb and the
    /// releases ringing over the loop's end are already sounding at its start. Wrapping from the
    /// last frame back to the returned start is then seamless, which a whole-song render with its
    /// tail never is. The lead-in is what keeps an intro heard before the loop takes over.
    pub fn render_audition(
        &mut self,
        rate: f64,
        include_tail: bool,
        progress: &mut RenderProgress<'_>,
    ) -> Result<(AudioBuffer, Option<f64>), SessionError> {
        let whole = OfflineOptions {
            sample_rate: Some(rate),
            include_tail,
            ..Default::default()
        };
        let cycle = crate::audition::audition_loop(&self.project)
            .and_then(|region| self.cycle_options(region, whole.clone()));
        let Some(cycle) = cycle else {
            return Ok((self.render(&whole, progress)?, None));
        };
        let lead_frames = cycle.start_frames;
        let looped = self.render(&cycle, progress)?;
        if lead_frames == 0 {
            return Ok((looped, Some(0.0)));
        }
        let lead = self.render(
            &OfflineOptions {
                include_tail: false,
                ..whole.with_range(0, lead_frames)
            },
            progress,
        )?;
        let channels = lead
            .channels()
            .iter()
            .zip(looped.channels())
            .map(|(lead, cycle)| lead.iter().chain(cycle).copied().collect())
            .collect();
        let audio = AudioBuffer::from_planar(channels, rate)?;
        Ok((audio, Some(lead_frames as f64 / rate)))
    }

    /// Renders to a buffer, reporting progress and taking a cancellation through `progress`.
    ///
    /// An export can be asked for any rate, including one the sources were never decoded at, so
    /// the bank is converted to whatever this render will run at before it is handed over.
    pub fn render(
        &mut self,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<AudioBuffer, SessionError> {
        self.render_target(None, options, progress)
    }

    /// Render the mix, optionally listening through one track's solo routing.
    pub(crate) fn render_target(
        &mut self,
        track: Option<TrackId>,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<AudioBuffer, SessionError> {
        let single = track.map(|id| [id]);
        self.render_tracks(single.as_ref().map(AsRef::as_ref), options, progress)
    }

    /// Render the mix, optionally soloing a non-empty subset of tracks through their normal
    /// bus routing without mutating mixer solo/mute switches.
    pub(crate) fn render_tracks(
        &mut self,
        tracks: Option<&[TrackId]>,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<AudioBuffer, SessionError> {
        let mut render = self.offline_render_tracks(tracks, options)?;
        let mut audio = render.buffer()?;
        render.render(&mut audio, progress)?;
        Ok(audio)
    }

    /// Builds one render pass without allocating its duration-sized output.
    fn offline_render(
        &mut self,
        track: Option<TrackId>,
        options: &OfflineOptions,
    ) -> Result<OfflineRender, SessionError> {
        let single = track.map(|id| [id]);
        self.offline_render_tracks(single.as_ref().map(AsRef::as_ref), options)
    }

    /// Builds one render pass with optional multi-track soloing.
    fn offline_render_tracks(
        &mut self,
        tracks: Option<&[TrackId]>,
        options: &OfflineOptions,
    ) -> Result<OfflineRender, SessionError> {
        let rate = options.sample_rate.unwrap_or(self.project.sample_rate);
        self.check_hosted_rate(rate)?;
        let mut bank = bank_at_rate(&self.bank, rate);
        // An export builds its own graph from its own bank, so it stretches its own copies. They
        // are made at the rate the export runs at, which is the rate the clips are measured
        // against — a copy borrowed from the session's bank would be at the *device's*.
        fill_stretches(&self.project, &mut bank);
        let mut render = OfflineRender::new(
            &self.project,
            &bank,
            &self.registry,
            &mut self.placed,
            &mut self.instruments,
            options,
        )?;
        if let Some(tracks) = tracks
            && !tracks.is_empty()
        {
            render.set_audible(&self.project.soloed_tracks(tracks));
        }
        Ok(render)
    }

    /// Renders and writes an audio file in the selected format.
    ///
    /// The file is written at the rate the project was rendered at, not at whatever the
    /// settings say, because the two disagreeing would resample the audio by accident: the
    /// header would claim a rate the samples were never produced at.
    pub fn render_to_audio(
        &mut self,
        path: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<ExportSummary, SessionError> {
        let (writer, summary) =
            self.render_audio_writer(None, path, settings, options, progress)?;
        writer.finish_with_commit(|| progress.begin_commit())?;
        progress.report(1.0);
        Ok(summary)
    }

    /// Capture exact stereo float samples, optionally priming effects from timeline zero.
    pub(crate) fn stage_analysis_export(
        &mut self,
        path: &Path,
        options: &OfflineOptions,
        track: Option<TrackId>,
        context_from_start: bool,
        progress: &mut RenderProgress<'_>,
    ) -> Result<auris_io::StagedAudioExport, SessionError> {
        let skip = if context_from_start {
            options.start_frames
        } else {
            0
        };
        let mut performed = options.clone();
        performed.start_frames -= skip;
        let mut render = self.offline_render(track, &performed)?;
        let frames = (options.end_frames.unwrap_or(0) - options.start_frames) as usize;
        let settings = auris_io::WavExportSettings {
            sample_rate: render.sample_rate().round() as u32,
            bit_depth: auris_io::WavBitDepth::Float32,
            dither: false,
        };
        let mut writer =
            AudioExportWriter::create(path, RENDER_CHANNELS, frames, &settings.into())?;
        let mut cursor = 0u64;
        let mut written = 0usize;
        let streamed = render.render_streamed(progress, |block| {
            let count = block.frame_count();
            let from = skip.saturating_sub(cursor).min(count as u64) as usize;
            cursor += count as u64;
            if from == count {
                return Ok(());
            }
            // Only a block-sized copy is needed, including when the boundary splits a block.
            let mut output = AudioBuffer::new(RENDER_CHANNELS, count - from, block.sample_rate());
            for channel in 0..RENDER_CHANNELS {
                let samples = &block.channel(channel)[from..];
                if samples.iter().any(|sample| !sample.is_finite()) {
                    return Err(auris_io::IoError::WavWrite(
                        "Non-finite analysis samples".into(),
                    ));
                }
                output.channel_mut(channel).copy_from_slice(samples);
            }
            written += output.frame_count();
            writer.write(&output)
        });
        match streamed {
            Ok(()) => {}
            Err(OfflineStreamError::Render(error)) => return Err(error.into()),
            Err(OfflineStreamError::Sink(error)) => return Err(error.into()),
        }
        if written != frames {
            return Err(SessionError::RenderSource(
                "Analysis renderer returned an incomplete range".into(),
            ));
        }
        Ok(writer.finish_staged()?)
    }

    fn render_audio_writer(
        &mut self,
        track: Option<TrackId>,
        path: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<(AudioExportWriter, ExportSummary), SessionError> {
        let mut render = self.offline_render(track, options)?;
        let rendered_rate = render.sample_rate();
        let settings = AudioExportSettings {
            sample_rate: rendered_rate.round().max(1.0) as u32,
            ..*settings
        };
        let frames = render.frames();
        let mut writer = AudioExportWriter::create(path, RENDER_CHANNELS, frames, &settings)?;
        let mut peak = 0.0f32;
        let streamed = progress.within(0.0, 0.99, |progress| {
            render.render_streamed(progress, |block| {
                peak = peak.max(block.peak());
                writer.write(block)
            })
        });
        match streamed {
            Ok(()) => {}
            Err(OfflineStreamError::Render(error)) => return Err(error.into()),
            Err(OfflineStreamError::Sink(error)) => return Err(error.into()),
        }
        Ok((
            writer,
            ExportSummary {
                seconds: frames as f64 / rendered_rate,
                frames: frames as u64,
                channels: RENDER_CHANNELS,
                peak_db: gain_to_db(peak),
            },
        ))
    }

    /// Renders and writes a WAV file.
    ///
    /// Kept as the format-specific convenience used by command-line callers.
    pub fn render_to_wav(
        &mut self,
        path: &Path,
        settings: &WavExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<ExportSummary, SessionError> {
        self.render_to_audio(path, &(*settings).into(), options, progress)
    }
}

/// One stem of a stem export: which track it is, and what became of it.
#[derive(Clone, Debug, PartialEq)]
pub struct StemSummary {
    /// The track the stem is of.
    pub track: TrackId,
    /// The track's name, which is also what the file is called.
    pub name: String,
    /// Where it was written.
    pub path: PathBuf,
    /// What the render produced: its length, its peak, and how many channels it has.
    pub summary: ExportSummary,
}

/// A stem export that stopped after writing one or more complete files.
#[derive(Debug)]
pub struct StemRenderFailure {
    /// The error that stopped the export.
    pub error: SessionError,
    /// Complete stem files written before the error.
    pub written: Vec<StemSummary>,
}

/// The tracks a stem export would write a file for, in project order.
///
/// **Tracks that make a sound of their own**, which is every kind but a bus. What comes out of a
/// bus is already in the stems of the tracks feeding it — a reverb bus exported beside the tracks
/// sent to it would be that reverb twice over when the stems are added back together.
///
/// **Muted tracks are left out**, so the set of stems is the mix taken apart rather than the mix
/// plus a handful of silent files nobody asked for. A solo is ignored: it is how somebody is
/// listening this minute, and an export that obeyed it would hand over one stem of a piece with
/// twenty.
pub fn stem_tracks(project: &Project) -> Vec<(TrackId, String)> {
    stem_sources(project)
        .map(|track| (track.id, track.name.clone()))
        .collect()
}

fn stem_sources(project: &Project) -> impl Iterator<Item = &auris_core::project::Track> {
    project
        .tracks
        .iter()
        .filter(|track| !track.mixer.mute && !matches!(track.kind, TrackKind::Bus))
}

/// Pair each exported track with its collision-free file name in render order.
/// Filter this iterator only after naming, since other instruments reserve names too.
pub fn stem_files(
    project: &Project,
    format: AudioExportFormat,
) -> impl Iterator<Item = (&auris_core::project::Track, String)> {
    let mut taken = HashSet::new();
    stem_sources(project).map(move |track| (track, stem_file_name(&track.name, format, &mut taken)))
}

/// A file name for a stem, unique within `taken`, which it is added to.
///
/// Two tracks may have the same name — nothing stops it and duplicating a track is how it usually
/// happens — and two stems that agreed on a file name would leave one of them holding the other's
/// audio. The second is numbered.
pub(crate) fn stem_file_name(
    name: &str,
    format: AudioExportFormat,
    taken: &mut HashSet<String>,
) -> String {
    let base = sanitised_name(name);
    let extension = format.extension();
    let mut candidate = format!("{base}.{extension}");
    let mut number = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{base} {number}.{extension}");
        number += 1;
    }
    candidate
}

/// A track name with everything a file name cannot hold taken out.
///
/// A track may be called anything at all, including things a filesystem will refuse — `Gtr/Bass`
/// is one slash away from being a directory that does not exist. What is left is trimmed, and an
/// empty result falls back rather than producing a file called nothing.
fn sanitised_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        return "Track".to_string();
    }
    // Windows reserves these device names even when another extension follows them: `CON.wav`
    // and `con.mix.wav` both address the console rather than a normal file. Stem names are made
    // portable on every platform so a project prepared on macOS does not fail only when its
    // export is repeated on Windows.
    let device = trimmed.split('.').next().unwrap_or(trimmed).trim_end();
    let upper = device.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || upper
            .strip_prefix("COM")
            .or_else(|| upper.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
    match reserved {
        true => format!("_{trimmed}"),
        false => trimmed.to_string(),
    }
}

impl RenderJob {
    /// The tracks [`Self::render_stems`] would write a file for.
    ///
    /// Asked separately so a caller can refuse before it has collected a folder from somebody, and
    /// so a progress bar knows how many renders it is waiting for.
    pub fn stem_tracks(&self) -> Vec<(TrackId, String)> {
        stem_tracks(&self.project)
    }

    /// Exact paths a stem export would create, including duplicate-name disambiguation.
    ///
    /// A frontend uses this before rendering so it can reject a non-empty destination without
    /// first truncating the earlier stems. This and [`Self::render_audio_stems`] deliberately use
    /// the same name generator.
    pub fn stem_paths(&self, folder: &Path, format: AudioExportFormat) -> Vec<PathBuf> {
        stem_files(&self.project, format)
            .map(|(_, name)| folder.join(name))
            .collect()
    }

    /// Renders one WAV file per track into `folder`, and says what each of them was.
    ///
    /// A stem is **the track as it is heard when it alone is soloed**, so it carries the buses it
    /// is routed through and whatever those buses do to it — a part sent to a reverb arrives with
    /// its reverb, which is the difference between a stem somebody can mix with and a dry file
    /// they have to rebuild the session around. [`stem_tracks`] says which tracks get one.
    ///
    /// Two things follow from that and are worth knowing before the files are handed to anybody:
    ///
    /// * **The master chain is in every stem**, because a stem is what the mix sounds like with
    ///   one part in it. Where that chain is linear the stems add back up to the mix exactly;
    ///   where it is a limiter or a compressor they do not, because each stem was limited on its
    ///   own. A master chain that has to survive being taken apart is one to bypass first.
    /// * **One graph, played once per track.** Building it again per stem would instantiate every
    ///   hosted plugin again, and rendering is what takes the time anyway — see
    ///   [`OfflineRender`].
    ///
    /// The folder must exist. Progress runs from 0 to 1 across the whole set, and a cancellation
    /// leaves the stems already written where they are: they are finished files, and deleting
    /// them would throw away the part of the export that succeeded.
    pub fn render_stems(
        &mut self,
        folder: &Path,
        settings: &WavExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<Vec<StemSummary>, SessionError> {
        self.render_audio_stems(folder, &(*settings).into(), options, progress)
    }

    /// Renders one file per track using the selected audio format.
    pub fn render_audio_stems(
        &mut self,
        folder: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<Vec<StemSummary>, SessionError> {
        self.render_audio_stems_with_partial(folder, settings, options, progress)
            .map_err(|failure| failure.error)
    }

    /// Like [`Self::render_audio_stems`], retaining completed files after a later failure.
    pub fn render_audio_stems_with_partial(
        &mut self,
        folder: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
    ) -> Result<Vec<StemSummary>, StemRenderFailure> {
        let tracks = stem_tracks(&self.project);
        if tracks.is_empty() {
            return Err(StemRenderFailure {
                error: SessionError::NothingToStem,
                written: Vec::new(),
            });
        }
        let rate = options.sample_rate.unwrap_or(self.project.sample_rate);
        if let Err(error) = self.check_hosted_rate(rate) {
            return Err(StemRenderFailure {
                error,
                written: Vec::new(),
            });
        }
        let mut bank = bank_at_rate(&self.bank, rate);
        fill_stretches(&self.project, &mut bank);

        let mut render = OfflineRender::new(
            &self.project,
            &bank,
            &self.registry,
            &mut self.placed,
            &mut self.instruments,
            options,
        )
        .map_err(|error| StemRenderFailure {
            error: error.into(),
            written: Vec::new(),
        })?;
        let settings = AudioExportSettings {
            sample_rate: render.sample_rate().round().max(1.0) as u32,
            ..*settings
        };
        let frames = render.frames();
        let seconds = frames as f64 / render.sample_rate();
        let span = 1.0 / tracks.len() as f32;
        let mut taken = HashSet::new();
        let mut stems = Vec::with_capacity(tracks.len());
        for (index, (track, name)) in tracks.into_iter().enumerate() {
            render.set_audible(&self.project.soloed_alone(track));
            let path = folder.join(stem_file_name(&name, settings.format, &mut taken));
            let mut peak = 0.0f32;
            match progress.within(index as f32 * span, span, |progress| {
                let mut writer =
                    AudioExportWriter::create(&path, RENDER_CHANNELS, frames, &settings)?;
                let streamed = progress.within(0.0, 0.99, |progress| {
                    render.render_streamed(progress, |block| {
                        peak = peak.max(block.peak());
                        writer.write(block)
                    })
                });
                match streamed {
                    Ok(()) => {}
                    Err(OfflineStreamError::Render(error)) => return Err(error.into()),
                    Err(OfflineStreamError::Sink(error)) => return Err(error.into()),
                }
                writer.finish_noclobber_with_commit(|| progress.begin_commit())?;
                progress.report(1.0);
                Ok::<(), SessionError>(())
            }) {
                Ok(()) => {}
                Err(error) => {
                    return Err(StemRenderFailure {
                        error,
                        written: stems,
                    });
                }
            };
            stems.push(StemSummary {
                track,
                name,
                path,
                summary: ExportSummary {
                    seconds,
                    frames: frames as u64,
                    channels: RENDER_CHANNELS,
                    peak_db: gain_to_db(peak),
                },
            });
        }
        Ok(stems)
    }
}

impl RenderJob {
    /// Plays the one graph once per pass and hands every rendered block to `sink`.
    ///
    /// A pass of `None` hears every track — the mix with solos ignored, which is what a check of
    /// the song wants rather than what somebody happens to be monitoring — and `Some(track)` hears
    /// that track as its stem would. The graph is built once, for the reason
    /// [`Self::render_stems`] gives. Returns the rate the passes ran at.
    pub(crate) fn render_passes(
        &mut self,
        passes: &[Option<TrackId>],
        options: &OfflineOptions,
        progress: &mut RenderProgress<'_>,
        mut sink: impl FnMut(usize, &AudioBuffer),
    ) -> Result<f64, SessionError> {
        let rate = options.sample_rate.unwrap_or(self.project.sample_rate);
        self.check_hosted_rate(rate)?;
        let mut bank = bank_at_rate(&self.bank, rate);
        fill_stretches(&self.project, &mut bank);
        let mut render = OfflineRender::new(
            &self.project,
            &bank,
            &self.registry,
            &mut self.placed,
            &mut self.instruments,
            options,
        )?;
        let span = 1.0 / passes.len().max(1) as f32;
        for (index, pass) in passes.iter().enumerate() {
            match pass {
                Some(track) => render.set_audible(&self.project.soloed_alone(*track)),
                None => render.set_audible(&vec![true; self.project.tracks.len()]),
            }
            let streamed = progress.within(index as f32 * span, span, |progress| {
                render.render_streamed(progress, |block| {
                    sink(index, block);
                    Ok::<(), std::convert::Infallible>(())
                })
            });
            match streamed {
                Ok(()) => {}
                Err(OfflineStreamError::Render(error)) => return Err(error.into()),
                Err(OfflineStreamError::Sink(never)) => match never {},
            }
            if progress.is_cancelled() {
                break;
            }
        }
        Ok(render.sample_rate())
    }
}

impl std::fmt::Debug for RenderJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderJob")
            .field("project", &self.project.name)
            .field("tracks", &self.project.tracks.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::plugin_catalogue;
    use auris_core::project::Note;
    use auris_core::time::Ticks;
    use auris_engine::{RenderGraph, Transport, render_block};

    const SOURCE: SourceId = SourceId(1);

    #[test]
    fn production_registry_parallel_offline_render_matches_serial_playback() {
        let mut project = Project::new("Parallel registry render", 48_000.0);
        project.master.gain_db = -18.0;
        for index in 0..8 {
            let instrument = [
                "auris.synth.chiptune",
                "auris.synth.fm2",
                "auris.synth.noisedrum",
                auris_synth::Model::Clarinet.id(),
            ][index % 4];
            let track = project.add_instrument_track(format!("Built-in {index}"), instrument);
            project.add_effect(Some(track), "auris.fx.eq");
            project.add_effect(Some(track), "auris.fx.reverb");
            let clip = project
                .add_midi_clip(track, "note", Ticks::ZERO, Ticks::from_beats(1.0))
                .expect("clip");
            project
                .midi_clip_mut(clip)
                .expect("clip remains")
                .notes
                .push(Note::new(
                    48 + index as u8,
                    Ticks::ZERO,
                    Ticks::from_beats(1.0),
                ));
        }
        let registry = plugin_catalogue();
        for track in &project.tracks {
            if let auris_core::project::TrackKind::Instrument(instrument) = &track.kind {
                assert!(registry.has_instrument(&instrument.instrument_id));
            }
        }
        let bank = AudioSourceBank::new();
        let mut parallel = RenderGraph::build(&project, &bank, &registry, 512);
        let mut serial = RenderGraph::build(&project, &bank, &registry, 512);
        let mut parallel_transport = Transport::playing_from(0);
        let mut serial_transport = Transport::playing_from(0);
        let mut parallel_out = AudioBuffer::new(2, 512, 48_000.0);
        let mut serial_out = AudioBuffer::new(2, 512, 48_000.0);
        let mut peak = 0.0_f32;

        for _ in 0..10 {
            render_block(
                &mut parallel,
                &mut parallel_transport,
                &mut parallel_out,
                true,
            );
            render_block(&mut serial, &mut serial_transport, &mut serial_out, false);
            peak = peak.max(serial_out.peak());
            for channel in 0..2 {
                for (actual, expected) in parallel_out
                    .channel(channel)
                    .iter()
                    .zip(serial_out.channel(channel))
                {
                    assert!(actual.is_finite() && expected.is_finite());
                    assert!(
                        actual.to_bits() == expected.to_bits(),
                        "parallel registry render diverged: {actual} vs {expected}"
                    );
                }
            }
        }
        assert!(peak > 1e-5, "fixture must render audible samples");
    }

    /// A bank holding one second of steady 0.5 on two channels, at `rate`.
    fn bank_at(id: SourceId, rate: f64) -> AudioSourceBank {
        let frames = rate as usize;
        let mut bank = AudioSourceBank::new();
        bank.insert(
            id,
            Arc::new(AudioBuffer::from_planar(vec![vec![0.5; frames]; 2], rate).expect("planar")),
        );
        bank
    }

    #[test]
    fn a_clip_that_follows_the_tempo_gets_a_stretched_copy_of_its_source() {
        // The renderer plays a following clip out of a stretched copy and looks it up by the
        // number the clip works its stretch out to. Making it is this side's job, so what is
        // asserted is that the copy exists, under that key, and is the length the clip will be
        // measured as — a copy the renderer cannot find is a clip that plays at the wrong speed.
        let mut project = Project::new("Follow", 48_000.0);
        project.tempo_map = auris_core::time::TempoMap::constant(60.0);
        let track = project.add_audio_track("Audio");
        let source = project.add_audio_source(
            "loop",
            auris_core::AssetPath::inside("Audio/loop.wav"),
            48_000,
            48_000.0,
            2,
        );
        let clip = project
            .add_audio_clip(track, source, Ticks::ZERO)
            .expect("a clip");
        let audio = project.audio_clip_mut(clip).expect("the clip");
        audio.source_bpm = Some(120.0);
        audio.follows_tempo = true;

        let mut bank = bank_at(source, 48_000.0);
        fill_stretches(&project, &mut bank);
        let key = stretch_key(2.0);
        let stretched = bank.stretched(source, key).expect("a stretched copy");
        assert_eq!(
            stretched.frame_count(),
            96_000,
            "a loop recorded at 120 has to last twice as long to cover its bars at 60"
        );

        // Nothing is stretched twice, and nothing the project has stopped asking for is kept: a
        // tempo dragged across a range asks for a copy at every value it passes through.
        let again = Arc::clone(stretched);
        fill_stretches(&project, &mut bank);
        assert!(
            Arc::ptr_eq(&again, bank.stretched(source, key).expect("still there")),
            "the copy was made a second time"
        );
        project
            .audio_clip_mut(clip)
            .expect("the clip")
            .follows_tempo = false;
        fill_stretches(&project, &mut bank);
        assert_eq!(bank.stretches().count(), 0, "a stale copy was kept");
    }

    #[test]
    fn the_loop_options_cover_the_region_at_the_render_rate() {
        // Four beats at 120 BPM is two seconds: 96 000 frames at the project's 48 kHz.
        let mut project = Project::new("Cycle", 48_000.0);
        project.loop_region = Some((Ticks::ZERO, Ticks::from_beats(4.0)));
        let job = RenderJob::new(
            project,
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );

        let options = job
            .loop_options(OfflineOptions::whole_project())
            .expect("a region exists");
        assert_eq!(options.start_frames, 0);
        assert_eq!(options.end_frames, Some(96_000));
        assert!(options.looping);
        assert!(!options.include_tail);

        // An overridden rate measures the same two seconds in its own frames.
        let doubled = job
            .loop_options(OfflineOptions {
                sample_rate: Some(96_000.0),
                ..OfflineOptions::whole_project()
            })
            .expect("the region does not depend on the rate");
        assert_eq!(doubled.end_frames, Some(192_000));
    }

    #[test]
    fn a_missing_or_empty_region_offers_no_loop_options() {
        let mut project = Project::new("None", 48_000.0);
        let job = RenderJob::new(
            project.clone(),
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        assert!(job.loop_options(OfflineOptions::whole_project()).is_none());

        // A region of no width is nothing to export either.
        project.loop_region = Some((Ticks::from_beats(2.0), Ticks::from_beats(2.0)));
        let job = RenderJob::new(
            project,
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        assert!(job.loop_options(OfflineOptions::whole_project()).is_none());
    }

    #[test]
    fn a_bus_is_not_a_stem_and_neither_is_a_muted_track() {
        let mut project = Project::new("Stems", 48_000.0);
        let kick = project.add_audio_track("Kick");
        let snare = project.add_audio_track("Snare");
        project.add_bus_track("Drum Bus");
        project.track_mut(snare).expect("the track").mixer.mute = true;

        let named: Vec<TrackId> = stem_tracks(&project)
            .into_iter()
            .map(|(track, _)| track)
            .collect();
        assert_eq!(named, vec![kick], "a bus or a muted track was offered");
    }

    #[test]
    fn stem_names_are_unique_and_portable() {
        // Duplicating a track is how this happens, and it happens constantly. The second stem
        // would otherwise be written over the first and the export would come back one short.
        let mut taken = HashSet::new();
        assert_eq!(
            stem_file_name("Gtr", AudioExportFormat::Wav, &mut taken),
            "Gtr.wav"
        );
        assert_eq!(
            stem_file_name("Gtr", AudioExportFormat::Wav, &mut taken),
            "Gtr 2.wav"
        );
        assert_eq!(
            stem_file_name("gtr", AudioExportFormat::Wav, &mut taken),
            "gtr 3.wav"
        );
        // A name a filesystem would refuse still makes a file, and one made of nothing still
        // makes one with a name.
        assert_eq!(
            stem_file_name("Gtr/Bass", AudioExportFormat::Flac, &mut taken),
            "Gtr-Bass.flac"
        );
        assert_eq!(
            stem_file_name("   ", AudioExportFormat::Mp3, &mut taken),
            "Track.mp3"
        );
        assert_eq!(
            stem_file_name("CON", AudioExportFormat::Wav, &mut taken),
            "_CON.wav"
        );
        assert_eq!(
            stem_file_name("com1.demo", AudioExportFormat::Wav, &mut taken),
            "_com1.demo.wav"
        );
        assert_eq!(
            stem_file_name("COM¹", AudioExportFormat::Wav, &mut taken),
            "_COM¹.wav"
        );
        assert_eq!(
            stem_file_name("COM10", AudioExportFormat::Wav, &mut taken),
            "COM10.wav"
        );
    }

    #[test]
    fn stem_paths_match_the_names_the_renderer_will_use() {
        let mut project = Project::new("Paths", 48_000.0);
        project.add_audio_track("Gtr");
        project.add_audio_track("gtr");
        project.add_audio_track("Gtr/Bass");
        let job = RenderJob::new(
            project,
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let folder = Path::new("delivery");
        assert_eq!(
            job.stem_paths(folder, AudioExportFormat::Flac),
            vec![
                folder.join("Gtr.flac"),
                folder.join("gtr 2.flac"),
                folder.join("Gtr-Bass.flac"),
            ]
        );
    }

    #[test]
    fn export_guard_preserves_project_assets_and_existing_stems() {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("Song");
        let audio = project.join(auris_io::AUDIO_DIR);
        let delivery = scratch.path().join("Delivery");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::create_dir_all(&delivery).unwrap();
        let asset = audio.join("source.wav");
        std::fs::write(&asset, b"project audio").unwrap();
        let document = project.join("Song.auris");
        std::fs::write(&document, b"project").unwrap();
        let guard = ExportGuard {
            audio_dir: audio.clone(),
            document: Some(document.clone()),
            assets: vec![asset.clone()],
        };

        assert!(matches!(
            guard.check_file(&asset),
            Err(SessionError::UnsafeExportDestination { .. })
        ));
        assert!(matches!(
            guard.check_file(&audio.join("mix.wav")),
            Err(SessionError::UnsafeExportDestination { .. })
        ));
        assert!(matches!(
            guard.check_file(&document),
            Err(SessionError::UnsafeExportDestination { .. })
        ));
        assert!(guard.check_file(&delivery.join("mix.wav")).is_ok());

        let existing = delivery.join("Gtr.wav");
        std::fs::write(&existing, b"previous stem").unwrap();
        assert!(matches!(
            guard.check_stems(&delivery, std::slice::from_ref(&existing)),
            Err(SessionError::UnsafeExportDestination { .. })
        ));
        assert_eq!(std::fs::read(existing).unwrap(), b"previous stem");
    }

    #[test]
    fn export_guard_recognises_hard_link_aliases() {
        let scratch = tempfile::tempdir().unwrap();
        let audio = scratch.path().join("Project").join(auris_io::AUDIO_DIR);
        let delivery = scratch.path().join("Delivery");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::create_dir_all(&delivery).unwrap();
        let asset = audio.join("source.wav");
        let alias = delivery.join("mix.wav");
        std::fs::write(&asset, b"project audio").unwrap();
        if std::fs::hard_link(&asset, &alias).is_err() {
            return;
        }
        let guard = ExportGuard {
            audio_dir: audio,
            document: None,
            assets: vec![asset],
        };
        assert!(matches!(
            guard.check_file(&alias),
            Err(SessionError::UnsafeExportDestination { .. })
        ));
    }

    #[test]
    fn export_path_comparison_covers_sensitive_and_case_insensitive_filesystems() {
        let audio = Path::new("Song/Audio");
        let differently_cased = Path::new("song/audio");
        let child = Path::new("song/AUDIO/mix.wav");
        assert!(path_eq_for(audio, differently_cased, true));
        assert!(!path_eq_for(audio, differently_cased, false));
        assert!(path_starts_with_for(child, audio, true));
        assert!(!path_starts_with_for(child, audio, false));
    }

    #[test]
    fn every_stem_holds_its_own_track_and_only_that() {
        // Two tracks, one clip each, at levels a decibel apart so the files can be told apart by
        // their peaks alone. What each stem must contain is its own track at full level, and
        // nothing of the other.
        let mut project = Project::new("Stems", 48_000.0);
        let loud = project.add_audio_track("Loud");
        let quiet = project.add_audio_track("Quiet");
        let source = project.add_audio_source(
            "s",
            auris_core::AssetPath::inside("Audio/s.wav"),
            48_000,
            48_000.0,
            2,
        );
        project
            .add_audio_clip(loud, source, Ticks::ZERO)
            .expect("a clip");
        project
            .add_audio_clip(quiet, source, Ticks::ZERO)
            .expect("a clip");
        project.track_mut(quiet).expect("the track").mixer.gain_db = -20.0;

        let folder = std::env::temp_dir().join("auris-stem-test");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");

        let mut job = RenderJob::new(
            project,
            bank_at(source, 48_000.0),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let stems = job
            .render_stems(
                &folder,
                &WavExportSettings::default(),
                &OfflineOptions::whole_project(),
                &mut RenderProgress::default(),
            )
            .expect("stems");

        assert_eq!(stems.len(), 2);
        assert_eq!(stems[0].name, "Loud");
        assert!(stems[0].path.exists(), "the file was not written");
        // The loud one at 0.5, the quiet one twenty decibels under it: each stem is its own
        // track, not the mix and not the other.
        assert!((stems[0].summary.peak_db - gain_to_db(0.5)).abs() < 0.1);
        assert!((stems[1].summary.peak_db - gain_to_db(0.05)).abs() < 0.5);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_project_with_nothing_but_buses_says_so_rather_than_writing_nothing() {
        let mut project = Project::new("Buses", 48_000.0);
        project.add_bus_track("Bus");
        let mut job = RenderJob::new(
            project,
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let folder = std::env::temp_dir();
        assert!(matches!(
            job.render_stems(
                &folder,
                &WavExportSettings::default(),
                &OfflineOptions::whole_project(),
                &mut RenderProgress::default(),
            ),
            Err(SessionError::NothingToStem)
        ));
    }

    #[test]
    fn a_source_already_at_the_rate_is_shared_rather_than_copied() {
        let bank = bank_at(SOURCE, 48_000.0);
        let original = Arc::clone(bank.get(SOURCE).expect("inserted"));
        let same = bank_at_rate(&bank, 48_000.0);
        assert!(
            Arc::ptr_eq(same.get(SOURCE).expect("kept"), &original),
            "a rate that already matches must not copy the samples"
        );
    }

    #[test]
    fn a_source_at_another_rate_is_converted() {
        let converted = bank_at_rate(&bank_at(SOURCE, 48_000.0), 24_000.0);
        let buffer = converted.get(SOURCE).expect("converted");
        assert_eq!(buffer.sample_rate(), 24_000.0);
        assert_eq!(buffer.frame_count(), 24_000);
        // A steady level stays a steady level; measure away from the edges, where the
        // resampler's window is still filling.
        assert!((buffer.channel(0)[12_000] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn an_export_at_another_rate_keeps_a_clips_duration() {
        // One second of audio is one second whatever rate it is written at. Before the bank was
        // converted, its 48 000 frames were played as 48 000 frames of a 96 kHz timeline — half
        // a second, at double speed.
        let mut project = Project::new("Rate", 48_000.0);
        let track = project.add_audio_track("Sample");
        let source = project.add_audio_source(
            "s",
            auris_core::AssetPath::inside("Audio/s.wav"),
            48_000,
            48_000.0,
            2,
        );
        project
            .add_audio_clip(track, source, Ticks::ZERO)
            .expect("clip");

        let mut job = RenderJob::new(
            project,
            bank_at(source, 48_000.0),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let rendered = job
            .render(
                &OfflineOptions {
                    sample_rate: Some(96_000.0),
                    ..OfflineOptions::default()
                },
                &mut RenderProgress::default(),
            )
            .expect("render");

        assert_eq!(rendered.frame_count(), 96_000);
        assert_eq!(rendered.sample_rate(), 96_000.0);
        assert!((rendered.channel(0)[48_000] - 0.5).abs() < 1e-3);
        assert!(
            (rendered.channel(0)[95_000] - 0.5).abs() < 1e-3,
            "the clip ran out before the end of the export"
        );
    }

    #[test]
    fn cancelling_a_streamed_export_preserves_the_previous_file_and_removes_scratch() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};

        let mut project = Project::new("Cancel", 48_000.0);
        let track = project.add_audio_track("Audio");
        let source = project.add_audio_source(
            "source",
            auris_core::AssetPath::inside("Audio/source.wav"),
            48_000,
            48_000.0,
            2,
        );
        project
            .add_audio_clip(track, source, Ticks::ZERO)
            .expect("clip");
        let mut job = RenderJob::new(
            project,
            bank_at(source, 48_000.0),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("auris-stream-cancel-{unique}"));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("mix.wav");
        let previous = b"previous complete export";
        std::fs::write(&path, previous).unwrap();

        let cancelled = AtomicBool::new(false);
        let mut report = |fraction: f32| {
            if fraction > 0.0 {
                cancelled.store(true, Ordering::Relaxed);
            }
        };
        let result = job.render_to_audio(
            &path,
            &AudioExportSettings::default(),
            &OfflineOptions::default().with_block_frames(1_024),
            &mut RenderProgress::reporting(&mut report).cancelled_by(&cancelled),
        );

        assert!(result.is_err_and(|error| error.is_cancellation()));
        assert_eq!(std::fs::read(&path).unwrap(), previous);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn cancellation_winning_the_final_commit_gate_preserves_the_previous_file() {
        let project = Project::new("Commit gate", 48_000.0);
        let mut job = RenderJob::new(
            project,
            AudioSourceBank::new(),
            plugin_catalogue(),
            PlacedEffects::new(),
            PlacedInstruments::new(),
        );
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("mix.wav");
        let previous = b"previous complete export";
        std::fs::write(&path, previous).unwrap();
        let refuse_commit = || false;

        let result = job.render_to_audio(
            &path,
            &AudioExportSettings::default(),
            &OfflineOptions::default(),
            &mut RenderProgress::default().committing_with(&refuse_commit),
        );

        assert!(result.is_err_and(|error| error.is_cancellation()));
        assert_eq!(std::fs::read(&path).unwrap(), previous);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
