//! Worker/owner handoffs for live voice selection and synthesis.
use super::*;
use crate::{
    SingPlan, SingerLandingJob, SingerLandingResult, SingerVoiceLoadJob, SingerVoiceLoadResult,
};
mod coverage;
#[cfg(test)]
mod tests;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

// Keep provider-facing diagnostics independent of URLs, local paths and parser input.
fn access_problem(error: &auris_singer::SingError) -> &'static str {
    match error {
        auris_singer::SingError::UnsafeAutomaticAccess { .. } => {
            "Automatic access refused. Ask the user to review the voice path or use the Sound panel to confirm a remote VOICEVOX Engine."
        }
        _ => "Cannot read this voice. Ask the user to check the voice files and settings.",
    }
}

#[cfg(target_os = "android")]
const MISSING_CORE: &str =
    "Import the VOICEVOX CORE model folder before selecting or singing with this voice.";

/// Owned vocal work safe to move off the document/UI thread.
pub struct VocalJob {
    work: Work,
}

enum Catalog {
    Settings(Box<crate::Settings>),
    Installed(Vec<(String, std::path::PathBuf)>),
}

enum Work {
    Discover {
        catalog: Catalog,
        speaker_offset: usize,
        offset: usize,
        ranges: Vec<crate::voice_ranges::VoiceRangeEntry>,
    },
    LoadForRange {
        job: SingerVoiceLoadJob,
        speakers: Option<Vec<String>>,
    },
    MeasureRange(crate::voice_ranges::VoiceRangeJob),
    SearchVoices {
        job: Box<crate::voice_timbres::VoiceMapJob>,
        request: Box<VoiceRequest>,
    },
    Load {
        job: SingerVoiceLoadJob,
        track: TrackId,
        speaker: Option<String>,
        select: bool,
        seed: Option<u64>,
    },
    Render {
        voice: SingerVoiceLoadResult,
        plan: Box<SingPlan>,
        landing: SingerLandingJob,
    },
}

/// A worker result that only the owning session may continue or publish.
pub struct VocalResult {
    outcome: Outcome,
}

enum Outcome {
    Discovery(String),
    LoadedForRange {
        voice: SingerVoiceLoadResult,
        speakers: Option<Vec<String>>,
    },
    Measured(Vec<crate::voice_ranges::VoiceRangeEntry>),
    Searched {
        result: Box<crate::voice_timbres::VoiceMapResult>,
        request: Box<VoiceRequest>,
    },
    Loaded {
        voice: SingerVoiceLoadResult,
        track: TrackId,
        speaker: Option<String>,
        select: bool,
        seed: Option<u64>,
    },
    Rendered {
        track: TrackId,
        result: SingerLandingResult,
    },
}

/// Either the next worker stage or a completed, model-facing response.
pub enum VocalStep {
    /// Execute off the UI thread, then return the result to the session.
    Work(Box<VocalJob>),
    /// The operation completed; the response describes the actual state.
    Done(String),
}

impl VocalJob {
    /// Page through exactly the entries offered by a frontend's restricted voice picker.
    pub fn from_catalog(
        voices: Vec<(String, std::path::PathBuf)>,
        offset: usize,
        speaker_offset: usize,
    ) -> Self {
        Self {
            work: Work::Discover {
                catalog: Catalog::Installed(voices),
                speaker_offset,
                offset,
                ranges: Vec::new(),
            },
        }
    }

    /// Runs discovery, loading, inference and staging with cooperative cancellation.
    /// No live document is accessed or changed here.
    pub fn run(self, cancelled: &AtomicBool) -> Result<VocalResult, String> {
        self.run_with_progress(cancelled, |_| {})
    }

