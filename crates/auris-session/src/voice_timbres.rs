//! What each installed singing voice sounds like, measured once and kept for every project.
//!
//! The voice map places every speaker of every installed voice the way the timbre map places an
//! instrument: by measurement, never by name. Each speaker sings the same short probe —
//! [`PROBE_SYLLABLES`] on each of [`PROBE_PITCHES`], every note from silence — through the frames
//! and score a song is sung with, and [`auris_analysis::voice_timbre`] reads the recording. That
//! module's documentation is the account of what is measured and why.
//!
//! The pitches are the same for every voice, so two voices are compared under one condition;
//! where a voice is *comfortable* is a separate fact, measured by [`crate::voice_ranges`].
//! They lie inside E3–G5, the span every VOICEVOX 0.26.2 style measured usable.
//!
//! A probe costs one synthesis of about seventeen seconds per speaker, so its reading is kept in
//! `voice_timbres.json` beside the range book, keyed by voice and speaker and stamped with the
//! entry file's size and modification time. A map opened again reads the book and loads no
//! voice whose speakers are all in it; a changed file, or a rescan, sings again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use auris_analysis::voice_timbre::{VoiceAxes, VoiceDescriptors};
use auris_core::project::SingerVoice;
use auris_core::time::TempoMap;
use auris_singer::{CurveSources, VoiceModel};
use serde::{Deserialize, Serialize};

use crate::speaker_book::{SpeakerBook, SpeakerEntry, SpeakerLibrary};
use crate::voice_ranges::{identity_digest, sung_probe};
use crate::{SessionError, SingerVoiceLoadJob, SingerVoiceLoadResult};

/// The probe that wrote an entry. Raise it whenever the probe, the descriptors or the
/// reference envelope change, so voices measured the old way are sung again.
pub const ALGORITHM: u32 = 1;
/// The pitches every probe syllable is sung at: G3, C4 and G4.
pub const PROBE_PITCHES: [u8; 3] = [55, 60, 67];
/// The syllables sung at each pitch: the five vowels, whose formants carry the voice's colour,
/// then a liquid and a fricative onset, since a lyric arrives through its consonants.
pub const PROBE_SYLLABLES: [&str; 7] = ["あ", "い", "う", "え", "お", "ら", "さ"];
/// The pitch whose part of the probe is kept as the voice's audition: middle C.
pub const PREVIEW_PITCH: u8 = 60;
/// How long each probe note is held.
const NOTE_SECONDS: f64 = 0.6;
/// The silence before each probe note.
const GAP_SECONDS: f64 = 0.2;
/// The most speakers one map holds.
pub const MAX_MAPPED_VOICES: usize = 1024;

/// One probe note, as it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeSpan {
    /// The written MIDI pitch.
    pub pitch: u8,
    /// The syllable sung, one of [`PROBE_SYLLABLES`].
    pub syllable: &'static str,
    /// Where the note starts, in seconds from the start of the recording.
    pub from: f64,
    /// Where the note ends.
    pub to: f64,
}

/// The probe one speaker sang.
#[derive(Clone, Debug)]
pub struct VoiceProbe {
    /// The speaker's position in the voice's own list.
    pub speaker_index: u32,
    /// The speaker's name in that list.
    pub speaker: String,
    /// A digest of the synthesis identity it was sung on.
    pub identity: String,
    /// The recording, mono.
    pub samples: Vec<f32>,
    /// Its sample rate.
    pub sample_rate: u32,
    /// Where each note was written.
    pub spans: Vec<ProbeSpan>,
}

/// The vowel a probe syllable holds plainly, if it is one of the five.
fn vowel(syllable: &str) -> Option<auris_analysis::voice_timbre::Vowel> {
    use auris_analysis::voice_timbre::Vowel;
    Some(match syllable {
        "あ" => Vowel::A,
        "い" => Vowel::I,
        "う" => Vowel::U,
        "え" => Vowel::E,
        "お" => Vowel::O,
        _ => return None,
    })
}

impl VoiceProbe {
    /// Reads the recording; `None` when the speaker did not sing it.
    pub fn descriptors(&self) -> Option<VoiceDescriptors> {
        let notes: Vec<_> = self
            .spans
            .iter()
            .map(|span| auris_analysis::voice_timbre::ProbeNote {
                pitch: span.pitch,
                vowel: vowel(span.syllable),
                from: span.from,
                to: span.to,
            })
            .collect();
        auris_analysis::voice_timbre::voice_descriptors(
            &self.samples,
            f64::from(self.sample_rate),
            &notes,
        )
    }

    /// The part of the recording sung at `pitch`, from just before its first note to just
    /// after its last; empty when no note was sung there.
    pub fn excerpt(&self, pitch: u8) -> &[f32] {
        let mut at_pitch = self.spans.iter().filter(|span| span.pitch == pitch);
        let Some(first) = at_pitch.next() else {
            return &[];
        };
        let last = at_pitch.next_back().unwrap_or(first);
        let rate = f64::from(self.sample_rate);
        let at = |seconds: f64| ((seconds.max(0.0) * rate) as usize).min(self.samples.len());
        &self.samples[at(first.from - GAP_SECONDS)..at(last.to + GAP_SECONDS)]
    }
}

/// The notes of the full probe, as `(pitch, syllable)`.
pub fn probe_notes() -> Vec<(u8, &'static str)> {
    PROBE_PITCHES
        .iter()
        .flat_map(|&pitch| notes_at(pitch))
        .collect()
}

/// The probe's syllables at one pitch: what an audition sings.
pub fn notes_at(pitch: u8) -> impl Iterator<Item = (u8, &'static str)> {
    PROBE_SYLLABLES
        .iter()
        .map(move |&syllable| (pitch, syllable))
}

