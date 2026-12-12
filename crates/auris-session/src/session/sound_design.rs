//! Numeric comparisons of short sounds for agents that work without audio input.

use super::{Session, audio_assets::source_window, batch_editing::InstrumentParamEdit};
use crate::{RenderJob, prelude::*};
use auris_core::project::{MixerStrip, Output};
use auris_dsp::drum_analysis::{AcousticCharacter, DrumSpectrum, analyze_drum_audio};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod join;
mod profile;
pub use profile::ProfileOptions;

pub(super) const MAX_SECONDS: f64 = 10.0;
const SAMPLE_RATE: f64 = 48_000.0;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// An unprocessed source to measure against the same acoustic descriptors as a rendered note.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    /// Decode up to the first 10 seconds of a local audio file in the project workspace.
    File {
        /// Workspace-relative path, for example samples/kick.wav. No absolute paths or URLs.
        path: String,
    },
    /// Measure the raw source window of an audio clip, before gain, fades, stretch, or effects.
    Clip {
        /// Stable audio clip ID.
        clip: u64,
        /// Seconds within the clip's source window. Defaults to 0.
        start_seconds: Option<f64>,
        /// Exclusive end in source seconds. Defaults to up to 10 seconds after the start.
        end_seconds: Option<f64>,
    },
}

/// A tentative static instrument parameter value.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CandidateParameter {
    /// Exact key from inspect_instrument.
    pub param: String,
    /// Value in the inspected value domain, normalized 0..1 for VST3.
    pub value: f32,
}

/// One side of a proposed join, in the selected source window.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JoinPoint {
    /// Workspace file or raw clip to inspect.
    pub source: Source,
    /// Boundary in seconds from the analyzed window's start. Omit for its end on the outgoing
    /// side or its beginning on the incoming side.
    pub at_seconds: Option<f64>,
}

/// Read-only tools for evaluating sounds before adoption.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Measure a workspace file or an audio clip, optionally against a second source.
    Analyze {
        /// Sound to measure.
        source: Source,
        /// Optional baseline. Deltas are measured sound minus baseline.
        compare_to: Option<Source>,
        /// Include short-time RMS, quiet regions, and optionally band levels over time.
        profile: Option<ProfileOptions>,
    },
    /// Check the sample discontinuity across a proposed cut or loop seam in every channel.
    /// Offers a nearby lower-step boundary when available.
    InspectJoin {
        /// Keep the outgoing samples before this cut.
        outgoing: JoinPoint,
        /// Keep the incoming samples at and after this cut.
        incoming: JoinPoint,
        /// Search at most this many milliseconds to either side of an edit. Default 5, max 20.
        #[schemars(range(max = 20))]
        search_ms: Option<u32>,
    },
    /// Render one dry note twice at identical pitch, velocity and timing if edits are supplied.
    /// The renders use the instrument's static settings. No edits are applied to the song.
    PreviewInstrument {
        /// Instrument or drum track ID.
        track: u64,
        /// MIDI pitch or drum key.
        #[schemars(range(max = 127))]
        pitch: u8,
        /// Note velocity in (0, 1]. Defaults to 0.8.
        velocity: Option<f32>,
        /// Note length in milliseconds, 10..4000, default 500.
        #[schemars(range(min = 10, max = 4000))]
        hold_ms: Option<u32>,
        /// Time after note-off, 0..6000 ms, default 1000.
        #[schemars(range(max = 6000))]
        tail_ms: Option<u32>,
        /// Up to 16 tentative edits, or an empty list to measure only the current sound.
        #[serde(default)]
        #[schemars(length(max = 16))]
        edits: Vec<CandidateParameter>,
        /// Include temporal energy profiles for the measured note and any baseline.
        profile: Option<ProfileOptions>,
    },
}

enum Input {
    File(PathBuf),
    Clip {
        buffer: Arc<AudioBuffer>,
        from: usize,
        frames: usize,
        clip_offset: u64,
    },
    Instrument {
        render: Box<RenderJob>,
        frames: u64,
    },
}

enum Work {
    Measure {
        source: Input,
        baseline: Option<Input>,
        profile: Option<ProfileOptions>,
    },
    Join {
        outgoing: Input,
        incoming: Input,
        outgoing_seconds: Option<f64>,
        incoming_seconds: Option<f64>,
        search_ms: u32,
    },
}