    pub(super) fn run_with_progress(
        self,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(Option<(usize, usize)>),
    ) -> Result<VocalResult, String> {
        let check = || {
            if cancelled.load(Ordering::Relaxed) {
                Err("Vocal operation cancelled".to_string())
            } else {
                Ok(())
            }
        };
        check()?;
        let outcome = match self.work {
            Work::Discover {
                catalog,
                offset,
                speaker_offset,
                ranges,
            } => {
                let voices = match catalog {
                    Catalog::Settings(settings) => crate::library::voices_with_settings(&settings),
                    Catalog::Installed(voices) => voices,
                };
                if offset > voices.len() {
                    return Err("offset exceeds voice count".into());
                }
                let book = crate::voice_ranges::VoiceRangeBook::from_entries(ranges);
                let mut page = Vec::new();
                for (name, path) in voices.iter().skip(offset).take(16) {
                    check()?;
                    let voice_ranges: Vec<_> = book
                        .for_voice(path)
                        .into_iter()
                        .map(crate::voice_ranges::describe)
                        .collect();
                    let mut entry = serde_json::json!({"name":name,"voice":path,"validated":false,"ranges":voice_ranges});
                    // Only VOICEVOX loads metadata without opening a neural model or
                    // contacting the Engine. Never expose its URL or a raw load error.
                    if auris_singer::BackendKind::from_path(path)
                        == Some(auris_singer::BackendKind::Voicevox)
                    {
                        let model = auris_singer::VoiceModel::load_for_automatic_access(
                            path,
                            auris_singer::Acceleration::Cpu,
                        );
                        entry["automatic_access"] = model.is_ok().into();
                        if let Err(error) = &model {
                            entry["access_problem"] = access_problem(error).into();
                        }
                        if let Ok(model) = model {
                            entry["runtime"] = if model.uses_voicevox_core() {
                                "voicevox_core"
                            } else {
                                "voicevox_engine"
                            }
                            .into();
                            #[cfg(target_os = "android")]
                            if model.uses_voicevox_core()
                                && !auris_singer::voicevox_core_installed()
                            {
                                entry["automatic_access"] = false.into();
                                entry["missing_models"] = true.into();
                                entry["access_problem"] = MISSING_CORE.into();
                                page.push(entry);
                                continue;
                            }
                            let speakers = model.info().speakers();
                            entry["speaker_count"] = speakers.len().into();
                            let start = speaker_offset.min(speakers.len());
                            let end = start.saturating_add(8).min(speakers.len());
                            entry["next_speaker_offset"] =
                                (end < speakers.len()).then_some(end).into();
                            entry["speakers"] = serde_json::json!(&speakers[start..end]);
                        }
                    }
                    page.push(entry);
                }
                let next = offset + page.len();
                Outcome::Discovery(serde_json::json!({"voices":page,"offset":offset,"speaker_offset":speaker_offset,"total":voices.len(),"next_offset":(next < voices.len()).then_some(next),"usage":"Skip automatic_access=false entries and explain access_problem for a requested voice. A saved connection does not prove the style is installed. Use set_singer_voice with a returned voice path and optional exact speaker name. For more VOICEVOX styles call list_voices at the same offset with speaker_offset set to that voice’s next_speaker_offset. Reset speaker_offset to zero when advancing to next_offset. Ranges are empty until measure_voice_range has run. For other models use inspect_singer after selection."}).to_string())
            }
            Work::LoadForRange { job, speakers } => {
                let voice = job
                    .run(cancelled)
                    .map_err(|e| e.to_string())?
                    .ok_or("Vocal operation cancelled")?;
                Outcome::LoadedForRange { voice, speakers }
            }
            Work::SearchVoices { job, request } => {
                let control = crate::voice_timbres::VoiceMapControl::default();
                let result = job
                    .run_until(cancelled, &control)
                    .map_err(|e| e.to_string())?;
                Outcome::Searched {
                    result: Box::new(result),
                    request,
                }
            }
            Work::MeasureRange(job) => Outcome::Measured(
                job.run(cancelled)
                    .map_err(|e| e.to_string())?
                    .ok_or("Vocal operation cancelled")?,
            ),
            Work::Load {
                job,
                track,
                speaker,
                select,
                seed,
            } => {
                progress(None);
                check()?;
                let voice = job
                    .run(cancelled)
                    .map_err(|e| match e {
                        crate::SessionError::Sing(
                            error @ (auris_singer::SingError::UnsafeAutomaticAccess { .. }
                            | auris_singer::SingError::Metadata(_)),
                        ) => access_problem(&error).to_owned(),
                        other => other.to_string(),
                    })?
                    .ok_or("Vocal operation cancelled")?;
                #[cfg(target_os = "android")]
                {
                    let model = voice.model();
                    let model = model
                        .lock()
                        .map_err(|_| "Singer worker stopped unexpectedly")?;
                    if model.uses_voicevox_core() {
                        if !auris_singer::voicevox_core_installed() {
                            return Err(MISSING_CORE.into());
                        }
                        let id = voice
                            .speaker_id(speaker.as_deref())
                            .map_err(|e| e.to_string())?;
                        let (query, decode) =
                            model.voicevox_style_ids(id).ok_or("Unknown CORE speaker")?;
                        drop(model);
                        check()?;
                        let catalog=crate::fetch_voicevox_catalog("voicevox://local").map_err(|_|"Cannot read installed CORE voices. Check the imported model folder.")?;
                        catalog.validate_style_ids(query,decode).map_err(|_|format!("Installed CORE models do not offer this singing pair (query {query}, decode {decode}). Refresh the voice in Sound or import the matching models."))?;
                    }
                }
                check()?;
                Outcome::Loaded {
                    voice,
                    track,
                    speaker,
                    select,
                    seed,
                }
            }
            Work::Render {
                voice,
                plan,
                landing,
            } => {
                let model = voice.model();
                let render = model
                    .lock()
                    .map_err(|_| "Singer worker stopped unexpectedly")?
                    .sing_render_with(
                        &plan.frames,
                        &plan.score,
                        plan.speaker,
                        plan.seed,
                        |done, total| {
                            progress(Some((done, total)));
                            !cancelled.load(Ordering::Relaxed)
                        },
                    )
                    .map_err(|e| e.to_string())?;
                check()?;
                let result = landing
                    .run(render, cancelled)
                    .map_err(|e| e.to_string())?
                    .ok_or("Vocal operation cancelled")?;
                Outcome::Rendered {
                    track: plan.track,
                    result,
                }
            }
        };
        check()?;
        Ok(VocalResult { outcome })
    }
}