/// A probe captured on the session thread, or from a loaded voice, to be sung on a worker.
pub struct VoiceTimbreJob {
    pub(crate) voice: PathBuf,
    pub(crate) model: Arc<Mutex<VoiceModel>>,
    pub(crate) singer: SingerVoice,
    pub(crate) frame_hop: f64,
    pub(crate) sources: CurveSources,
    pub(crate) sample_rate: u32,
    pub(crate) speakers: Vec<(u32, String)>,
    pub(crate) notes: Vec<(u8, &'static str)>,
}

impl VoiceTimbreJob {
    /// The voice file being measured.
    pub fn voice(&self) -> &Path {
        &self.voice
    }

    /// How many speakers the job will sing.
    pub fn speakers(&self) -> usize {
        self.speakers.len()
    }

    /// Drops speakers already covered by a cached measurement.
    pub(crate) fn retain_speakers(&mut self, keep: impl Fn(&str) -> bool) {
        self.speakers.retain(|(_, speaker)| keep(speaker));
    }

    /// Sings the probe for every speaker. Touches no document; `Ok(None)` when cancelled.
    ///
    /// One synthesis per speaker, of about seventeen seconds of audio.
    pub fn sing(self, cancelled: &AtomicBool) -> Result<Option<Vec<VoiceProbe>>, SessionError> {
        let mut probes = Vec::with_capacity(self.speakers.len());
        let finished = self.sing_each(cancelled, |_, probe| {
            probes.push(probe?);
            Ok(())
        })?;
        Ok(finished.then_some(probes))
    }

    /// Sings the probe speaker by speaker, handing each result to `each` as it is ready, so a
    /// caller can count progress and keep going past one speaker that fails. `Ok(false)` when
    /// cancelled.
    pub(crate) fn sing_each(
        self,
        cancelled: &AtomicBool,
        mut each: impl FnMut(&str, Result<VoiceProbe, SessionError>) -> Result<(), SessionError>,
    ) -> Result<bool, SessionError> {
        let tempo = TempoMap::default();
        let tuning = auris_core::Tuning::default();
        let (track, written) = sung_probe(
            &self.singer,
            self.frame_hop,
            &self.notes,
            NOTE_SECONDS,
            GAP_SECONDS,
            &tempo,
        );
        let frames = auris_vocal::render_frames_with_sources(&track, &tempo, &tuning, self.sources);
        let (score, _) = auris_vocal::frames::render_score_with_origins(&track, &tempo, &tuning);
        let spans: Vec<ProbeSpan> = self
            .notes
            .iter()
            .zip(written)
            .map(|(&(pitch, syllable), (from, to))| ProbeSpan {
                pitch,
                syllable,
                from,
                to,
            })
            .collect();
        for (speaker_index, speaker) in &self.speakers {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let render = self
                .model
                .lock()
                .map_err(|_| auris_singer::SingError::Cancelled)
                .and_then(|mut model| {
                    model.sing_render_with(&frames, &score, *speaker_index, 0, |_, _| {
                        !cancelled.load(Ordering::Relaxed)
                    })
                });
            if cancelled.load(Ordering::Relaxed) {
                return Ok(false);
            }
            each(
                speaker,
                render
                    .map(|render| VoiceProbe {
                        speaker_index: *speaker_index,
                        speaker: speaker.clone(),
                        identity: identity_digest(render.provenance.as_deref()),
                        samples: render.samples,
                        sample_rate: self.sample_rate,
                        spans: spans.clone(),
                    })
                    .map_err(SessionError::from),
            )?;
        }
        Ok(true)
    }
}

/// One measured voice and speaker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceTimbreEntry {
    /// The voice's entry file, as `list_voices` and the track name it.
    pub voice: PathBuf,
    /// The voice's display name.
    pub voice_name: String,
    /// The speaker's name in the voice's own list.
    pub speaker: String,
    /// The speaker's position in that list.
    pub speaker_index: u32,
    /// File stamp, plus live VOICEVOX version and query/decode IDs when available.
    pub file_stamp: String,
    /// A digest of the synthesis identity the probe was sung on.
    pub identity: String,
    /// The [`ALGORITHM`] that measured it.
    pub algorithm: u32,
    /// What was read.
    #[serde(flatten)]
    pub descriptors: StoredDescriptors,
}

/// [`VoiceDescriptors`] as the book stores them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredDescriptors {
    /// The feature vector for similarity and grouping.
    pub features: Vec<f64>,
    /// Mean spectral tilt, in dB.
    pub tilt_db: f64,
    /// Mean YIN aperiodicity.
    pub aperiodicity: f64,
    /// The vocal-tract scale.
    pub tract_scale: f64,
}

impl From<VoiceDescriptors> for StoredDescriptors {
    fn from(d: VoiceDescriptors) -> Self {
        Self {
            features: d.features,
            tilt_db: d.tilt_db,
            aperiodicity: d.aperiodicity,
            tract_scale: d.tract_scale,
        }
    }
}

impl VoiceTimbreEntry {
    /// Where the speaker sits on the map.
    pub fn axes(&self) -> VoiceAxes {
        VoiceAxes::from_descriptors(&VoiceDescriptors {
            features: Vec::new(),
            tilt_db: self.descriptors.tilt_db,
            aperiodicity: self.descriptors.aperiodicity,
            tract_scale: self.descriptors.tract_scale,
        })
    }
}

impl SpeakerEntry for VoiceTimbreEntry {
    const FILE: &'static str = "voice_timbres.json";
    const ALGORITHM: u32 = ALGORITHM;
    fn voice(&self) -> &Path {
        &self.voice
    }
    fn speaker(&self) -> &str {
        &self.speaker
    }
    fn speaker_index(&self) -> u32 {
        self.speaker_index
    }
    fn algorithm(&self) -> u32 {
        self.algorithm
    }
}

/// Every measured voice timbre of this installation.
pub type VoiceTimbreBook = SpeakerBook<VoiceTimbreEntry>;

/// The timbre book a session reads from, and the file it keeps it in, if any.
pub(crate) type VoiceTimbreLibrary = SpeakerLibrary<VoiceTimbreEntry>;

