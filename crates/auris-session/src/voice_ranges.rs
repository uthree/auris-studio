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
use crate::settings::{config_dir, read_config_text, write_config_bytes};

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

/// Every measured voice of this installation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VoiceRangeBook {
    entries: Vec<VoiceRangeEntry>,
}

impl VoiceRangeBook {
    /// Where the book lives by default.
    pub fn path() -> PathBuf {
        config_dir().join("voice_ranges.json")
    }

    /// Loads the book at `path`; a missing or malformed file is an empty book, for the reason
    /// a malformed preset book is.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = read_config_text(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|error| {
            log::warn!("ignoring malformed {}: {error}", path.display());
            Self::default()
        })
    }

    fn save(&self, path: &Path) -> Result<(), SessionError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SessionError::SettingsWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let text = serde_json::to_string_pretty(self).map_err(auris_io::IoError::from)?;
        write_config_bytes(path, text.as_bytes()).map_err(|source| SessionError::SettingsWrite {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reloads, edits and saves the book at `path` under a cross-process lock, so the window
    /// and an agent in another process do not each write over what the other measured.
    fn update(path: &Path, edit: impl FnOnce(&mut Self)) -> Result<Self, SessionError> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SessionError::SettingsWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| SessionError::SettingsWrite {
                path: lock_path.clone(),
                source,
            })?;
        lock.lock().map_err(|source| SessionError::SettingsWrite {
            path: lock_path,
            source,
        })?;
        let mut book = Self::load(path);
        let before = book.clone();
        edit(&mut book);
        if book != before {
            book.save(path)?;
        }
        Ok(book)
    }

    /// A book holding `entries`, as a worker receives them.
    pub fn from_entries(entries: Vec<VoiceRangeEntry>) -> Self {
        Self { entries }
    }

    /// Every entry the current probe wrote.
    pub fn entries(&self) -> impl Iterator<Item = &VoiceRangeEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.algorithm == ALGORITHM)
    }

    /// The entries for one voice file, in speaker order.
    pub fn for_voice(&self, voice: &Path) -> Vec<&VoiceRangeEntry> {
        let mut found: Vec<_> = self
            .entries()
            .filter(|entry| same_file(&entry.voice, voice))
            .collect();
        found.sort_by_key(|entry| entry.speaker_index);
        found
    }

    /// The entry for one voice and speaker; `None` names the voice's default speaker.
    pub fn get(&self, voice: &Path, speaker: Option<&str>) -> Option<&VoiceRangeEntry> {
        self.entries().find(|entry| {
            same_file(&entry.voice, voice)
                && match speaker {
                    Some(name) => entry.speaker == name,
                    None => entry.speaker_index == 0,
                }
        })
    }

    /// Keeps `entry`, replacing any earlier measurement of the same voice and speaker.
    pub fn keep(&mut self, entry: VoiceRangeEntry) {
        self.entries.retain(|kept| {
            !(same_file(&kept.voice, &entry.voice) && kept.speaker == entry.speaker)
        });
        self.entries.push(entry);
    }
}

/// Whether two entry paths name one file. Windows paths compare without case, because the
/// same voice reached through two spellings is still one voice.
fn same_file(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// The book a session reads from, and the file it keeps it in, if any.
pub(crate) struct VoiceRangeLibrary {
    path: Option<PathBuf>,
    pub(crate) book: VoiceRangeBook,
}

impl VoiceRangeLibrary {
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        let book = path
            .as_deref()
            .map(VoiceRangeBook::load)
            .unwrap_or_default();
        Self { path, book }
    }

    pub(crate) fn keep(&mut self, entries: Vec<VoiceRangeEntry>) -> Result<(), SessionError> {
        let edit = |book: &mut VoiceRangeBook| {
            for entry in entries {
                book.keep(entry);
            }
        };
        match &self.path {
            Some(path) => self.book = VoiceRangeBook::update(path, edit)?,
            None => edit(&mut self.book),
        }
        Ok(())
    }
}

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
    let phonemes = auris_vocal::kana_phonemes(vowel).unwrap_or_default();
    let ticks = |seconds: f64| tempo.seconds_to_ticks(Seconds(seconds));
    let mut spans = Vec::new();
    let mut notes = Vec::new();
    for (index, pitch) in (low..=high).enumerate() {
        let from = GAP_SECONDS + index as f64 * (NOTE_SECONDS + GAP_SECONDS);
        let to = from + NOTE_SECONDS;
        let start = ticks(from);
        let mut note = Note::new(pitch, start, Ticks(ticks(to).0 - start.0));
        note.lyric = vowel.to_string();
        note.phonemes = phonemes.clone();
        notes.push(note);
        spans.push((pitch, from, to));
    }
    let end = ticks(spans.last().map_or(0.0, |span| span.2) + GAP_SECONDS);
    let mut clip = MidiClip::new(ClipId(0), "Range probe", Ticks::ZERO, end);
    clip.notes = notes;
    let track = SingerTrack {
        instrument_id: auris_synth::Vocal::ID.to_string(),
        instrument_state: auris_core::PluginState::default(),
        clips: vec![clip],
        frame_hop: job.frame_hop,
        voice: Some(job.singer.clone()),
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
fn identity_digest(provenance: Option<&auris_core::synthesis::SynthesisProvenance>) -> String {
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
        let book = VoiceRangeBook {
            entries: vec![stale],
        };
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
