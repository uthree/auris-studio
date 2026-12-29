//! Where each installed singing voice sings, measured once and kept for every project.
//!
//! A voice is not described by its name: two VOICEVOX styles share a pitch model and so share
//! their outer edges, while two styles of one character may fray at different depths. So the
//! range is *measured*: the voice sings a held note on every semitone of
//! [`crate::lint::VOICE_RANGE`], once per [`PROBE_VOWELS`] vowel, through the same frames and
//! score a song is sung with, and [`auris_analysis::voice_range::estimate`] reads the result.
//! That module's documentation is the account of what is measured and why.
//!
//! Measuring costs a synthesis of a few minutes of audio per speaker, so it happens only when
//! asked for ([`crate::Session::measure_voice_range`], or the agent's `measure_voice_range`),
//! and its answer is kept in `voice_ranges.json` beside the other per-installation books, keyed
//! by the voice's entry path and speaker. The entry carries a digest of the synthesis identity
//! it was measured on, for whoever wants to know what sang it; looking a range up does not
//! compare it, because that would mean loading the voice. [`ALGORITHM`] names the probe that
//! wrote it: an entry from another probe is not read, because a range from a different
//! measurement is a different claim.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use auris_analysis::voice_range::{ProbeNote, VoiceRange};
use auris_core::project::{ClipId, MidiClip, Note, SingerTrack, SingerVoice};
use auris_core::theory::pitch::midi_name;
use auris_core::time::{Seconds, TempoMap, Ticks};
use auris_singer::{CurveSources, VoiceModel};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::SessionError;
use crate::speaker_book::{SpeakerBook, SpeakerEntry};

/// The probe that wrote an entry. Raise it whenever the probe or the estimate changes, so
/// ranges measured the old way are measured again rather than trusted.
pub const ALGORITHM: u32 = 1;
/// The vowels every probe note is sung on. あ and い because a decoder's fraying differs most
/// between an open and a closed vowel; ら because a consonant onset is how a lyric arrives.
pub const PROBE_VOWELS: [&str; 3] = ["あ", "い", "ら"];
/// How long each probe note is held: long enough to measure past the attack.
const NOTE_SECONDS: f64 = 0.8;
/// The silence between probe notes, so each note starts afresh rather than gliding in.
const GAP_SECONDS: f64 = 0.25;
/// Frames read per probe note: three times what a lint reads, since this is measured once.
const PROBE_FRAMES: usize = 24;
/// The most speakers one request measures: a VOICEVOX shelf can list a hundred styles.
pub const MAX_SPEAKERS: usize = 64;

/// One measured voice and speaker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRangeEntry {
    /// The voice's entry file, as `list_voices` and the track name it.
    pub voice: PathBuf,
    /// The speaker's name in the voice's own list.
    pub speaker: String,
    /// The speaker's position in that list; how a track that names no speaker finds its
    /// default.
    pub speaker_index: u32,
    /// A digest of the synthesis identity the probe was sung on.
    pub identity: String,
    /// The [`ALGORITHM`] that measured it.
    pub algorithm: u32,
    /// What was found.
    #[serde(flatten)]
    pub range: VoiceRange,
}