/// The size and modification time of a voice's entry, as a measurement is stamped with.
/// A folder entry (a DiffSinger voicebank) changes when a file is added to or removed from it.
pub fn file_stamp(path: &Path) -> String {
    let Ok(metadata) = std::fs::metadata(path) else {
        return String::new();
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    format!("{}:{modified}", metadata.len())
}

/// Cancellation and progress shared between a map worker and the window that started it.
#[derive(Debug, Default)]
pub struct VoiceMapControl {
    cancelled: AtomicBool,
    completed: AtomicUsize,
    total: AtomicUsize,
    singing: AtomicUsize,
    checkpoint: Mutex<Vec<VoiceTimbreEntry>>,
}

impl VoiceMapControl {
    /// Asks the worker to stop at its next speaker.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Stops the scan and takes completed measurements for reuse on the next scan.
    pub fn cancel_and_take_measurements(&self) -> Vec<VoiceTimbreEntry> {
        self.cancel();
        std::mem::take(&mut *self.checkpoint.lock().unwrap())
    }

    /// Whether [`Self::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Speakers placed so far, from the book or freshly sung.
    pub fn completed(&self) -> usize {
        self.completed.load(Ordering::Relaxed)
    }

    /// Speakers found so far. Grows as voices load, since a voice's speakers are only known
    /// once it is open.
    pub fn total(&self) -> usize {
        self.total.load(Ordering::Relaxed)
    }

    /// Speakers sung so far in this scan rather than read from the book: what makes a first
    /// scan slow.
    pub fn singing(&self) -> usize {
        self.singing.load(Ordering::Relaxed)
    }

    /// Counts `count` more speakers found.
    pub(crate) fn found(&self, count: usize) {
        self.total.fetch_add(count, Ordering::Relaxed);
    }

    /// Counts one speaker sung now rather than read from a book.
    pub(crate) fn sang(&self) {
        self.singing.fetch_add(1, Ordering::Relaxed);
    }

    /// Counts one speaker finished, measured or failed.
    pub(crate) fn finished(&self) {
        self.completed.fetch_add(1, Ordering::Relaxed);
    }

    /// The flag [`Self::cancel`] sets, for a job that takes one.
    pub(crate) fn cancelled(&self) -> &AtomicBool {
        &self.cancelled
    }
}

/// One installed voice, as the map job found it.
pub(crate) struct VoiceMapSource {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) load: SingerVoiceLoadJob,
}

/// Every installed voice, captured on the session thread to be measured on a worker.
pub struct VoiceMapJob {
    pub(crate) voices: Vec<VoiceMapSource>,
    pub(crate) book: VoiceTimbreBook,
    pub(crate) refresh: bool,
    pub(crate) retain_models: bool,
}

/// One speaker on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct VoicePoint {
    /// The measurement it is placed by.
    pub entry: VoiceTimbreEntry,
    /// Where it sits.
    pub axes: VoiceAxes,
    /// The probe's middle-C phrase at the model's rate, when it was sung in this scan.
    pub preview: Option<Arc<[f32]>>,
    /// The model's rate for [`Self::preview`].
    pub preview_rate: u32,
}

impl VoicePoint {
    /// A speaker placed from a kept measurement, with no audition of its own.
    pub fn from_entry(entry: VoiceTimbreEntry) -> Self {
        Self {
            axes: entry.axes(),
            entry,
            preview: None,
            preview_rate: 0,
        }
    }

    /// The name a list shows: the speaker, which for a single-speaker voice is the voice.
    pub fn name(&self) -> &str {
        &self.entry.speaker
    }
}

/// One populated group of voices.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceCluster {
    /// The group label; stable only within one map.
    pub id: usize,
    /// How many speakers it holds.
    pub size: usize,
    /// Its speakers, nearest its centre first.
    pub members: Vec<usize>,
}

impl VoiceCluster {
    /// The speaker nearest the group's centre, which names it.
    pub fn representative(&self) -> usize {
        self.members[0]
    }
}

/// A voice that could not be placed, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceMapFailure {
    /// The voice's display name.
    pub voice: String,
    /// The speaker, when one speaker failed rather than the whole voice.
    pub speaker: Option<String>,
    /// What went wrong.
    pub reason: String,
}

/// Every placed speaker, its group and its neighbours.
#[derive(Clone, Debug)]
pub struct VoiceMap {
    points: Vec<VoicePoint>,
    standardized: Vec<Vec<f64>>,
    clusters: Vec<usize>,
    summaries: Vec<VoiceCluster>,
    failures: Vec<VoiceMapFailure>,
    limited: bool,
}

/// What a map worker hands back to the session.
pub struct VoiceMapResult {
    pub(crate) map: VoiceMap,
    pub(crate) measured: Vec<VoiceTimbreEntry>,
    pub(crate) loaded: Vec<SingerVoiceLoadResult>,
}

impl VoiceMapResult {
    /// How many speakers this scan sang rather than read from the book.
    pub fn measured_count(&self) -> usize {
        self.measured.len()
    }

    /// The map, for a caller that keeps nothing: a test, or a one-off listing.
    pub fn map(&self) -> &VoiceMap {
        &self.map
    }
}

impl VoiceMapJob {
    /// How many voices the job will open or read.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// Measures every speaker the book does not already hold, and builds the map.
    pub fn run(self, control: &VoiceMapControl) -> Result<VoiceMapResult, SessionError> {
        self.run_until(&control.cancelled, control)
    }