struct SoundBuffer {
    audio: AudioBuffer,
    start_frame: usize,
    clip_offset: Option<u64>,
}

#[derive(Serialize)]
struct Position {
    window_seconds: f64,
    source_frame: usize,
    source_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    clip_seconds: Option<f64>,
}

impl SoundBuffer {
    fn position(&self, frame: usize) -> Position {
        let source_frame = self.start_frame + frame;
        let rate = self.audio.sample_rate();
        Position {
            window_seconds: frame as f64 / rate,
            source_frame,
            source_seconds: source_frame as f64 / rate,
            clip_seconds: self
                .clip_offset
                .map(|offset| (source_frame as u64 - offset) as f64 / rate),
        }
    }
}

/// Immutable, revision-bound inputs for a sound design measurement.
pub struct Job {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    details: Value,
    work: Work,
}

/// Completed measurements awaiting validation by the originating session.
pub struct Prepared {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    report: String,
}

impl Session {
    pub(crate) fn begin_sound_design(&mut self, operation: Operation) -> Result<Job, String> {
        let (details, work) = match operation {
            Operation::Analyze {
                source,
                compare_to,
                profile,
            } => {
                if let Some(profile) = &profile {
                    profile.validate()?;
                }
                let details = json!({"source":source,"compare_to":compare_to});
                let source = self.sound_design_input(source)?;
                let baseline = compare_to
                    .map(|source| self.sound_design_input(source))
                    .transpose()?;
                (
                    details,
                    Work::Measure {
                        source,
                        baseline,
                        profile,
                    },
                )
            }
            Operation::InspectJoin {
                outgoing,
                incoming,
                search_ms,
            } => {
                let search_ms = search_ms.unwrap_or(5);
                if search_ms > 20 {
                    return Err("Use search_ms between 0 and 20".into());
                }
                let details =
                    json!({"outgoing":outgoing,"incoming":incoming,"search_ms":search_ms});
                let work = Work::Join {
                    outgoing: self.sound_design_input(outgoing.source)?,
                    incoming: self.sound_design_input(incoming.source)?,
                    outgoing_seconds: outgoing.at_seconds,
                    incoming_seconds: incoming.at_seconds,
                    search_ms,
                };
                (details, work)
            }
            Operation::PreviewInstrument {
                track,
                pitch,
                velocity,
                hold_ms,
                tail_ms,
                edits,
                profile,
            } => {
                if let Some(profile) = &profile {
                    profile.validate()?;
                }
                let (velocity, hold_ms, tail_ms) = (
                    velocity.unwrap_or(0.8),
                    hold_ms.unwrap_or(500),
                    tail_ms.unwrap_or(1000),
                );
                if pitch > 127
                    || !(velocity > 0.0 && velocity <= 1.0)
                    || !(10..=4000).contains(&hold_ms)
                    || tail_ms > 6000
                    || edits.len() > 16
                {
                    return Err("Use pitch 0..127, velocity (0, 1], hold_ms 10..4000, tail_ms 0..6000 and at most 16 edits".into());
                }
                self.poll();
                let track = TrackId(track);
                let mut entry = self
                    .project
                    .track(track)
                    .cloned()
                    .ok_or("Unknown track ID")?;
                if !entry.kind.is_instrument() {
                    return Err("Choose an instrument or drum track".into());
                }
                if self.playback_readiness().iter().any(|readiness| {
                    readiness.track == track
                        && matches!(
                            readiness.state,
                            PlaybackState::MissingSample | PlaybackState::MissingSoundfont
                        )
                }) {
                    return Err("The track's SoundFont or sample is unavailable".into());
                }
                let edits: Vec<_> = edits
                    .into_iter()
                    .map(|edit| InstrumentParamEdit {
                        track,
                        param: edit.param,
                        value: edit.value,
                    })
                    .collect();
                let prepared = if edits.is_empty() {
                    Vec::new()
                } else {
                    self.prepare_instrument_params(&edits)?
                };
                let revision = self.agent_document_revision()?;
                let proposed_edits = edits
                    .iter()
                    .map(|edit| json!({"track":track.0,"param":edit.param,"value":edit.value}))
                    .collect::<Vec<_>>();
                let automated_params = prepared
                    .iter()
                    .filter(|edit| self.is_automated(edit.target))
                    .map(|edit| edit.descriptor.key.as_ref())
                    .collect::<Vec<_>>();
                let instrument = entry
                    .kind
                    .as_instrument_mut()
                    .ok_or("Missing preview instrument")?;
                if instrument.is_hosted() {
                    let state = &instrument.instrument_state;
                    let mut snapshot =
                        if instrument.instrument_id.starts_with(auris_vst3::ID_PREFIX) {
                            self.vst3.drum_probe_state(track, state)
                        } else {
                            self.hosted.drum_probe_state(track, state)
                        }
                        .map_err(|error| error.to_string())?;
                    snapshot.params.extend(state.params.clone());
                    instrument.instrument_state = snapshot;
                }
                entry
                    .kind
                    .note_clips_mut()
                    .ok_or("Track has no MIDI clips")?
                    .clear();
                entry.mixer = MixerStrip::default();
                entry.outputs = vec![Output::master()];
                let mut project = Project::new("Instrument preview", SAMPLE_RATE);
                project.tempo_map = auris_core::time::TempoMap::constant(120.0);
                project.tracks.push(entry);
                let length = project
                    .tempo_map
                    .seconds_to_ticks(Seconds(f64::from(hold_ms) / 1000.0));
                let clip = project
                    .add_midi_clip(track, "Reference note", Ticks::ZERO, length)
                    .ok_or("Could not build a reference clip")?;
                let clip = project
                    .midi_clip_mut(clip)
                    .ok_or("Missing reference clip")?;
                let mut note = Note::new(pitch, Ticks::ZERO, length);
                note.velocity = velocity;
                clip.notes.push(note);
                let frames = u64::from(hold_ms + tail_ms) * 48;
                let (source, baseline) = if edits.is_empty() {
                    (self.sound_design_render(project, track, frames)?, None)
                } else {
                    let baseline = self.sound_design_render(project.clone(), track, frames)?;
                    let instrument = project.tracks[0]
                        .kind
                        .as_instrument_mut()
                        .ok_or("Missing preview instrument")?;
                    for edit in edits {
                        instrument
                            .instrument_state
                            .params
                            .insert(edit.param, edit.value);
                    }
                    (
                        self.sound_design_render(project, track, frames)?,
                        Some(baseline),
                    )
                };
                let details = json!({
                    "track":track.0,"pitch":pitch,"velocity":velocity,"hold_ms":hold_ms,"tail_ms":tail_ms,
                    "revision":revision,"proposed_edits":proposed_edits,"automated_params":automated_params,
                    "render":"Dry reference note at 120 BPM, using static instrument parameters. Automation, inserts, and routing are excluded."
                });
                (
                    details,
                    Work::Measure {
                        source,
                        baseline,
                        profile,
                    },
                )
            }
        };
        Ok(Job {
            owner: Arc::clone(self.registry()),
            revision: self.revision(),
            details,
            work,
        })
    }