impl Session {
    /// Captures a slow live vocal operation after permission approval, without loading a model.
    /// Pass the window's current settings so unsaved voice-path preferences are respected.
    pub fn begin_agent_vocal(
        &mut self,
        command: Command,
        settings: crate::Settings,
    ) -> Result<VocalJob, String> {
        self.vocal_for_catalog(command, Catalog::Settings(Box::new(settings)))
    }

    /// List or measure only the voices offered by a frontend's local picker.
    pub fn begin_catalog_query(
        &mut self,
        command: Command,
        voices: Vec<(String, std::path::PathBuf)>,
    ) -> Result<VocalJob, String> {
        match &command {
            Command::ListVoices { .. } | Command::SearchVoices { .. } => {}
            Command::MeasureVoiceRange { voice, .. }
                if voices
                    .iter()
                    .any(|(_, path)| path.to_str() == Some(voice.as_str())) => {}
            _ => return Err("Choose an installed voice returned by list_voices.".into()),
        }
        self.vocal_for_catalog(command, Catalog::Installed(voices))
    }

    fn vocal_for_catalog(
        &mut self,
        command: Command,
        catalog: Catalog,
    ) -> Result<VocalJob, String> {
        let work = match command {
            Command::ListVoices {
                offset,
                speaker_offset,
            } => Work::Discover {
                speaker_offset,
                catalog,
                offset,
                ranges: self.voice_ranges().entries().cloned().collect(),
            },
            Command::MeasureVoiceRange { voice, speakers } => {
                if voice.len() > 4096 || !Path::new(&voice).is_absolute() {
                    return Err(
                        "voice must be an absolute local entry path, within 4096 bytes".into(),
                    );
                }
                Work::LoadForRange {
                    job: self.begin_local_singer_voice_load(Path::new(&voice)),
                    speakers,
                }
            }
            Command::SearchVoices {
                name,
                targets,
                like,
                melody,
                limit,
                refresh,
            } => {
                if let Some(like) = &like
                    && (like.voice.len() > 4096 || !Path::new(&like.voice).is_absolute())
                {
                    return Err(
                        "like.voice must be an absolute local entry path, within 4096 bytes".into(),
                    );
                }
                if let Some(span) = melody
                    && span.low > span.high
                {
                    return Err("melody.low must not be above melody.high".into());
                }
                Work::SearchVoices {
                    job: Box::new(match catalog {
                        Catalog::Settings(settings) => {
                            self.voice_map_job_for_automatic_access(&settings, refresh)
                        }
                        Catalog::Installed(voices) => {
                            self.voice_map_for_entries(voices, refresh, true)
                        }
                    }),
                    request: Box::new(VoiceRequest {
                        name,
                        targets: targets.unwrap_or_default(),
                        like,
                        melody,
                        limit: limit.unwrap_or(8).clamp(1, 32),
                    }),
                }
            }
            Command::SetSingerVoice {
                track,
                voice,
                speaker,
            } => {
                let track = TrackId(track);
                if !self
                    .project()
                    .track(track)
                    .is_some_and(|track| track.kind.is_singer())
                {
                    return Err("set_singer_voice requires a singer track ID".into());
                }
                if voice.len() > 4096 || !Path::new(&voice).is_absolute() {
                    return Err(
                        "voice must be an absolute local entry path, within 4096 bytes".into(),
                    );
                }
                Work::Load {
                    job: self.begin_local_singer_voice_load(Path::new(&voice)),
                    track,
                    speaker,
                    select: true,
                    seed: None,
                }
            }
            Command::Sing { track, seed } => {
                let track = TrackId(track);
                self.preflight_singer_plan(track)
                    .map_err(|e| e.to_string())?;
                let overlaps: Vec<_> = self
                    .lint_score()
                    .diagnostics
                    .into_iter()
                    .filter(|d| {
                        d.rule == crate::lint::Rule::SingerOverlap && d.track == Some(track)
                    })
                    .take(4)
                    .map(|d| {
                        let (bar, beat, _) = self.project().signatures.bar_beat_at(d.start);
                        format!("bar {bar} beat {beat} ({})", d.describe())
                    })
                    .collect();
                if !overlaps.is_empty() {
                    return Err(format!(
                        "Cannot sing track {} with overlapping vocal notes: {}. Trim the earlier note with edit_notes before calling sing.",
                        track.0,
                        overlaps.join("; ")
                    ));
                }
                Work::Load {
                    job: self
                        .begin_singer_voice_load_for_automatic_access(track)
                        .map_err(|e| e.to_string())?,
                    track,
                    speaker: self
                        .project()
                        .track(track)
                        .and_then(|t| t.kind.as_singer())
                        .and_then(|s| s.voice.as_ref())
                        .and_then(|v| v.speaker.clone()),
                    select: false,
                    seed,
                }
            }
            _ => {
                return Err(
                    "Expected list_voices, measure_voice_range, search_voices, set_singer_voice or sing".into(),
                );
            }
        };
        Ok(VocalJob { work })
    }