    /// [`Self::run`], also stopping when `stop` is raised: for a caller with a cancellation
    /// flag of its own. `control` still counts progress.
    pub fn run_until(
        self,
        stop: &AtomicBool,
        control: &VoiceMapControl,
    ) -> Result<VoiceMapResult, SessionError> {
        let mut points = Vec::new();
        control.checkpoint.lock().unwrap().clear();
        let mut loaded = Vec::new();
        let mut failures = Vec::new();
        let mut limited = false;
        let cancelled = || -> Result<(), SessionError> {
            if stop.load(Ordering::Relaxed) || control.is_cancelled() {
                Err(auris_singer::SingError::Cancelled.into())
            } else {
                Ok(())
            }
        };
        for source in self.voices {
            cancelled()?;
            if points.len() >= MAX_MAPPED_VOICES {
                limited = true;
                break;
            }
            let fail = |reason: String| VoiceMapFailure {
                voice: source.name.clone(),
                speaker: None,
                reason,
            };
            let stamp = match source.load.entry_path() {
                Ok(path) => file_stamp(&path),
                Err(error) => {
                    failures.push(fail(error.to_string()));
                    continue;
                }
            };
            let is_voicevox = crate::library::voice_source_kind(&source.path)
                == Some(crate::VoiceSourceKind::Voicevox);
            let mut kept: Vec<_> = self
                .book
                .for_voice(&source.path)
                .into_iter()
                .filter(|entry| {
                    entry.file_stamp == stamp
                        || (is_voicevox
                            && entry
                                .file_stamp
                                .strip_prefix(&stamp)
                                .is_some_and(|tail| tail.starts_with('|')))
                })
                .cloned()
                .collect();
            if !self.refresh && !kept.is_empty() && !is_voicevox {
                control.total.fetch_add(kept.len(), Ordering::Relaxed);
                control.completed.fetch_add(kept.len(), Ordering::Relaxed);
                points.extend(kept.into_iter().map(VoicePoint::from_entry));
                continue;
            }
            let result = match source.load.run(stop) {
                Ok(Some(result)) => result,
                Ok(None) => return Err(auris_singer::SingError::Cancelled.into()),
                Err(error) => {
                    if !self.refresh && !kept.is_empty() {
                        control.total.fetch_add(kept.len(), Ordering::Relaxed);
                        control.completed.fetch_add(kept.len(), Ordering::Relaxed);
                        points.extend(kept.into_iter().map(VoicePoint::from_entry));
                    } else {
                        failures.push(fail(error.to_string()));
                    }
                    continue;
                }
            };
            let start = points.len();
            let remaining = MAX_MAPPED_VOICES - start;
            let selection = result.map_selection(remaining);
            limited |= selection.is_some();
            let mut job = match result.timbre_job(selection.as_deref(), probe_notes()) {
                Ok(job) => job,
                Err(error) => {
                    failures.push(fail(error.to_string()));
                    continue;
                }
            };

            let mut stamps = std::collections::HashMap::new();
            if let Some(version) = result.catalog_version() {
                let model = result.model();
                let model = model
                    .lock()
                    .map_err(|_| auris_singer::SingError::Cancelled)?;
                for (index, name) in &job.speakers {
                    if let Some((query, decode)) = model.voicevox_style_ids(*index) {
                        stamps.insert(
                            name.clone(),
                            (*index, format!("{stamp}|{version}:{query}:{decode}")),
                        );
                    }
                }
                kept.retain_mut(|entry| {
                    let Some((index, expected)) = stamps.get(&entry.speaker) else {
                        return false;
                    };
                    entry.speaker_index = *index;
                    entry.file_stamp == *expected
                });
            }
            if !self.refresh && !kept.is_empty() {
                let kept_names: std::collections::HashSet<&str> =
                    kept.iter().map(|entry| entry.speaker.as_str()).collect();
                job.retain_speakers(|speaker| !kept_names.contains(speaker));
                control.total.fetch_add(kept.len(), Ordering::Relaxed);
                control.completed.fetch_add(kept.len(), Ordering::Relaxed);
                points.extend(kept.into_iter().map(VoicePoint::from_entry));
                if job.speakers() == 0 {
                    if self.retain_models {
                        loaded.push(result);
                    }
                    continue;
                }
            }
            control.total.fetch_add(job.speakers(), Ordering::Relaxed);
            let voice_name = result.voice_name();
            let finished = job.sing_each(stop, |speaker, probe| {
                control.sang();
                let probe = match probe {
                    Ok(probe) => probe,
                    Err(error) => {
                        failures.push(VoiceMapFailure {
                            speaker: Some(speaker.to_owned()),
                            ..fail(error.to_string())
                        });
                        control.finished();
                        return Ok(());
                    }
                };
                let Some(descriptors) = probe.descriptors() else {
                    failures.push(VoiceMapFailure {
                        voice: source.name.clone(),
                        speaker: Some(probe.speaker.clone()),
                        reason: "the probe came out silent".into(),
                    });
                    control.finished();
                    return Ok(());
                };
                let entry = VoiceTimbreEntry {
                    voice: source.path.clone(),
                    voice_name: voice_name.clone(),
                    speaker: probe.speaker.clone(),
                    speaker_index: probe.speaker_index,
                    file_stamp: stamps
                        .get(speaker)
                        .map_or_else(|| stamp.clone(), |(_, key)| key.clone()),
                    identity: probe.identity.clone(),
                    algorithm: ALGORITHM,
                    descriptors: descriptors.into(),
                };
                control.checkpoint.lock().unwrap().push(entry.clone());

                points.push(VoicePoint {
                    axes: entry.axes(),
                    entry,
                    preview: Some(probe.excerpt(PREVIEW_PITCH).into()),
                    preview_rate: probe.sample_rate,
                });
                control.finished();
                Ok(())
            })?;
            points[start..].sort_by_key(|point| point.entry.speaker_index);
            if !finished {
                return Err(auris_singer::SingError::Cancelled.into());
            }
            if self.retain_models {
                loaded.push(result);
            }
        }
        points.truncate(MAX_MAPPED_VOICES);
        Ok(VoiceMapResult {
            map: VoiceMap::new(points, failures, limited)?,
            measured: std::mem::take(&mut *control.checkpoint.lock().unwrap()),
            loaded,
        })
    }
}