    fn sound_design_input(&self, source: Source) -> Result<Input, String> {
        match source {
            Source::File { path } => Ok(Input::File(self.resolve_workspace_path(&path)?)),
            Source::Clip {
                clip,
                start_seconds,
                end_seconds,
            } => {
                let clip = self
                    .project
                    .audio_clip(ClipId(clip))
                    .ok_or("Unknown audio clip")?;
                let buffer = self
                    .bank
                    .get(clip.source)
                    .ok_or("Audio source is not loaded")?;
                let duration = clip.length_frames as f64 / buffer.sample_rate();
                let end = end_seconds
                    .unwrap_or_else(|| duration.min(start_seconds.unwrap_or(0.0) + MAX_SECONDS));
                let (from, frames) = source_window(clip, buffer, start_seconds, Some(end))?;
                if frames as f64 / buffer.sample_rate() > MAX_SECONDS {
                    return Err("Measure at most 10 seconds of a clip at a time".into());
                }
                Ok(Input::Clip {
                    buffer: Arc::clone(buffer),
                    from,
                    frames,
                    clip_offset: clip.offset_frames,
                })
            }
        }
    }

    fn sound_design_render(
        &mut self,
        project: Project,
        track: TrackId,
        frames: u64,
    ) -> Result<Input, String> {
        use auris_core::plugin::{Instrument, PrepareContext};

        let mut placed = auris_engine::PlacedInstruments::new();
        let instrument = project.tracks[0]
            .kind
            .as_instrument()
            .ok_or("Missing preview instrument")?;
        if instrument.is_hosted() {
            let prepare = PrepareContext::new(
                SAMPLE_RATE,
                self.engine.max_block(),
                auris_engine::RENDER_CHANNELS,
            );
            let state = &instrument.instrument_state;
            let detached: Box<dyn Instrument> =
                if instrument.instrument_id.starts_with(auris_vst3::ID_PREFIX) {
                    Box::new(
                        self.vst3
                            .detached_instrument(track, state, &prepare)
                            .map_err(|error| error.to_string())?,
                    )
                } else {
                    Box::new(
                        self.hosted
                            .detached_instrument(track, state, &prepare)
                            .map_err(|error| error.to_string())?,
                    )
                };
            placed.insert(track, detached);
        }
        Ok(Input::Instrument {
            render: Box::new(RenderJob::new(
                project,
                Default::default(),
                Arc::clone(self.registry()),
                Default::default(),
                placed,
            )),
            frames,
        })
    }