    /// Continues a worker result on its document thread. Stale model loads and takes are refused.
    /// Discovery and cache handoffs are read-only; a selection or take is one ordinary Undo edit.
    pub fn continue_agent_vocal(&mut self, result: VocalResult) -> Result<VocalStep, String> {
        let done = match result.outcome {
            Outcome::Discovery(text) => text,
            Outcome::LoadedForRange { voice, speakers } => {
                let voice = self
                    .continue_singer_voice_load(voice)
                    .ok_or("The document or voice changed during loading; retry the operation")?;
                let job = self
                    .begin_voice_range_measure(&voice, speakers.as_deref())
                    .map_err(|e| e.to_string())?;
                return Ok(VocalStep::Work(Box::new(VocalJob {
                    work: Work::MeasureRange(job),
                })));
            }
            Outcome::Searched { result, request } => {
                let sung = result.measured_count();
                let map = self.finish_voice_map(*result);
                self.describe_voice_search(&map, &request, sung)?
            }
            Outcome::Measured(entries) => {
                let voice = entries.first().map(|entry| entry.voice.clone());
                let described: Vec<_> = entries.iter().map(crate::voice_ranges::describe).collect();
                self.keep_voice_ranges(entries).map_err(|e| e.to_string())?;
                serde_json::json!({"voice":voice,"ranges":described,
                    "usage":"usable: notes sound as written; comfortable: also clean. Keep the melody inside comfortable, never outside usable."})
                .to_string()
            }
            Outcome::Loaded {
                voice,
                track,
                speaker,
                select,
                seed,
            } => {
                let voice = self
                    .continue_singer_voice_load(voice)
                    .ok_or("The document or voice changed during loading; retry the operation")?;
                if select {
                    self.set_singer_voice_selection_from_load(track, &voice, speaker.as_deref())
                        .map_err(|e| e.to_string())?;
                    self.agent_inspect_singer(track, 0, 0)?
                } else {
                    let plan = self
                        .sing_plan_from_voice_load(track, seed, &voice)
                        .map_err(|e| e.to_string())?;
                    let landing = self
                        .begin_singer_landing(&plan)
                        .map_err(|e| e.to_string())?;
                    return Ok(VocalStep::Work(Box::new(VocalJob {
                        work: Work::Render {
                            voice,
                            plan: Box::new(plan),
                            landing,
                        },
                    })));
                }
            }
            Outcome::Rendered { track, result } => {
                let seconds = self
                    .continue_singer_landing(result)
                    .map_err(|e| e.to_string())?
                    .ok_or("The document changed during singing; the take was not applied")?;
                let seed = self
                    .project()
                    .track(track)
                    .and_then(|track| track.kind.as_singer())
                    .and_then(|singer| singer.take.as_ref())
                    .map(|take| take.seed);
                serde_json::json!({"track":track.0,"seconds":seconds,"seed":seed,"take_state":"current","unsaved":true}).to_string()
            }
        };
        Ok(VocalStep::Done(done))
    }