impl VoiceMap {
    /// Groups placed speakers in the full feature space.
    pub fn new(
        points: Vec<VoicePoint>,
        failures: Vec<VoiceMapFailure>,
        limited: bool,
    ) -> Result<Self, SessionError> {
        let failure = |message: &str| SessionError::MusicAnalysis(message.to_string());
        let width = points
            .first()
            .map_or(0, |point| point.entry.descriptors.features.len());
        // Every entry of one algorithm has one width; an entry that does not is not this
        // probe's, and is left off rather than compared dimension by mismatched dimension.
        let points: Vec<_> = points
            .into_iter()
            .filter(|point| point.entry.descriptors.features.len() == width)
            .collect();
        let (standardized, clusters) = match points.len() {
            0 => (Vec::new(), Vec::new()),
            1 => (vec![vec![0.0; width]], vec![0]),
            _ => {
                let groups = voice_groups(&points, width).map_err(failure)?;
                (groups.standardized, groups.clusters)
            }
        };
        let summaries = summarize(&standardized, &clusters);
        Ok(Self {
            points,
            standardized,
            clusters,
            summaries,
            failures,
            limited,
        })
    }

    /// The placed speakers.
    pub fn points(&self) -> &[VoicePoint] {
        &self.points
    }

    /// Each speaker's group, in the order of [`Self::points`].
    pub fn clusters(&self) -> &[usize] {
        &self.clusters
    }

    /// The populated groups.
    pub fn cluster_summaries(&self) -> &[VoiceCluster] {
        &self.summaries
    }

    /// A second group when its nearest example is within 15% of the closest
    /// same-group neighbour. This is a distance comparison, not a probability.
    pub fn adjacent_group(&self, index: usize) -> Option<usize> {
        let own = *self.clusters.get(index)?;
        let mut within = f64::INFINITY;
        let mut outside = (f64::INFINITY, own);
        for (i, row) in self.standardized.iter().enumerate() {
            if i == index {
                continue;
            }
            let d = distance(&self.standardized[index], row);
            if self.clusters[i] == own {
                within = within.min(d);
            } else if d < outside.0 {
                outside = (d, self.clusters[i]);
            }
        }
        (within.is_finite() && outside.0 <= 1.15 * within).then_some(outside.1)
    }

    /// The voices or speakers that could not be placed.
    pub fn failures(&self) -> &[VoiceMapFailure] {
        &self.failures
    }

    /// Whether more speakers were installed than one map holds.
    pub fn limited(&self) -> bool {
        self.limited
    }

    /// The speaker of `voice` named `speaker`.
    pub fn find(&self, voice: &Path, speaker: &str) -> Option<usize> {
        self.points.iter().position(|point| {
            crate::speaker_book::same_file(&point.entry.voice, voice)
                && point.entry.speaker == speaker
        })
    }

    /// Up to `limit` other speakers, nearest first by full-feature distance.
    pub fn nearest(&self, index: usize, limit: usize) -> Vec<(usize, f64)> {
        let Some(query) = self.standardized.get(index) else {
            return Vec::new();
        };
        let mut neighbours: Vec<_> = self
            .standardized
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(i, row)| (i, distance(row, query)))
            .collect();
        neighbours.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        neighbours.truncate(limit);
        neighbours
    }

    /// Speakers ordered by distance from targets on the map's axes, each 0..1 (0 the axis's
    /// low end); an axis with no target does not count.
    pub fn search(&self, targets: &VoiceTargets) -> Vec<(usize, f64)> {
        let mut ranked: Vec<_> = self
            .points
            .iter()
            .enumerate()
            .map(|(i, point)| (i, targets.distance(point.axes)))
            .collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        ranked
    }
}

/// Targets on the voice map's axes, each 0 (dark, clean, light) to 1 (bright, breathy, deep).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceTargets {
    /// Brightness.
    pub brightness: Option<f64>,
    /// Breathiness.
    pub breathiness: Option<f64>,
    /// Depth.
    pub depth: Option<f64>,
}

impl VoiceTargets {
    /// Euclidean distance on the axes that have a target, in 0..1 units.
    pub fn distance(&self, axes: VoiceAxes) -> f64 {
        let unit = |value: f64| (value + 1.0) / 2.0;
        [
            (self.brightness, axes.brightness),
            (self.breathiness, axes.breathiness),
            (self.depth, axes.depth),
        ]
        .into_iter()
        .filter_map(|(target, value)| target.map(|t| (t.clamp(0.0, 1.0) - unit(value)).powi(2)))
        .sum::<f64>()
        .sqrt()
    }

    /// Whether no axis has a target.
    pub fn is_empty(&self) -> bool {
        self.brightness.is_none() && self.breathiness.is_none() && self.depth.is_none()
    }
}

fn distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

// Approximate the low-mid resonance of each vowel from the stored 32-band
// mel cepstrum. Contrast cancels the unknown DC term. This is a cue to nasal
// colour, not an estimate of nasal airflow.
fn vowel_contrasts(features: &[f64]) -> [f64; 21] {
    use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
    let mut out = [0.; 21];
    let mut means = [[0.; FEATURES_PER_NOTE]; PROBE_PITCHES.len()];
    let basis: [f64; 12] = std::array::from_fn(|i| {
        let angle = std::f64::consts::PI * (i + 1) as f64 / 32.;
        ((3.5 * angle).cos() - 0.5 * ((0.5 * angle).cos() + (7.5 * angle).cos())) * 2.
            / 32_f64.sqrt()
    });
    for (mean, pitch) in means.iter_mut().zip(
        features
            .as_chunks::<{ PROBE_SYLLABLES.len() * FEATURES_PER_NOTE }>()
            .0,
    ) {
        for (contrast, note) in out[..5]
            .iter_mut()
            .zip(pitch.as_chunks::<FEATURES_PER_NOTE>().0)
        {
            *contrast += basis.iter().zip(note).map(|(w, x)| w * x).sum::<f64>()
                / PROBE_PITCHES.len() as f64;
            for (sum, x) in mean.iter_mut().zip(note) {
                *sum += x / 5.;
            }
        }
    }
    // Pool breath noise across vowels, then compare high and low registers
    // without letting any single consonant or unreliable voiced flag dominate.
    out[5] = means.iter().map(|p| p[14]).sum::<f64>() / means.len() as f64;
    for (i, delta) in out[6..].iter_mut().enumerate() {
        *delta = means[means.len() - 1][i] - means[0][i];
    }
    out
}