impl SpeakerEntry for VoiceRangeEntry {
    const FILE: &'static str = "voice_ranges.json";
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

/// Every measured singing range of this installation.
pub type VoiceRangeBook = SpeakerBook<VoiceRangeEntry>;

/// The range book a session reads from, and the file it keeps it in, if any.
pub(crate) type VoiceRangeLibrary = crate::speaker_book::SpeakerLibrary<VoiceRangeEntry>;

/// A probe captured on the session thread, to be sung and measured on a worker.
pub struct VoiceRangeJob {
    pub(crate) voice: PathBuf,
    pub(crate) model: Arc<Mutex<VoiceModel>>,
    pub(crate) singer: SingerVoice,
    pub(crate) frame_hop: f64,
    pub(crate) sources: CurveSources,
    pub(crate) sample_rate: u32,
    pub(crate) speakers: Vec<(u32, String)>,
}

/// The probe notes, as `(pitch, from, to)` in seconds, and the track that sings them.
fn probe_track(
    job: &VoiceRangeJob,
    vowel: &str,
    tempo: &TempoMap,
) -> (SingerTrack, Vec<(u8, f64, f64)>) {
    let (low, high) = crate::lint::VOICE_RANGE;
    let notes: Vec<(u8, &str)> = (low..=high).map(|pitch| (pitch, vowel)).collect();
    let (track, spans) = sung_probe(
        &job.singer,
        job.frame_hop,
        &notes,
        NOTE_SECONDS,
        GAP_SECONDS,
        tempo,
    );
    let spans = notes
        .iter()
        .zip(spans)
        .map(|(&(pitch, _), (from, to))| (pitch, from, to))
        .collect();
    (track, spans)
}

/// A singer track that sings `notes` as `(pitch, kana)`, each held `note_seconds` after a
/// silence of `gap_seconds`, and the `(from, to)` seconds each note is written at.
///
/// Every note starts from silence, so no note glides in from the one before it: a probe reads
/// each note on its own.
pub(crate) fn sung_probe(
    singer: &SingerVoice,
    frame_hop: f64,
    notes: &[(u8, &str)],
    note_seconds: f64,
    gap_seconds: f64,
    tempo: &TempoMap,
) -> (SingerTrack, Vec<(f64, f64)>) {
    let ticks = |seconds: f64| tempo.seconds_to_ticks(Seconds(seconds));
    let mut spans = Vec::new();
    let mut written = Vec::new();
    for (index, &(pitch, lyric)) in notes.iter().enumerate() {
        let from = gap_seconds + index as f64 * (note_seconds + gap_seconds);
        let to = from + note_seconds;
        let start = ticks(from);
        let mut note = Note::new(pitch, start, Ticks(ticks(to).0 - start.0));
        note.lyric = lyric.to_string();
        note.phonemes = auris_vocal::kana_phonemes(lyric).unwrap_or_default();
        written.push(note);
        spans.push((from, to));
    }
    let end = ticks(spans.last().map_or(0.0, |span| span.1) + gap_seconds);
    let mut clip = MidiClip::new(ClipId(0), "Voice probe", Ticks::ZERO, end);
    clip.notes = written;
    let track = SingerTrack {
        instrument_id: auris_synth::Vocal::ID.to_string(),
        instrument_state: auris_core::PluginState::default(),
        clips: vec![clip],
        frame_hop,
        voice: Some(singer.clone()),
        take: None,
    };
    (track, spans)
}

impl VoiceRangeJob {
    /// The voice file being measured.
    pub fn voice(&self) -> &Path {
        &self.voice
    }

    /// How many speakers the job will sing.
    pub fn speakers(&self) -> usize {
        self.speakers.len()
    }

    /// Sings the probe for every speaker and reads each one's range. Touches no document.
    ///
    /// `Ok(None)` when cancelled. One synthesis per vowel per speaker, each about fifty seconds
    /// of audio.
    pub fn run(self, cancelled: &AtomicBool) -> Result<Option<Vec<VoiceRangeEntry>>, SessionError> {
        let tempo = TempoMap::default();
        let tuning = auris_core::Tuning::default();
        let probes: Vec<_> = PROBE_VOWELS
            .iter()
            .map(|vowel| {
                let (track, spans) = probe_track(&self, vowel, &tempo);
                let frames =
                    auris_vocal::render_frames_with_sources(&track, &tempo, &tuning, self.sources);
                let (score, _) =
                    auris_vocal::frames::render_score_with_origins(&track, &tempo, &tuning);
                (frames, score, spans)
            })
            .collect();
        let rate = f64::from(self.sample_rate);
        let mut entries = Vec::with_capacity(self.speakers.len());
        for (speaker_index, speaker) in &self.speakers {
            let mut readings: Vec<ProbeNote> = Vec::new();
            let mut identity = String::new();
            for (frames, score, spans) in &probes {
                if cancelled.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let render = self
                    .model
                    .lock()
                    .map_err(|_| auris_singer::SingError::Cancelled)?
                    .sing_render_with(frames, score, *speaker_index, 0, |_, _| {
                        !cancelled.load(Ordering::Relaxed)
                    })?;
                if identity.is_empty() {
                    identity = identity_digest(render.provenance.as_deref());
                }
                for (index, &(pitch, from, to)) in spans.iter().enumerate() {
                    let at = |seconds: f64| ((seconds * rate) as usize).min(render.samples.len());
                    let reading = auris_analysis::pitch::recording_pitch_over(
                        &render.samples[at(from)..at(to)],
                        rate,
                        PROBE_FRAMES,
                    );
                    match readings.get_mut(index) {
                        Some(note) => note.readings.push(reading),
                        None => readings.push(ProbeNote {
                            pitch,
                            readings: vec![reading],
                        }),
                    }
                }
            }
            entries.push(VoiceRangeEntry {
                voice: self.voice.clone(),
                speaker: speaker.clone(),
                speaker_index: *speaker_index,
                identity,
                algorithm: ALGORITHM,
                range: auris_analysis::voice_range::estimate(&readings),
            });
        }
        Ok(Some(entries))
    }
}

/// A short digest of what sang: the backend's identity and the voice's configuration.
pub(crate) fn identity_digest(
    provenance: Option<&auris_core::synthesis::SynthesisProvenance>,
) -> String {
    let Some(provenance) = provenance else {
        return String::new();
    };
    let bytes = serde_json::to_vec(&(&provenance.identity, &provenance.configuration_sha256))
        .unwrap_or_default();
    Sha256::digest(bytes)
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// How an entry is put to a model: MIDI numbers to act on and names to read.
pub fn describe(entry: &VoiceRangeEntry) -> serde_json::Value {
    let span = |range: Option<(u8, u8)>| {
        range.map(|(low, high)| {
            serde_json::json!({"low":low,"high":high,"names":format!("{}-{}", midi_name(low.into()), midi_name(high.into()))})
        })
    };
    serde_json::json!({
        "speaker": entry.speaker,
        "usable": span(entry.range.usable),
        "comfortable": span(entry.range.comfortable),
    })
}

/// How a voice's measured range holds a melody, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RangeFit {
    /// Every note lies inside the comfortable span: sung cleanly.
    Comfortable,
    /// Every note lies inside the usable span, some outside the comfortable one: sung in
    /// tune, but rough or breathy at the edge.
    Usable,
    /// The voice has not been measured, so nothing is known either way.
    Unmeasured,
    /// Some note lies outside the usable span: not sung as written.
    Outside,
}

/// How `range` holds a melody spanning `span` (lowest and highest MIDI note, inclusive).
/// `None` is a voice not measured.
pub fn range_fit(range: Option<&VoiceRange>, span: (u8, u8)) -> RangeFit {
    let Some(range) = range else {
        return RangeFit::Unmeasured;
    };
    let holds =
        |edges: Option<(u8, u8)>| edges.is_some_and(|(low, high)| low <= span.0 && span.1 <= high);
    if holds(range.comfortable) {
        RangeFit::Comfortable
    } else if holds(range.usable) {
        RangeFit::Usable
    } else {
        RangeFit::Outside
    }
}

/// How far, in semitones, the middle of a melody lies from the middle of where a voice is
/// comfortable (its usable span when no comfortable one was found): smaller means the melody
/// sits where the voice is happiest. `None` when nothing was measured.
pub fn range_offset(range: Option<&VoiceRange>, span: (u8, u8)) -> Option<f64> {
    let (low, high) = range.and_then(|range| range.comfortable.or(range.usable))?;
    let middle = |(low, high): (u8, u8)| (f64::from(low) + f64::from(high)) / 2.0;
    Some((middle((low, high)) - middle(span)).abs())
}

/// A failure in a range scan: the voice, the speaker when only one failed, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeScanFailure {
    /// The voice's display name.
    pub voice: String,
    /// The speaker, when one speaker failed rather than the whole voice.
    pub speaker: Option<String>,
    /// What went wrong.
    pub reason: String,
}