    pub(super) fn agent_inspect_singer(
        &self,
        track: TrackId,
        offset: usize,
        section_offset: usize,
    ) -> Result<String, String> {
        let info = self.singer_voice_info(track).map_err(|e| e.to_string())?;
        let capabilities = self.singer_capabilities(track).map_err(|e| e.to_string())?;
        let owner = self.project().track(track).ok_or("Unknown singer track")?;
        let singer = owner.kind.as_singer().ok_or("Expected a singer track")?;
        let section_coverage = coverage::sections(self.project(), singer, section_offset)?;
        let frame_hop = singer.frame_hop;
        let total = info.as_ref().map_or(0, |info| info.speakers.len());
        if offset > total {
            return Err("offset exceeds speaker count".into());
        }
        let next = (offset + 128).min(total);
        let voice = info.map(|info| serde_json::json!({
            "name":info.name,"voice":info.path,"backend":format!("{:?}",info.backend),
            "speaker":info.speaker,"speakers":info.speakers.iter().skip(offset).take(128).collect::<Vec<_>>(),
            "speakers_total":info.speakers.len()
        }));
        let audio = singer.take.as_ref().map(|take| {
            let source = self.project().audio_sources.get(&take.source);
            serde_json::json!({
                "loaded": self.source_is_loaded(take.source),
                "seconds": source.filter(|s| s.sample_rate > 0.0).map(|s| s.frame_count as f64 / s.sample_rate),
                "sample_rate": source.map(|s| s.sample_rate),
                "channels": source.map(|s| s.channel_count)
            })
        });
        let seed = singer.take.as_ref().map(|take| take.seed);
        let range = match self.singer_voice_range(track) {
            Some(entry) => crate::voice_ranges::describe(entry),
            None if singer.voice.is_some() => {
                serde_json::json!("not measured; measure_voice_range")
            }
            None => serde_json::Value::Null,
        };
        Ok(serde_json::json!({"track":track.0,"voice":voice,"range":range,"take_audio":audio,"take_seed":seed,"next_offset":(next < total).then_some(next),
            "section_coverage":section_coverage,"track_muted":owner.mixer.mute,
            "capabilities":{"manual_phonemes":capabilities.manual_phonemes,"phoneme_timing":capabilities.phoneme_timing,"frame_hop_seconds":frame_hop},
            "take_state":match self.singer_take_state(track).map_err(|e|e.to_string())? {
                crate::SingerTakeState::Absent => "missing",
                crate::SingerTakeState::Current => "current",
                crate::SingerTakeState::Behind => "stale",
            },"unsaved":self.is_dirty()})
        .to_string())
    }
}

/// What a `search_voices` call asked for, carried past the worker.
pub(crate) struct VoiceRequest {
    name: Option<String>,
    targets: VoiceSearchTargets,
    like: Option<VoiceSpeaker>,
    melody: Option<MelodySpan>,
    limit: usize,
}