// Separate vowel articulation from delivery without relying on speaker names
// or assuming that every multi-speaker file represents a single singer.
fn append_voice_profile(row: &mut Vec<f64>) {
    use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
    let mut shape = [[0.; 11]; 5];
    let mut delivery = [[0.; 3]; PROBE_PITCHES.len()];
    let pitches = row
        .as_chunks::<{ PROBE_SYLLABLES.len() * FEATURES_PER_NOTE }>()
        .0;
    for (pitch, style) in pitches.iter().zip(&mut delivery) {
        for (note, vowel) in pitch
            .as_chunks::<FEATURES_PER_NOTE>()
            .0
            .iter()
            .zip(&mut shape)
        {
            // Skip the first cepstral coefficient, which mostly tracks tilt.
            for (mean, value) in vowel.iter_mut().zip(&note[1..12]) {
                *mean += value / PROBE_PITCHES.len() as f64;
            }
            // Tilt, log centroid and aperiodicity at this pitch.
            for (mean, value) in style.iter_mut().zip(&note[12..15]) {
                *mean += value / 5.;
            }
        }
    }
    // A change in vocal effort can colour every vowel alike. The differences
    // between vowels survive that shift. The original notes retain absolute shape.
    let common: [f64; 11] = std::array::from_fn(|k| shape.iter().map(|v| v[k]).sum::<f64>() / 5.);
    for vowel in shape {
        row.extend(vowel.iter().zip(common).map(|(x, mean)| x - mean));
    }
    row.extend(delivery.into_iter().flatten());
}

fn voice_groups(
    points: &[VoicePoint],
    width: usize,
) -> Result<auris_dsp::timbre::TimbreGroups, &'static str> {
    use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
    let notes = PROBE_PITCHES.len() * PROBE_SYLLABLES.len();
    let mut weights = Vec::new();
    let mut rows: Vec<_> = points
        .iter()
        .map(|p| p.entry.descriptors.features.clone())
        .collect();
    if width == notes * FEATURES_PER_NOTE {
        for i in 0..notes {
            // Vowels are stable across languages. Give consonant transitions less leverage.
            let share = if i % PROBE_SYLLABLES.len() < 5 {
                1.
            } else {
                0.5
            } / (6. * PROBE_PITCHES.len() as f64);
            weights.extend([(share * 0.45 / 12., 0.5); 12]);
            weights.extend([
                (share * 0.13, 2.),
                (share * 0.10, 0.08),
                (share * 0.12, 0.04),
                (share * 0.02, 0.3),
            ]);
        }
        for (row, p) in rows.iter_mut().zip(points) {
            let contrasts = vowel_contrasts(row);
            append_voice_profile(row);
            row.push(p.entry.descriptors.tract_scale.max(0.01).ln());
            row.extend(contrasts);
        }
        // Weight each family as a whole, independent of the number of coordinates.
        // Delivery is already represented per note, so the pooled readings
        // should only break close ties, not override a distinctive style.
        // Ease in the extra standardized coordinates while the library is
        // too small to estimate their spread reliably.
        let support = (rows.len() as f64 / 24.).min(1.);
        weights.extend([(support * 0.03 / 55., 0.5); 55]);
        let delivery = support * 0.01 / (3 * PROBE_PITCHES.len()) as f64;
        for _ in PROBE_PITCHES {
            weights.extend([(delivery, 2.), (delivery, 0.08), (delivery, 0.04)]);
        }
        // The template fit is a single estimate shared by all notes. Across repeated
        // VOICEVOX renders its variation relative to speaker spread was about ten
        // times that of spectral tilt. Keep it below a consistent centroid shift.
        weights.push((0.05, 0.035));
        // Small equal budgets preserve repeatability across independent renders.
        weights.extend([(0.03 / 5., 0.4); 5]);
        weights.push((0.03, 0.04));
        weights.extend(
            [0.5; 12]
                .into_iter()
                .chain([2., 0.08, 0.04])
                .map(|floor| (0.03 / 15., floor)),
        );
    } else {
        weights.resize(width, (1., 0.01));
    }
    crate::probe_groups::group_voices(rows, &weights)
}

fn summarize(standardized: &[Vec<f64>], clusters: &[usize]) -> Vec<VoiceCluster> {
    let mut summaries = Vec::new();
    for id in 0..=clusters.iter().copied().max().unwrap_or(0) {
        let mut members: Vec<usize> = clusters
            .iter()
            .enumerate()
            .filter_map(|(i, cluster)| (*cluster == id).then_some(i))
            .collect();
        let Some(&first) = members.first() else {
            continue;
        };
        let mut centre = vec![0.0; standardized[first].len()];
        for &index in &members {
            for (mean, value) in centre.iter_mut().zip(&standardized[index]) {
                *mean += value / members.len() as f64;
            }
        }
        members.sort_by(|a, b| {
            distance(&standardized[*a], &centre)
                .total_cmp(&distance(&standardized[*b], &centre))
                .then(a.cmp(b))
        });
        summaries.push(VoiceCluster {
            id,
            size: members.len(),
            members,
        });
    }
    summaries
}

/// One speaker's audition at one pitch, captured to be sung on a worker.
pub struct VoicePreviewJob {
    pub(crate) load: SingerVoiceLoadJob,
    pub(crate) speaker: String,
    pub(crate) pitch: u8,
}