/// One voice a range scan measures, and the speakers it measures there.
pub(crate) struct RangeScanVoice {
    pub(crate) name: String,
    pub(crate) load: crate::SingerVoiceLoadJob,
    pub(crate) speakers: Vec<String>,
}

/// Every speaker a range scan measures, captured on the session thread for a worker.
pub struct VoiceRangeScanJob {
    pub(crate) voices: Vec<RangeScanVoice>,
    pub(crate) retain_models: bool,
}

/// What a finished range scan left behind, once the session has kept it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeScanReport {
    /// How many speakers were measured and kept.
    pub measured: usize,
    /// The speakers that could not be measured.
    pub failures: Vec<RangeScanFailure>,
    /// Whether the scan was cancelled before it measured everyone.
    pub cancelled: bool,
    /// Why the measurements could not be written down, if they could not; those speakers are
    /// measured again next time.
    pub unsaved: Option<String>,
}

/// What a range scan hands back to the session.
pub struct VoiceRangeScanResult {
    pub(crate) entries: Vec<VoiceRangeEntry>,
    pub(crate) loaded: Vec<crate::SingerVoiceLoadResult>,
    /// The speakers that could not be measured.
    pub failures: Vec<RangeScanFailure>,
    /// Whether the scan stopped because it was cancelled.
    pub cancelled: bool,
}

impl VoiceRangeScanResult {
    /// How many speakers were measured.
    pub fn measured(&self) -> usize {
        self.entries.len()
    }
}

impl VoiceRangeScanJob {
    /// How many speakers the scan will measure.
    pub fn speakers(&self) -> usize {
        self.voices.iter().map(|voice| voice.speakers.len()).sum()
    }