impl Session {
    /// Ranks a finished voice map for a `search_voices` request and describes the result.
    fn describe_voice_search(
        &self,
        map: &crate::voice_timbres::VoiceMap,
        request: &VoiceRequest,
        sung: usize,
    ) -> Result<String, String> {
        let points = map.points();
        let words: Vec<String> = request
            .name
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let like =
            match &request.like {
                Some(like) => Some(map.find(Path::new(&like.voice), &like.speaker).ok_or(
                    "like names no measured speaker; copy voice and speaker from a result",
                )?),
                None => None,
            };
        let targets = crate::voice_timbres::VoiceTargets {
            brightness: request.targets.brightness,
            breathiness: request.targets.breathiness,
            depth: request.targets.depth,
        };
        let ranked: Vec<(usize, Option<f64>)> = match like {
            Some(index) => map
                .nearest(index, points.len())
                .into_iter()
                .map(|(i, d)| (i, Some(d)))
                .collect(),
            None if !targets.is_empty() => map
                .search(&targets)
                .into_iter()
                .map(|(i, d)| (i, Some(d)))
                .collect(),
            None => (0..points.len()).map(|i| (i, None)).collect(),
        };
        let ranges = self.voice_ranges();
        let fits = |index: usize| {
            let point = &points[index];
            let Some(span) = request.melody else {
                return true;
            };
            let entry = ranges.get(&point.entry.voice, Some(&point.entry.speaker));
            matches!(
                crate::voice_ranges::range_fit(
                    entry.map(|entry| &entry.range),
                    (span.low, span.high)
                ),
                crate::voice_ranges::RangeFit::Comfortable
                    | crate::voice_ranges::RangeFit::Unmeasured
            )
        };
        let named = |index: usize| {
            let point = &points[index];
            let haystack =
                format!("{} {}", point.entry.speaker, point.entry.voice_name).to_lowercase();
            words.iter().all(|word| haystack.contains(word.as_str()))
        };
        let matching: Vec<_> = ranked
            .into_iter()
            .filter(|(index, _)| named(*index) && fits(*index))
            .collect();
        let groups = map.cluster_summaries();
        let round = |value: f64| (value * 100.0).round() / 100.0;
        let results: Vec<_> = matching
            .iter()
            .take(request.limit)
            .map(|&(index, distance)| {
                let point = &points[index];
                let group = map.clusters()[index];
                let named_after = groups
                    .iter()
                    .find(|summary| summary.id == group)
                    .map(|summary| points[summary.representative()].name());
                let similar: Vec<_> = map
                    .nearest(index, 2)
                    .into_iter()
                    .map(|(other, _)| points[other].name())
                    .collect();
                let range = match ranges.get(&point.entry.voice, Some(&point.entry.speaker)) {
                    Some(entry) => crate::voice_ranges::describe(entry),
                    None => serde_json::json!("not measured; measure_voice_range"),
                };
                serde_json::json!({
                    "voice": point.entry.voice,
                    "voice_name": point.entry.voice_name,
                    "speaker": point.entry.speaker,
                    "axes": {
                        "brightness": round(point.axes.brightness),
                        "breathiness": round(point.axes.breathiness),
                        "depth": round(point.axes.depth),
                    },
                    "group": group,
                    "group_named_after": named_after,
                    "similar": similar,
                    "distance": distance.map(round),
                    "range": range,
                })
            })
            .collect();
        let failures: Vec<_> = map
            .failures()
            .iter()
            .take(8)
            .map(|failure| {
                serde_json::json!({"voice":failure.voice,"speaker":failure.speaker,"reason":failure.reason})
            })
            .collect();
        Ok(serde_json::json!({
            "voices": results,
            "matching": matching.len(),
            "mapped": points.len(),
            "sung_now": sung,
            "failures": failures,
            "limited": map.limited(),
            "usage": "Axes run −1..1: brightness dark→bright, breathiness clean→breathy, depth light→deep. Pass voice and speaker to set_singer_voice; like ranks by resemblance to a result. Hear a candidate in its phrase before adopting it."
        })
        .to_string())
    }
}