/// A sung audition: the model's samples at its own rate.
pub struct VoicePreview {
    /// The voice that sang it, loaded, for the session to keep.
    pub loaded: SingerVoiceLoadResult,
    /// The samples, mono.
    pub samples: Vec<f32>,
    /// Their rate.
    pub sample_rate: u32,
}

impl VoicePreviewJob {
    /// Loads the voice and sings the probe's syllables at the pitch. `Ok(None)` when cancelled.
    pub fn run(self, cancelled: &AtomicBool) -> Result<Option<VoicePreview>, SessionError> {
        let Some(loaded) = self.load.run(cancelled)? else {
            return Ok(None);
        };
        let job = loaded.timbre_job(
            Some(std::slice::from_ref(&self.speaker)),
            notes_at(self.pitch).collect(),
        )?;
        let Some(mut probes) = job.sing(cancelled)? else {
            return Ok(None);
        };
        let probe = probes.pop().ok_or(auris_singer::SingError::Cancelled)?;
        Ok(Some(VoicePreview {
            samples: probe.excerpt(self.pitch).to_vec(),
            sample_rate: probe.sample_rate,
            loaded,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(speaker: &str, index: u32, features: Vec<f64>, tract_scale: f64) -> VoiceTimbreEntry {
        VoiceTimbreEntry {
            voice: PathBuf::from("/v/a.voicevox.json"),
            voice_name: "A".into(),
            speaker: speaker.into(),
            speaker_index: index,
            file_stamp: "1:2".into(),
            identity: "x".into(),
            algorithm: ALGORITHM,
            descriptors: StoredDescriptors {
                features,
                tilt_db: -9.0,
                aperiodicity: 0.05,
                tract_scale,
            },
        }
    }

    fn point(entry: VoiceTimbreEntry) -> VoicePoint {
        VoicePoint::from_entry(entry)
    }

    #[test]
    fn closing_a_voice_picker_keeps_completed_speakers_for_the_next_session() {
        use crate::prelude::{Session, SessionOptions};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice_timbres.json");
        let open = || Session::new(SessionOptions::headless().with_voice_timbres(&path)).unwrap();
        let mut session = open();
        let revision = session.revision();
        let control = VoiceMapControl::default();
        control
            .checkpoint
            .lock()
            .unwrap()
            .push(entry("Alto", 0, vec![1.0, 2.0], 0.9));
        session.cancel_voice_map_scan(&control);
        assert!(control.is_cancelled());
        session.cancel_voice_map_scan(&control);
        assert_eq!(revision, session.revision());
        drop(session);
        let restored = open();
        let speakers = restored
            .voice_timbres()
            .for_voice(Path::new("/v/a.voicevox.json"));
        assert_eq!(speakers.len(), 1);
        assert_eq!(speakers[0].speaker, "Alto");
    }

    #[test]
    fn cancellation_hands_completed_measurements_back_once() {
        let control = VoiceMapControl::default();
        control
            .checkpoint
            .lock()
            .unwrap()
            .push(entry("A", 0, vec![1.0], 1.0));
        let entries = control.cancel_and_take_measurements();
        assert!(control.is_cancelled());
        assert_eq!(entries[0].speaker, "A");
        assert!(control.cancel_and_take_measurements().is_empty());
    }

    #[test]
    fn a_strong_delivery_can_cross_singer_boundaries() {
        use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
        let mut points = Vec::new();
        for (i, (name, colour, noise)) in [
            ("A normal", 0., 0.),
            ("A soft", 0., 0.02),
            ("B normal", 1., 0.),
            ("A whisper", 0., 0.9),
            ("B whisper", 1., 0.9),
        ]
        .into_iter()
        .enumerate()
        {
            let mut row = vec![0.; probe_notes().len() * FEATURES_PER_NOTE];
            for (j, note) in row
                .as_chunks_mut::<FEATURES_PER_NOTE>()
                .0
                .iter_mut()
                .enumerate()
            {
                note[2] = colour * (j % PROBE_SYLLABLES.len()) as f64;
                note[14] = noise;
            }
            points.push(point(entry(name, i as u32, row, 1.)));
        }
        let map = VoiceMap::new(points, Vec::new(), false).unwrap();
        assert_eq!(map.nearest(0, 1)[0].0, 1);
        assert_eq!(map.nearest(3, 1)[0].0, 4);
    }

    #[test]
    fn voice_profile_separates_shared_colour_from_vowel_shape_and_delivery() {
        use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
        let width = probe_notes().len() * FEATURES_PER_NOTE;
        let mut row = vec![0.; width];
        for (i, note) in row
            .as_chunks_mut::<FEATURES_PER_NOTE>()
            .0
            .iter_mut()
            .enumerate()
        {
            let vowel = i % PROBE_SYLLABLES.len();
            note[1] = 3.;
            note[2] = if vowel == 0 { 5. } else { 0. };
            note[14] = if vowel >= 5 {
                1.
            } else if i < PROBE_SYLLABLES.len() {
                0.25
            } else {
                0.
            };
        }
        append_voice_profile(&mut row);
        let profile = &row[width..];
        assert_eq!(profile[0], 0.);
        assert_eq!(profile[1], 4.);
        assert_eq!(profile[12], -1.);
        assert!((profile[57] - 0.25).abs() < 1e-9);
        assert_eq!(profile[60], 0.);
    }

    #[test]
    fn vowel_contrasts_pool_noise_and_preserve_register_direction() {
        use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
        let mut features = vec![0.; probe_notes().len() * FEATURES_PER_NOTE];
        for (i, note) in features
            .as_chunks_mut::<FEATURES_PER_NOTE>()
            .0
            .iter_mut()
            .enumerate()
        {
            let vowel = i % PROBE_SYLLABLES.len() < 5;
            note[14] = if vowel { 0.25 } else { 1. };
            note[12] = (i / PROBE_SYLLABLES.len()) as f64;
            if i % PROBE_SYLLABLES.len() == 0 {
                note[1] = 2.;
            }
        }
        let x = vowel_contrasts(&features);
        assert!(x[0].abs() > 0.01);
        assert_eq!(x[1..5], [0.; 4]);
        assert!((x[5] - 0.25).abs() < 1e-9);
        assert!((x[6 + 12] - 2.).abs() < 1e-9);
        assert_eq!(x[6 + 14], 0.);
    }

    #[test]
    fn a_boundary_voice_can_point_to_another_family() {
        let mut map = VoiceMap::new(Vec::new(), Vec::new(), false).unwrap();
        map.standardized = vec![vec![0.], vec![1.], vec![2.1], vec![2.2]];
        map.clusters = vec![0, 0, 1, 1];
        assert_eq!(map.adjacent_group(0), None);
        assert_eq!(map.adjacent_group(1), Some(1));
        assert_eq!(map.adjacent_group(2), None);
        assert_eq!(map.adjacent_group(4), None);
        map.clusters[0] = 2;
        assert_eq!(map.adjacent_group(0), None);
    }

    #[test]
    fn a_noisy_tract_fit_does_not_outweigh_a_consistent_spectral_shift() {
        use auris_analysis::voice_timbre::FEATURES_PER_NOTE;
        let features = vec![0.; probe_notes().len() * FEATURES_PER_NOTE];
        let mut shifted = features.clone();
        for note in shifted.as_chunks_mut::<FEATURES_PER_NOTE>().0 {
            note[13] = 0.08;
        }
        for error in [-0.035_f64, 0., 0.035] {
            let points = vec![
                point(entry("query", 0, features.clone(), 1.)),
                point(entry("repeat", 1, features.clone(), error.exp())),
                point(entry("brighter", 2, shifted.clone(), 1.)),
            ];
            let map = VoiceMap::new(points, Vec::new(), false).unwrap();
            assert_eq!(map.nearest(0, 1)[0].0, 1);
        }
    }

    #[test]
    fn tract_scale_separates_voices_despite_small_probe_jitter() {
        let width = probe_notes().len() * auris_analysis::voice_timbre::FEATURES_PER_NOTE;
        let points = (0..6)
            .map(|i| {
                let mut features = vec![0.; width];
                features[0] = f64::from(i % 3) * 0.001;
                point(entry("test", i, features, if i < 3 { 0.85 } else { 1.12 }))
            })
            .collect();
        let map = VoiceMap::new(points, Vec::new(), false).unwrap();
        assert_eq!(map.cluster_summaries().len(), 2);
        assert_ne!(map.clusters()[0], map.clusters()[3]);
        assert!(map.nearest(0, 2).iter().all(|(i, _)| *i < 3));
    }

    #[test]
    fn nearest_orders_by_feature_distance_and_skips_a_mismatched_width() {
        let map = VoiceMap::new(
            vec![
                point(entry("near", 0, vec![0.0, 0.0], 1.0)),
                point(entry("query", 1, vec![0.1, 0.0], 1.0)),
                point(entry("far", 2, vec![5.0, 3.0], 1.0)),
                point(entry("other probe", 3, vec![0.0], 1.0)),
            ],
            Vec::new(),
            false,
        )
        .unwrap();
        assert_eq!(map.points().len(), 3);
        let nearest = map.nearest(1, 5);
        assert_eq!(
            nearest
                .iter()
                .map(|(i, _)| map.points()[*i].name())
                .collect::<Vec<_>>(),
            ["near", "far"]
        );
        assert_eq!(map.clusters().len(), 3);
        assert_eq!(
            map.cluster_summaries()
                .iter()
                .map(|c| c.size)
                .sum::<usize>(),
            3
        );
    }

    #[test]
    fn a_depth_target_finds_the_deep_voice() {
        let map = VoiceMap::new(
            vec![
                point(entry("light", 0, vec![0.0], 1.15)),
                point(entry("deep", 1, vec![1.0], 0.66)),
            ],
            Vec::new(),
            false,
        )
        .unwrap();
        let targets = VoiceTargets {
            depth: Some(1.0),
            ..VoiceTargets::default()
        };
        assert_eq!(map.points()[map.search(&targets)[0].0].name(), "deep");
        assert!(map.points()[1].axes.depth > 0.8);
        assert!(map.points()[0].axes.depth < -0.2);
    }

    #[test]
    fn the_book_survives_a_round_trip_and_ignores_another_probe() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("voice_timbres.json");
        let mut library = VoiceTimbreLibrary::new(Some(path.clone()));
        let mut stale = entry("old", 1, vec![1.0], 1.0);
        stale.algorithm = ALGORITHM + 1;
        library
            .keep(vec![entry("Alto", 0, vec![1.0, 2.0], 0.9), stale])
            .unwrap();
        let again = VoiceTimbreBook::load(&path);
        assert_eq!(again, library.book);
        assert_eq!(again.for_voice(Path::new("/v/a.voicevox.json")).len(), 1);
    }

    #[test]
    fn an_excerpt_spans_one_pitch_of_the_probe() {
        let probe = VoiceProbe {
            speaker_index: 0,
            speaker: "A".into(),
            identity: String::new(),
            samples: vec![0.0; 1000],
            sample_rate: 100,
            spans: vec![
                ProbeSpan {
                    pitch: 55,
                    syllable: "あ",
                    from: 0.2,
                    to: 0.8,
                },
                ProbeSpan {
                    pitch: 60,
                    syllable: "あ",
                    from: 1.0,
                    to: 1.6,
                },
                ProbeSpan {
                    pitch: 60,
                    syllable: "い",
                    from: 1.8,
                    to: 2.4,
                },
            ],
        };
        assert_eq!(probe.excerpt(60).len(), 180);
        assert!(probe.excerpt(67).is_empty());
    }
}