    /// Loads each voice and measures its speakers one at a time, so progress and
    /// cancellation move speaker by speaker. Touches no document. What was measured before a
    /// cancellation is kept.
    pub fn run(self, control: &crate::voice_timbres::VoiceMapControl) -> VoiceRangeScanResult {
        control.found(self.speakers());
        let cancelled = control.cancelled();
        let mut result = VoiceRangeScanResult {
            entries: Vec::new(),
            loaded: Vec::new(),
            failures: Vec::new(),
            cancelled: false,
        };
        for voice in self.voices {
            if cancelled.load(Ordering::Relaxed) {
                result.cancelled = true;
                break;
            }
            let count = voice.speakers.len();
            let loaded = match voice.load.run(cancelled) {
                Ok(Some(loaded)) => loaded,
                Ok(None) => {
                    result.cancelled = true;
                    break;
                }
                Err(error) if error.is_cancellation() => {
                    result.cancelled = true;
                    break;
                }
                Err(error) => {
                    result.failures.push(RangeScanFailure {
                        voice: voice.name,
                        speaker: None,
                        reason: error.to_string(),
                    });
                    (0..count).for_each(|_| control.finished());
                    continue;
                }
            };
            for speaker in voice.speakers {
                if cancelled.load(Ordering::Relaxed) {
                    result.cancelled = true;
                    break;
                }
                control.sang();
                let measured = loaded
                    .range_job(Some(std::slice::from_ref(&speaker)))
                    .and_then(|job| job.run(cancelled));
                control.finished();
                match measured {
                    Ok(Some(entries)) => result.entries.extend(entries),
                    Ok(None) => {
                        result.cancelled = true;
                        break;
                    }
                    Err(error) if error.is_cancellation() => {
                        result.cancelled = true;
                        break;
                    }
                    Err(error) => result.failures.push(RangeScanFailure {
                        voice: voice.name.clone(),
                        speaker: Some(speaker),
                        reason: error.to_string(),
                    }),
                }
            }
            if self.retain_models {
                result.loaded.push(loaded);
            }
            if result.cancelled {
                break;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(voice: &str, speaker: &str, index: u32, usable: (u8, u8)) -> VoiceRangeEntry {
        VoiceRangeEntry {
            voice: PathBuf::from(voice),
            speaker: speaker.into(),
            speaker_index: index,
            identity: "x".into(),
            algorithm: ALGORITHM,
            range: VoiceRange {
                usable: Some(usable),
                comfortable: Some(usable),
            },
        }
    }

    #[test]
    fn cancelled_range_scan_keeps_completed_speakers_without_editing_the_project() {
        use crate::prelude::{Session, SessionOptions};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice_ranges.json");
        let open = || Session::new(SessionOptions::headless().with_voice_ranges(&path)).unwrap();
        let mut session = open();
        let revision = session.revision();
        let voice = "/v/a.voicevox.json";
        let report = session.finish_voice_range_scan(VoiceRangeScanResult {
            entries: vec![entry(voice, "Alto", 0, (52, 79))],
            loaded: vec![],
            failures: vec![],
            cancelled: true,
        });
        assert!(report.cancelled && report.unsaved.is_none() && report.failures.is_empty());
        assert_eq!(report.measured, 1);
        assert_eq!(session.revision(), revision);
        drop(session);
        let reopened = open();
        let saved = reopened
            .voice_ranges()
            .get(Path::new(voice), Some("Alto"))
            .unwrap();
        assert_eq!(saved.range.usable, Some((52, 79)));
        assert!(
            reopened
                .voice_ranges()
                .get(Path::new(voice), Some("Bass"))
                .is_none()
        );
    }

    #[test]
    fn a_new_measurement_replaces_the_old_and_the_default_speaker_is_the_first() {
        let mut book = VoiceRangeBook::default();
        book.keep(entry("/v/a.voicevox.json", "Alto", 0, (52, 79)));
        book.keep(entry("/v/a.voicevox.json", "Bass", 1, (45, 70)));
        book.keep(entry("/v/a.voicevox.json", "Alto", 0, (53, 78)));
        let voice = Path::new("/v/a.voicevox.json");
        assert_eq!(book.for_voice(voice).len(), 2);
        assert_eq!(book.get(voice, None).unwrap().range.usable, Some((53, 78)));
        assert_eq!(
            book.get(voice, Some("Bass")).unwrap().range.usable,
            Some((45, 70))
        );
        assert!(book.get(Path::new("/v/b.voicevox.json"), None).is_none());
    }

    #[test]
    fn an_entry_from_another_probe_is_not_read() {
        let mut stale = entry("/v/a.voicevox.json", "Alto", 0, (52, 79));
        stale.algorithm = ALGORITHM + 1;
        let book = VoiceRangeBook::from_entries(vec![stale]);
        assert!(book.get(Path::new("/v/a.voicevox.json"), None).is_none());
    }

    #[test]
    fn the_book_survives_a_round_trip_through_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("voice_ranges.json");
        let mut library = VoiceRangeLibrary::new(Some(path.clone()));
        library
            .keep(vec![entry("/v/a.voicevox.json", "Alto", 0, (52, 79))])
            .unwrap();
        let again = VoiceRangeBook::load(&path);
        assert_eq!(again, library.book);
        let described = describe(library.book.for_voice(Path::new("/v/a.voicevox.json"))[0]);
        assert_eq!(described["usable"]["names"], "E3-G5");
    }
}