    pub(crate) fn continue_sound_design(&self, result: Prepared) -> Result<String, String> {
        if !Arc::ptr_eq(self.registry(), &result.owner) || self.revision() != result.revision {
            return Err("Document changed during sound design measurement; measure again".into());
        }
        Ok(result.report)
    }
}

impl Job {
    pub(crate) fn run(self, cancelled: &AtomicBool) -> Result<Prepared, String> {
        let report = match self.work {
            Work::Measure {
                source,
                baseline,
                profile,
            } => {
                let (source, profile_report) = source.measure(profile.as_ref(), cancelled)?;
                let baseline = baseline
                    .map(|input| input.measure(profile.as_ref(), cancelled))
                    .transpose()?;
                let delta = baseline
                    .as_ref()
                    .map(|(baseline, _)| source.delta_from(baseline));
                let (baseline, baseline_profile) = baseline.unzip();
                let mut report = json!({
                    "input":self.details,"measured":source,"baseline":baseline,"delta_from_baseline":delta,
                    "interpretation":"Acoustic measurements. Compare the same input windows; level and timbre have separate metrics."
                });
                if let Some(profile_report) = profile_report {
                    report["profile"] = profile_report;
                    if let Some(Some(baseline_profile)) = baseline_profile {
                        report["baseline_profile"] = baseline_profile;
                    }
                }
                report
            }
            Work::Join {
                outgoing,
                incoming,
                outgoing_seconds,
                incoming_seconds,
                search_ms,
            } => {
                let outgoing = outgoing.read(cancelled)?;
                let incoming = incoming.read(cancelled)?;
                let mut report = join::inspect(
                    &outgoing,
                    &incoming,
                    outgoing_seconds,
                    incoming_seconds,
                    search_ms,
                    cancelled,
                )?;
                report["input"] = self.details;
                report
            }
        };
        Ok(Prepared {
            owner: self.owner,
            revision: self.revision,
            report: report.to_string(),
        })
    }
}

impl Input {
    fn measure(
        self,
        profile: Option<&ProfileOptions>,
        cancelled: &AtomicBool,
    ) -> Result<(Measurements, Option<Value>), String> {
        let buffer = self.read(cancelled)?;
        let measured = measure_audio(&buffer.audio, cancelled)?;
        let profile = profile
            .map(|options| profile::measure(&buffer, options, cancelled))
            .transpose()?;
        Ok((measured, profile))
    }

    fn read(self, cancelled: &AtomicBool) -> Result<SoundBuffer, String> {
        check(cancelled)?;
        let (audio, start_frame, clip_offset) = match self {
            Self::File(path) => {
                let metadata = path.metadata().map_err(|error| error.to_string())?;
                if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
                    return Err("Use a workspace audio file of at most 64 MiB".into());
                }
                let audio = auris_io::decode_audio_prefix(&path, MAX_SECONDS)
                    .map_err(|error| error.to_string())?
                    .buffer;
                (audio, 0, None)
            }
            Self::Clip {
                buffer,
                from,
                frames,
                clip_offset,
            } => {
                if buffer.channel_count() > 8 {
                    return Err("Sound analysis accepts at most eight channels".into());
                }
                (buffer.slice(from, frames), from, Some(clip_offset))
            }
            Self::Instrument { mut render, frames } => {
                render
                    .validate_complete()
                    .map_err(|error| error.to_string())?;
                let audio = render
                    .render(
                        &OfflineOptions {
                            end_frames: Some(frames),
                            include_tail: false,
                            ..Default::default()
                        },
                        &mut RenderProgress::default().cancelled_by(cancelled),
                    )
                    .map_err(|error| error.to_string())?;
                (audio, 0, None)
            }
        };
        check(cancelled)?;
        Ok(SoundBuffer {
            audio,
            start_frame,
            clip_offset,
        })
    }
}

fn check(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Sound design measurement cancelled".into());
    }
    Ok(())
}

#[derive(Serialize)]
pub(super) struct Measurements {
    sample_rate: f64,
    channels: usize,
    duration_ms: f64,
    peak_dbfs: Option<f64>,
    rms_dbfs: Option<f64>,
    samples_at_or_above_full_scale: usize,
    silent: bool,
    onset_ms: Option<f64>,
    attack_ms: Option<f64>,
    energy90_ms: Option<f64>,
    end_20pct_energy_ratio: Option<f64>,
    spectrum: Option<DrumSpectrum>,
}

pub(super) fn measure_audio(
    audio: &AudioBuffer,
    cancelled: &AtomicBool,
) -> Result<Measurements, String> {
    check(cancelled)?;
    let result = analyze_drum_audio(audio)?;
    let silent = result.character == AcousticCharacter::Silent;
    // Use per-channel energy, so stereo signals with opposite polarity retain their envelope.
    let block = (audio.sample_rate() * 0.005).round() as usize;
    let start = (result.onset_seconds * audio.sample_rate()).round() as usize;
    let energies = (start..audio.frame_count())
        .step_by(block)
        .map(|offset| {
            let end = (offset + block).min(audio.frame_count());
            audio
                .iter_channels()
                .map(|channel| {
                    channel[offset..end]
                        .iter()
                        .map(|&x| f64::from(x).powi(2))
                        .sum::<f64>()
                })
                .sum::<f64>()
                / (end - offset) as f64
        })
        .collect::<Vec<_>>();
    let max = energies.iter().copied().fold(0.0, f64::max);
    let attack_ms = energies
        .iter()
        .position(|energy| *energy >= 0.81 * max)
        .map(|index| 1000.0 * (index * block) as f64 / audio.sample_rate());
    let db = |value: f64| (value > 0.0).then(|| 20.0 * value.log10());
    check(cancelled)?;
    Ok(Measurements {
        sample_rate: audio.sample_rate(),
        channels: audio.channel_count(),
        duration_ms: 1000.0 * audio.duration_seconds(),
        peak_dbfs: db(result.peak),
        rms_dbfs: db(result.rms),
        samples_at_or_above_full_scale: audio
            .iter_channels()
            .flatten()
            .filter(|sample| sample.abs() >= 1.0)
            .count(),
        silent,
        onset_ms: (!silent).then_some(result.onset_seconds * 1000.0),
        attack_ms: attack_ms.filter(|_| !silent),
        energy90_ms: (!silent).then_some(result.energy_duration_seconds * 1000.0),
        end_20pct_energy_ratio: (!silent).then_some(result.sustained_energy),
        spectrum: (!silent).then_some(result.spectrum),
    })
}

impl Measurements {
    fn delta_from(&self, baseline: &Self) -> Value {
        let delta =
            |measured: Option<f64>, before: Option<f64>| measured.zip(before).map(|(a, b)| a - b);
        let spectrum = self
            .spectrum
            .as_ref()
            .zip(baseline.spectrum.as_ref())
            .map(|(a, b)| {
                json!({"centroid_hz":a.centroid_hz - b.centroid_hz,
                   "low_energy_fraction":a.low - b.low,"body_energy_fraction":a.body - b.body,
                   "high_energy_fraction":a.high - b.high,"flatness":a.flatness - b.flatness})
            });
        json!({
            "duration_ms":self.duration_ms - baseline.duration_ms,
            "peak_db":delta(self.peak_dbfs,baseline.peak_dbfs),"rms_db":delta(self.rms_dbfs,baseline.rms_dbfs),
            "onset_ms":delta(self.onset_ms,baseline.onset_ms),"attack_ms":delta(self.attack_ms,baseline.attack_ms),
            "energy90_ms":delta(self.energy90_ms,baseline.energy90_ms),
            "end_20pct_energy_ratio":delta(self.end_20pct_energy_ratio,baseline.end_20pct_energy_ratio),
            "spectrum":spectrum
        })
    }
}
