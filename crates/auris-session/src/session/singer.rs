//! What a singer track can be asked to do.
//!
//! Adding one, putting words on its notes, correcting the phonemes a word became, and writing
//! the frames its voice model is fed. The order of operations inside each command follows the
//! rule the other command files follow — everything that can refuse does so *before* anything
//! is recorded, so a failed command costs no undo step — and the one piece of machinery of its
//! own here is the dictionary: loaded once when the settings name a folder, owned by the
//! session, and consulted only for text the built-in kana table cannot read.

use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use auris_core::project::BEND_LIMIT;
use auris_core::time::TempoMap;
use auris_core::{
    AssetPath, AudioBuffer, ClipId, Fall, Scoop, SingerTake, SingerTrack, SingerVoice, TrackId,
    Vibrato,
};
use auris_singer::{BackendKind, VoiceCapabilities, VoiceInfo, VoiceModel};
use auris_vocal::{
    CurveSources, JapaneseDictionary, SingerFrames, SingerScore, lyric_phonemes, phoneme_moras,
    render_score, spoken_kana_lyric,
};

use crate::error::SessionError;
use crate::history::Edit;
use crate::voice_setup::{
    VoicevoxConnection, VoicevoxSpeakerChoice, append_voicevox_speaker, read_voicevox_connection,
};

use super::{Session, lyric_slots};

/// The shortest rest that sings a grouped っ: a thirty-second note.
///
/// The closure is silence before the next consonant, and anything shorter is heard as no
/// closure at all — まって sung まて.
pub(super) const SOKUON_REST: auris_core::time::Ticks =
    auris_core::time::Ticks(auris_core::time::TICKS_PER_QUARTER / 8);

/// Default rest duration carved out when converting or shortening a sokuon closure: a sixteenth.
const DEFAULT_SOKUON_REST: auris_core::time::Ticks =
    auris_core::time::Ticks(auris_core::time::TICKS_PER_QUARTER / 4);

/// Longest rest kept verbatim when deleting a standalone っ note before extending the prior note:
/// an eighth note. Longer gaps (such as a quarter-note っ) break the word apart, so the preceding
/// vowel extends and leaves [`DEFAULT_SOKUON_REST`] as the closure.
const MAX_SOKUON_REST: auris_core::time::Ticks =
    auris_core::time::Ticks(auris_core::time::TICKS_PER_QUARTER / 2);

/// Result of [`Session::write_lyrics_with_sokuon_rests`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SokuonLyricWrite {
    /// Number of surviving notes that received lyrics.
    pub filled: usize,
    /// Updated zero-based storage indices of those filled notes, in timeline order.
    pub filled_indices: Vec<usize>,
    /// Number of sokuon (`っ`/`ッ`) closures expressed as score rests (deleted notes or carved gaps).
    pub sokuon_rests: usize,
}

/// Computes the trimmed length of a note ending in `っ` so a crisp rest precedes `next_start`.
fn carved_sokuon_length(
    start: auris_core::time::Ticks,
    length: auris_core::time::Ticks,
    next_start: auris_core::time::Ticks,
) -> Option<auris_core::time::Ticks> {
    let desired = auris_core::time::Ticks(
        (length.raw() / 4).clamp(SOKUON_REST.raw(), DEFAULT_SOKUON_REST.raw()),
    );
    let candidate = next_start - desired;
    if candidate >= start + SOKUON_REST {
        return Some(candidate - start);
    }
    let minimal = next_start - SOKUON_REST;
    if minimal >= start + SOKUON_REST {
        return Some(minimal - start);
    }
    None
}

/// How long an auditioned note is held, in seconds.
///
/// Long enough to hear the syllable open and settle, short enough that a drag across the
/// keyboard answers as it moves. Fixed rather than the note's own length so a preview is one
/// render whatever is grabbed, and so a cache keyed on pitch and phonemes actually hits.
pub const PREVIEW_NOTE_SECONDS: f64 = 0.5;

/// Silence appended after the held note, where the voice lets go of the syllable.
const PREVIEW_TAIL_SECONDS: f64 = 0.3;

/// Largest singer-frame JSON source accepted by [`Session::read_singer_frames`].
pub const MAX_SINGER_FRAMES_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Largest decoded feature timeline accepted from an external singer-frame file.
///
/// This is six hours at the ordinary 100 Hz hop, while still bounding the three parallel arrays
/// before they reach inference.
pub const MAX_SINGER_FRAMES: usize = 2_160_000;

/// Largest external phoneme inventory accepted in one singer-frame file.
pub const MAX_SINGER_FRAME_INVENTORY: usize = 4_096;

/// Largest UTF-8 byte length accepted for one external phoneme token.
pub const MAX_SINGER_FRAME_TOKEN_BYTES: usize = 256;

/// A singer's saved identity and any already-loaded metadata, safe to read while rendering.
#[derive(Clone, Debug)]
pub struct SingerVoiceInfo {
    /// The voice's display name saved in the track.
    pub name: String,
    /// The entry file resolved against the project folder.
    pub path: PathBuf,
    /// The synthesis backend selected by that file.
    pub backend: BackendKind,
    /// Available speakers in model order; empty until the voice has been loaded.
    pub speakers: Vec<String>,
    /// The selected speaker, or the default speaker when its name is already known.
    pub speaker: Option<String>,
    /// Corrections this backend consumes during synthesis.
    pub capabilities: VoiceCapabilities,
}

/// A singer-frame export snapshot that can be rendered and written away from the session thread.
pub struct SingerFramesExportJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    singer: SingerTrack,
    tempo_map: TempoMap,
    tuning: auris_core::Tuning,
    sources: CurveSources,
}

/// A completed singer-frame export waiting for its short session-thread acknowledgement.
pub struct SingerFramesExportResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    path: PathBuf,
    frames: usize,
    staged: auris_io::StagedFile,
}

/// A cold singer voice load captured for execution away from the session thread.
pub struct SingerVoiceLoadJob {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    generation: Option<u64>,
    path: PathBuf,
    acceleration: auris_singer::Acceleration,
    access: VoicePathAccess,
    cached: Option<LoadedVoice>,
}

/// A loaded singer voice awaiting a stale-resistant cache handoff.
pub struct SingerVoiceLoadResult {
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    generation: Option<u64>,
    path: PathBuf,
    acceleration: auris_singer::Acceleration,
    access: VoicePathAccess,
    loaded: LoadedVoice,
}

/// A singer-take landing captured before inference for worker-side encoding and read-back.
pub struct SingerLandingJob {
    input_sha256: String,
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    folder: PathBuf,
    project_rate: f64,
    track: TrackId,
    track_name: String,
    fingerprint: u64,
    seed: u64,
    sample_rate: u32,
    frame_hop: f64,
    frame_count: usize,
}

/// A staged singer WAV and decoded buffer awaiting a short stale-checked document edit.
pub struct SingerLandingResult {
    provenance: Box<auris_core::synthesis::SynthesisProvenance>,
    owner: Arc<auris_core::PluginRegistry>,
    revision: u64,
    folder: PathBuf,
    track: TrackId,
    fingerprint: u64,
    seed: u64,
    backend_pitch: Option<auris_core::SingerPitch>,
    file_name: String,
    inside: PathBuf,
    byte_size: u64,
    buffer: AudioBuffer,
    staged: auris_io::StagedAudioExport,
}

/// Inference stays behind a mutex; immutable metadata is copied once before sharing the model.
#[derive(Clone)]
pub(super) struct LoadedVoice {
    catalog_version: Option<String>,
    stamp: Option<VoiceStamp>,
    info: Arc<VoiceInfo>,
    backend: BackendKind,
    capabilities: VoiceCapabilities,
    automatic_access_safe: bool,
    model: Arc<Mutex<VoiceModel>>,
}

/// The narrowest a phoneme may be pinned, in seconds.
///
/// One frame at the default hop: any narrower and the pin rounds to no frames at all, which
/// reads as the drag refusing to work.
pub const MIN_PHONEME_SECONDS: f64 = 0.01;

/// Whether resolving a saved voice path follows a fresh user action.
#[derive(Copy, Clone)]
enum VoicePathAccess {
    /// A command the user explicitly asked to perform may open the selected external path.
    Explicit,
    /// Background work must not contact a server merely because a document named it.
    Automatic,
}

fn voice_entry_for_access<'a>(
    file: &'a Path,
    access: VoicePathAccess,
) -> Result<Cow<'a, Path>, SessionError> {
    match access {
        VoicePathAccess::Explicit => Ok(Cow::Borrowed(file)),
        VoicePathAccess::Automatic => {
            auris_singer::validate_automatic_voice_entry(file).map(Cow::Owned)
        }
    }
    .map_err(SessionError::from)
}

/// A compiled dictionary prepared away from the editor thread.
pub struct PreparedDictionary(Option<JapaneseDictionary>);

impl PreparedDictionary {
    /// Read the selected directory or prepare the kana-only fallback.
    pub fn load(folder: Option<&Path>) -> Result<Self, SessionError> {
        let dictionary = folder.map(JapaneseDictionary::load).transpose()?;
        if let Some(loaded) = &dictionary {
            loaded.phonemes("歌")?;
        }
        Ok(Self(dictionary))
    }
}

impl Session {
    /// Replace the dictionary without doing file I/O or modifying saved lyrics.
    pub fn apply_prepared_dictionary(&mut self, prepared: PreparedDictionary) {
        self.japanese = prepared.0;
    }

    /// Reads model-specific capabilities from the immutable cache, with cold format defaults.
    fn capabilities_for_singer(&self, singer: &auris_core::SingerTrack) -> VoiceCapabilities {
        let Some(voice) = &singer.voice else {
            return VoiceCapabilities::default();
        };
        voice
            .path
            .resolve(self.project_folder())
            .and_then(|path| self.voices.get(&path))
            .map_or_else(
                || {
                    BackendKind::from_path(voice.path.as_stored())
                        .map(BackendKind::capabilities)
                        .unwrap_or_default()
                },
                |loaded| loaded.capabilities,
            )
    }

    /// Previews, exported curves and take fingerprints all use the same source selection.
    fn render_singer_frames(&self, singer: &auris_core::SingerTrack) -> SingerFrames {
        auris_vocal::render_frames_with_sources(
            singer,
            &self.project.tempo_map,
            &self.project.tuning,
            self.capabilities_for_singer(singer).curves,
        )
    }

    /// Appends a singer track, previewing through the built-in vocal instrument.
    pub fn add_singer_track(&mut self, name: impl Into<String>) -> TrackId {
        self.record(Edit::AddSingerTrack);
        let id = self.project.add_singer_track(name, auris_synth::Vocal::ID);
        self.invalidate_graph();
        id
    }

    /// Points the Japanese text frontend at a compiled dictionary folder, or lets it go.
    ///
    /// Not an edit: which machine has a dictionary is a fact about the machine, exactly like
    /// which folders hold its plugins, and an Undo that unloaded one would be a surprise. The
    /// folder is opened here rather than at first use so a wrong path fails at the settings
    /// screen that names it, not under a lyric someone typed an hour later.
    ///
    /// `None` does not mean *no dictionary* on a build that ships one: clearing the setting
    /// returns to the shipped dictionary, because the setting is an *override* — the way to
    /// swap in a folder of one's own — and taking the override off should restore the
    /// default, not silence the kanji.
    pub fn set_japanese_dictionary(&mut self, folder: Option<&Path>) -> Result<(), SessionError> {
        self.japanese = match folder {
            Some(folder) => Some(JapaneseDictionary::load(folder)?),
            None => None,
        };
        if folder.is_none() {
            self.install_shipped_dictionary();
        }
        Ok(())
    }

    /// Loads the Japanese dictionary the build ships with, where one is installed.
    ///
    /// A failure is logged rather than fatal: a session without the shipped dictionary is
    /// still a session — kana lyrics sing through the built-in table — and a *named* folder
    /// that fails gets its visible error at the settings screen instead, through
    /// [`Self::set_japanese_dictionary`].
    pub(super) fn install_shipped_dictionary(&mut self) {
        if !self.shipped_dictionary || self.japanese.is_some() {
            return;
        }
        if let Some(folder) = crate::library::installed_dictionary() {
            match JapaneseDictionary::load(&folder) {
                Ok(dictionary) => self.japanese = Some(dictionary),
                Err(error) => log::warn!("the shipped dictionary did not load: {error}"),
            }
        } else {
            // `debug`, not `warn`: a missing dictionary is not a problem until something asks
            // for a reading it cannot give, and at that moment `lyric_phonemes` returns
            // `VocalError::NeedsDictionary` naming the text it could not read — which is the
            // report a person can act on, where they can act on it. As a warning this fired on
            // every start-up and on `auris new`, three lines about a feature the user may never
            // touch, and it was the first thing the command line printed.
            log::debug!(
                "no Japanese dictionary is installed; kanji lyrics will ask for one. Searched: {:?}",
                crate::library::dictionary_roots()
            );
        }
    }

    /// The dictionary folder currently loaded, if one is.
    pub fn japanese_dictionary(&self) -> Option<&Path> {
        self.japanese.as_ref().map(JapaneseDictionary::path)
    }

    /// The note sung after `index`, in the order the words go by: start, then pitch.
    ///
    /// What Return advances along, so a verse can be typed word after word without touching
    /// the mouse. Indices break ties so two notes struck together are each visited once.
    pub fn next_sung_note(&self, clip: ClipId, index: usize) -> Option<usize> {
        let notes = &self.midi_clip(clip)?.notes;
        let current = notes.get(index)?;
        let key = (current.start, current.pitch, index);
        notes
            .iter()
            .enumerate()
            .filter(|(at, note)| (note.start, note.pitch, *at) > key)
            .min_by_key(|(at, note)| (note.start, note.pitch, *at))
            .map(|(at, _)| at)
    }

    /// Writes one note's lyric, and the phonemes it will be sung as.
    ///
    /// Both fields in one command, because that is what typing a word *means*: the phonemes are
    /// derived on the spot — kana through the built-in table, anything else through the
    /// dictionary — and a text that cannot be read fails the whole command, leaving the note
    /// exactly as it was. An empty lyric clears both, which is how a word is taken off a note.
    /// A lone `+` continues the written word and keeps this note's stored pronunciation.
    /// Like any lyric assignment it clears duration pins.
    pub fn set_note_lyric(
        &mut self,
        clip: ClipId,
        index: usize,
        lyric: &str,
    ) -> Result<(), SessionError> {
        self.require_note(clip, index)?;
        let phonemes = (!super::lyric_lines::continues_word(lyric))
            .then(|| lyric_phonemes(lyric, self.japanese.as_ref()))
            .transpose()?;
        self.record(Edit::SetLyric);
        if let Some(note) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(index))
        {
            note.lyric = lyric.trim().to_string();
            if let Some(phonemes) = phonemes {
                note.phonemes = phonemes;
            }
            // A pin belongs to the phoneme it was placed on; the new word has new ones.
            note.phoneme_seconds.clear();
        }
        Ok(())
    }

    /// Overwrites one note's phonemes, leaving its lyric as written.
    ///
    /// The escape hatch the stored-phonemes design exists for: a reading the table or the
    /// dictionary got wrong, or a language neither knows, corrected symbol by symbol. Empty
    /// tokens are dropped rather than stored — a phoneme with no symbol is nothing to sing.
    /// A voice must support manual phoneme corrections; otherwise the edit is refused.
    pub fn set_note_phonemes(
        &mut self,
        clip: ClipId,
        index: usize,
        phonemes: Vec<String>,
    ) -> Result<(), SessionError> {
        self.require_note(clip, index)?;
        self.require_phoneme_support(clip, false)?;
        self.record(Edit::SetPhonemes);
        if let Some(note) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(index))
        {
            note.phonemes = phonemes
                .into_iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            // A pin belongs to the phoneme it was placed on, and those were just rewritten.
            note.phoneme_seconds.clear();
        }
        Ok(())
    }

    /// Lays a phrase across a run of notes, one mora to each, and says how many it filled.
    ///
    /// The notes are taken in timeline order whatever order the indices arrive in, because the
    /// phrase has one. Kana is split by the table, so each note gets its own mora as its lyric —
    /// こんにちは across five notes reads こ ん に ち は. Text the table cannot read goes
    /// through the dictionary as a whole (a word's reading depends on all of it), the phonemes
    /// are split at each syllabic, and every note is labelled with the kana of the mora it
    /// sings — one note, one mora, whatever the phrase was written in. Notes past the end of the phrase are left alone —
    /// filling a verse one line at a time is the ordinary use, and a line that cleared the rest
    /// of the verse would make it the only one.
    pub fn write_lyrics(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        text: &str,
    ) -> Result<usize, SessionError> {
        self.write_lyrics_with_reading(clip, indices, text, None)
    }

    /// Write original lyrics with an optional independent kana pronunciation.
    ///
    /// An explicit reading works without a dictionary. Each note carries the kana of the mora
    /// it sings, read from the reading; the written text — kanji, punctuation and all — is kept
    /// on the song's lyric lines, not on the notes. Invalid readings and insufficient slots fail before recording an edit.
    pub fn write_lyrics_with_reading(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        text: &str,
        reading: Option<&str>,
    ) -> Result<usize, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        // Timeline order, dropping indices that name no note — the same forgiveness every
        // other many-note command extends to a stale selection.
        let mut order: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| *index < target.notes.len())
            .collect();
        order.sort_by_key(|index| (target.notes[*index].start, *index));
        order.dedup();

        // Each note's new words, worked out in full before anything is recorded. The moras come
        // with their phonemes attached — asking `kana_phonemes` of each mora on its own would
        // lose ー its vowel, which only the mora before it knows.
        let mut portions = self.lyric_portions(text, reading)?;
        // Kana as typed keeps its script: サクラ labels its notes サ・ク・ラ, not さ・く・ら.
        let spelt = reading.unwrap_or(text);
        if !spelt.contains(lyric_slots::NOTE_SEPARATOR) {
            let spelt: Vec<char> = spelt.chars().filter(|c| !c.is_whitespace()).collect();
            // The table folds what it reads onto hiragana, so each mora's spelling is cut back
            // out of the text as typed, character for character.
            let folded = auris_vocal::split_kana_lyric(&spelt.iter().collect::<String>());
            if let Some(folded) = folded
                && folded.len() == portions.len()
                && folded.iter().map(|(m, _)| m.chars().count()).sum::<usize>() == spelt.len()
            {
                let mut at = 0;
                for ((label, _), (mora, _)) in portions.iter_mut().zip(folded) {
                    let width = mora.chars().count();
                    *label = spelt[at..at + width].iter().collect();
                    at += width;
                }
            }
        }

        if portions.len() > order.len() {
            return Err(SessionError::InvalidNotes(format!(
                "Lyrics require {} note slots, but only {} are available; add notes or shorten the lyrics explicitly",
                portions.len(),
                order.len()
            )));
        }
        let filled = portions.len();
        if filled == 0 {
            return Ok(0);
        }
        // A grouped っ is the rest after its note, so that rest has to be there.
        if let Some(reading) = reading.filter(|r| r.contains(lyric_slots::NOTE_SEPARATOR)) {
            let groups =
                lyric_slots::read_note_groups(text, reading.trim(), self.japanese.as_ref())
                    .map_err(SessionError::InvalidNotes)?;
            let Some((_, target)) = self.project.midi_clip(clip) else {
                return Err(SessionError::UnknownClip(clip.0));
            };
            for (group, &index) in groups.iter().zip(&order) {
                if !group.rest_after {
                    continue;
                }
                let note = &target.notes[index];
                let end = note.start + note.length;
                let next = target
                    .notes
                    .iter()
                    .map(|other| other.start)
                    .filter(|start| *start > note.start)
                    .min();
                if let Some(next) = next
                    && next < end + SOKUON_REST
                {
                    return Err(SessionError::InvalidNotes(format!(
                        "\"{}\" ends in っ, which is sung as a rest, but the next note starts at tick {} and note {index} ends at tick {}; shorten note {index} or move the next note so that at least {} ticks of rest follow it",
                        group.text,
                        next.raw(),
                        end.raw(),
                        SOKUON_REST.raw()
                    )));
                }
            }
        }
        self.record(Edit::WriteLyrics);
        if let Some(target) = self.project.midi_clip_mut(clip) {
            for (index, (lyric, phonemes)) in order.into_iter().zip(portions) {
                if let Some(note) = target.notes.get_mut(index) {
                    note.lyric = lyric;
                    note.phonemes = phonemes;
                    // A pin belongs to the phoneme it was placed on; the phrase brought new
                    // ones.
                    note.phoneme_seconds.clear();
                }
            }
        }
        Ok(filled)
    }

    /// Writes lyrics while ensuring Japanese sokuon (`っ`/`ッ`) are represented as score rests
    /// rather than standalone voiceless notes.
    ///
    /// - With a `|`-grouped reading, any note ending in `っ` that touches the next note is
    ///   automatically trimmed at its end to open a 32nd–16th rest.
    /// - Without `|`, any non-initial standalone `っ` (`["ʔ"]`) is converted into a rest: if a
    ///   note slot fell on `っ`, that note is removed from the score (clamping overly long gaps to
    ///   a 16th rest by extending the prior note) and the `っ` label joins the preceding note; if
    ///   the melody already omitted a slot for `っ`, the sokuon folds onto the preceding note with
    ///   a carved rest when needed.
    pub fn write_lyrics_with_sokuon_rests(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        text: &str,
        reading: Option<&str>,
    ) -> Result<SokuonLyricWrite, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let mut order: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| *index < target.notes.len())
            .collect();
        order.sort_by_key(|index| (target.notes[*index].start, *index));
        order.dedup();

        // Grouped reading (`|`): auto-carve a sokuon rest whenever a grouped っ touches the next note.
        if let Some(grouped) = reading.filter(|r| r.contains(lyric_slots::NOTE_SEPARATOR)) {
            let groups =
                lyric_slots::read_note_groups(text, grouped.trim(), self.japanese.as_ref())
                    .map_err(SessionError::InvalidNotes)?;
            if groups.len() > order.len() {
                return Err(SessionError::InvalidNotes(format!(
                    "Lyrics require {} note slots, but only {} are available; add notes or shorten the lyrics explicitly",
                    groups.len(),
                    order.len()
                )));
            }
            if groups.is_empty() {
                return Ok(SokuonLyricWrite {
                    filled: 0,
                    filled_indices: Vec::new(),
                    sokuon_rests: 0,
                });
            }
            let Some((_, target)) = self.project.midi_clip(clip) else {
                return Err(SessionError::UnknownClip(clip.0));
            };
            let mut trims: Vec<(usize, auris_core::time::Ticks)> = Vec::new();
            let mut sokuon_rests = 0usize;
            for (group, &index) in groups.iter().zip(&order) {
                if !group.rest_after {
                    continue;
                }
                let note = &target.notes[index];
                let end = note.start + note.length;
                let next = target
                    .notes
                    .iter()
                    .map(|other| other.start)
                    .filter(|start| *start > note.start)
                    .min();
                if let Some(next) = next
                    && next < end + SOKUON_REST
                {
                    let new_len = carved_sokuon_length(note.start, note.length, next).ok_or_else(
                        || {
                            SessionError::InvalidNotes(format!(
                                "\"{}\" ends in っ, which needs at least {} ticks of rest before the next note at tick {}, but note {index} is too short to trim",
                                group.text,
                                SOKUON_REST.raw(),
                                next.raw()
                            ))
                        },
                    )?;
                    trims.push((index, new_len));
                    sokuon_rests += 1;
                }
            }
            self.record(Edit::WriteLyrics);
            if let Some(target) = self.project.midi_clip_mut(clip) {
                for (index, length) in trims {
                    if let Some(note) = target.notes.get_mut(index) {
                        note.length = length;
                    }
                }
                for (&index, group) in order.iter().zip(groups.iter()) {
                    if let Some(note) = target.notes.get_mut(index) {
                        note.lyric = group.text.clone();
                        note.phonemes = group.phonemes.clone();
                        note.phoneme_seconds.clear();
                    }
                }
            }
            let filled = groups.len();
            return Ok(SokuonLyricWrite {
                filled,
                filled_indices: order[..filled].to_vec(),
                sokuon_rests,
            });
        }

        // Ungrouped reading (or plain text): resolve moras and restore typed kana script.
        let mut portions = self.lyric_portions(text, reading)?;
        let spelt = reading.unwrap_or(text);
        let spelt_chars: Vec<char> = spelt.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(folded) = auris_vocal::split_kana_lyric(&spelt_chars.iter().collect::<String>())
            && folded.len() == portions.len()
            && folded.iter().map(|(m, _)| m.chars().count()).sum::<usize>() == spelt_chars.len()
        {
            let mut at = 0;
            for ((label, _), (mora, _)) in portions.iter_mut().zip(folded) {
                let width = mora.chars().count();
                *label = spelt_chars[at..at + width].iter().collect();
                at += width;
            }
        }

        let is_non_initial_sokuon = |at: usize, phonemes: &[String]| at > 0 && phonemes == ["ʔ"];
        let has_sokuon = portions
            .iter()
            .enumerate()
            .any(|(at, (_, ph))| is_non_initial_sokuon(at, ph));
        if !has_sokuon {
            let filled = self.write_lyrics_with_reading(clip, &order, text, reading)?;
            return Ok(SokuonLyricWrite {
                filled,
                filled_indices: order[..filled].to_vec(),
                sokuon_rests: 0,
            });
        }

        // Folded representation: every non-initial っ joins the preceding note as a rest.
        let mut folded_groups: Vec<(String, Vec<String>, bool)> = Vec::new();
        for (at, (label, phonemes)) in portions.iter().enumerate() {
            if is_non_initial_sokuon(at, phonemes)
                && let Some(prev) = folded_groups.last_mut()
            {
                let mark = if label.contains('ッ') { "ッ" } else { "っ" };
                prev.0.push_str(mark);
                prev.2 = true;
            } else {
                folded_groups.push((label.clone(), phonemes.clone(), false));
            }
        }

        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };

        // Case A: the score has enough notes for every mora (a note slot landed on っ) -> remove
        // each standalone っ note so it becomes a genuine rest on the score.
        if portions.len() <= order.len() {
            let mut assignments: Vec<(usize, String, Vec<String>)> = Vec::new();
            let mut length_updates: Vec<(usize, auris_core::time::Ticks)> = Vec::new();
            let mut removals: Vec<usize> = Vec::new();
            let mut sokuon_rests = 0usize;

            for (at, (label, phonemes)) in portions.iter().enumerate() {
                let index = order[at];
                if is_non_initial_sokuon(at, phonemes)
                    && let Some((prev_idx, prev_lyric, _)) = assignments.last_mut()
                {
                    let mark = if label.contains('ッ') { "ッ" } else { "っ" };
                    prev_lyric.push_str(mark);
                    removals.push(index);
                    sokuon_rests += 1;

                    let prev_note = &target.notes[*prev_idx];
                    let prev_end = prev_note.start + prev_note.length;
                    let sokuon_note = &target.notes[index];
                    let next_start = target
                        .notes
                        .iter()
                        .enumerate()
                        .filter(|(i, other)| *i != index && other.start > prev_note.start)
                        .map(|(_, other)| other.start)
                        .min();
                    if let Some(next_start) = next_start {
                        let gap = next_start - prev_end;
                        if gap > MAX_SOKUON_REST && sokuon_note.start <= prev_end + SOKUON_REST {
                            // An overly long note (e.g. a quarter note) landed on っ; extend the
                            // preceding vowel and keep a crisp 16th rest as the closure.
                            let extended = (next_start - DEFAULT_SOKUON_REST) - prev_note.start;
                            if extended >= SOKUON_REST {
                                length_updates.push((*prev_idx, extended));
                            }
                        } else if gap < SOKUON_REST
                            && let Some(trimmed) =
                                carved_sokuon_length(prev_note.start, prev_note.length, next_start)
                        {
                            length_updates.push((*prev_idx, trimmed));
                        }
                    }
                } else {
                    assignments.push((index, label.clone(), phonemes.clone()));
                }
            }

            self.record(Edit::WriteLyrics);
            if let Some(target) = self.project.midi_clip_mut(clip) {
                for (index, lyric, phonemes) in &assignments {
                    if let Some(note) = target.notes.get_mut(*index) {
                        note.lyric = lyric.clone();
                        note.phonemes = phonemes.clone();
                        note.phoneme_seconds.clear();
                    }
                }
                for (index, length) in length_updates {
                    if let Some(note) = target.notes.get_mut(index) {
                        note.length = length;
                    }
                }
                removals.sort_unstable();
                removals.dedup();
                for &remove_idx in removals.iter().rev() {
                    if remove_idx < target.notes.len() {
                        target.notes.remove(remove_idx);
                    }
                }
            }
            let filled_indices: Vec<usize> = assignments
                .iter()
                .map(|(old_idx, _, _)| {
                    let removed_before = removals.iter().filter(|&&r| r < *old_idx).count();
                    *old_idx - removed_before
                })
                .collect();
            return Ok(SokuonLyricWrite {
                filled: filled_indices.len(),
                filled_indices,
                sokuon_rests,
            });
        }

        // Case B: the melody already omitted note slots for っ (e.g. "ずっと" on 2 notes) -> fold
        // っ onto the preceding note and carve a rest if the notes touch.
        if folded_groups.len() <= order.len() {
            let mut trims: Vec<(usize, auris_core::time::Ticks)> = Vec::new();
            let mut sokuon_rests = 0usize;
            for ((label, _, rest_after), &index) in folded_groups.iter().zip(&order) {
                if !*rest_after {
                    continue;
                }
                let note = &target.notes[index];
                let end = note.start + note.length;
                let next = target
                    .notes
                    .iter()
                    .map(|other| other.start)
                    .filter(|start| *start > note.start)
                    .min();
                if let Some(next) = next
                    && next < end + SOKUON_REST
                {
                    let new_len = carved_sokuon_length(note.start, note.length, next).ok_or_else(
                        || {
                            SessionError::InvalidNotes(format!(
                                "\"{label}\" ends in っ, which needs at least {} ticks of rest before the next note at tick {}, but note {index} is too short to trim",
                                SOKUON_REST.raw(),
                                next.raw()
                            ))
                        },
                    )?;
                    trims.push((index, new_len));
                    sokuon_rests += 1;
                }
            }
            self.record(Edit::WriteLyrics);
            if let Some(target) = self.project.midi_clip_mut(clip) {
                for (index, length) in trims {
                    if let Some(note) = target.notes.get_mut(index) {
                        note.length = length;
                    }
                }
                for (&index, (lyric, phonemes, _)) in order.iter().zip(folded_groups.iter()) {
                    if let Some(note) = target.notes.get_mut(index) {
                        note.lyric = lyric.clone();
                        note.phonemes = phonemes.clone();
                        note.phoneme_seconds.clear();
                    }
                }
            }
            let filled = folded_groups.len();
            return Ok(SokuonLyricWrite {
                filled,
                filled_indices: order[..filled].to_vec(),
                sokuon_rests,
            });
        }

        Err(SessionError::InvalidNotes(format!(
            "Lyrics require {} note slots (with っ as rests), but only {} are available; add notes or shorten the lyrics explicitly",
            folded_groups.len(),
            order.len()
        )))
    }

    /// What each note of a phrase would be given by [`Self::write_lyrics_with_reading`]: its
    /// lyric and its phonemes, one entry per note slot, before the surface is restored.
    pub(crate) fn lyric_portions(
        &self,
        text: &str,
        reading: Option<&str>,
    ) -> Result<Vec<(String, Vec<String>)>, SessionError> {
        // Read as a phrase, not a mora at a time: the particles は and へ sing *wa* and *e*,
        // and only the words around them say which は is the particle.
        let dictionary = self.japanese.as_ref();
        if let Some(reading) = reading.filter(|r| r.contains(lyric_slots::NOTE_SEPARATOR)) {
            if text.trim().is_empty() {
                return Err(SessionError::InvalidNotes(
                    "Supply nonempty written lyrics and a nonempty kana reading".into(),
                ));
            }
            return lyric_slots::read_note_groups(text, reading.trim(), dictionary)
                .map(|groups| {
                    groups
                        .into_iter()
                        .map(|group| (group.text, group.phonemes))
                        .collect()
                })
                .map_err(SessionError::InvalidNotes);
        }
        let explicit = reading
            .map(|reading| {
                lyric_slots::spoken_reading(text, reading.trim(), dictionary)
                    .filter(|moras| !moras.is_empty() && !text.trim().is_empty())
                    .ok_or_else(|| {
                        SessionError::InvalidNotes(
                            "Supply nonempty written lyrics and a nonempty kana reading".into(),
                        )
                    })
            })
            .transpose()?;
        let portions: Vec<(String, Vec<String>)> =
            match explicit.or_else(|| spoken_kana_lyric(text.trim(), dictionary)) {
                Some(moras) => moras,
                None => {
                    let phonemes = lyric_phonemes(text, self.japanese.as_ref())?;
                    // Every note is labelled with the mora it sings; where no kana spells it,
                    // its phonemes do.
                    phoneme_moras(&phonemes)
                        .into_iter()
                        .map(|mora| {
                            let label = auris_vocal::kana::phonemes_to_kana(&mora)
                                .unwrap_or_else(|| mora.concat());
                            (label, mora)
                        })
                        .collect()
                }
            };
        Ok(portions)
    }

    /// Largest duration a dragged boundary may give the preceding phoneme,
    /// reserving room for the following sound.
    pub fn phoneme_duration_limit(remaining: f64) -> f64 {
        (remaining - MIN_PHONEME_SECONDS).max(MIN_PHONEME_SECONDS)
    }

    /// Effective duration and drag limit in seconds for each interior boundary.
    /// The final phoneme has no movable right edge.
    pub fn phoneme_boundaries(&self, clip: ClipId, index: usize) -> Vec<(f64, f64)> {
        let Some((track, target)) = self.project.midi_clip(clip) else {
            return Vec::new();
        };
        let Some(note) = target.notes.get(index) else {
            return Vec::new();
        };
        if note.phonemes.len() < 2
            || !self
                .singer_capabilities(track)
                .is_ok_and(|c| c.phoneme_timing)
        {
            return Vec::new();
        }
        let widths = self
            .project
            .track(track)
            .and_then(|t| t.kind.as_singer())
            .and_then(|s| s.voice.as_ref())
            .and_then(|v| v.consonants.as_ref());
        let tempo = &self.project.tempo_map;
        let length = tempo.ticks_to_seconds(target.start + note.end()).0
            - tempo.ticks_to_seconds(target.start + note.start).0;
        auris_vocal::phoneme_layout(&note.phonemes, &note.phoneme_seconds, length, widths)
            .into_iter()
            .take(note.phonemes.len() - 1)
            .map(|(start, end)| (end - start, Self::phoneme_duration_limit(length - start)))
            .collect()
    }

    /// Pins one phoneme of one note to `seconds` of sung time, or hands it back to the rule.
    ///
    /// The hand adjustment behind dragging a boundary in the roll: the pin rides the note in
    /// [`Note::phoneme_seconds`](auris_core::Note::phoneme_seconds), and
    /// [`auris_vocal::phoneme_layout`] bends the timing rule around it. `None` unpins. An
    /// index past the note's phonemes is forgiven rather than refused — the allowance every
    /// many-note command extends to a stale selection — and so is a note with no phonemes,
    /// whose placeholder vowel is nothing a person ever placed. Repeated pins on one
    /// boundary fold into one undo step, because a drag arrives as repeats.
    /// A voice must support manual phoneme timing; otherwise the edit is refused.
    pub fn set_phoneme_duration(
        &mut self,
        clip: ClipId,
        note: usize,
        phoneme: usize,
        seconds: Option<f64>,
    ) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        self.require_phoneme_support(clip, true)?;
        let count = self
            .project
            .midi_clip(clip)
            .and_then(|(_, target)| target.notes.get(note))
            .map(|target| target.phonemes.len())
            .unwrap_or(0);
        if phoneme >= count {
            return Ok(());
        }
        if let Some(seconds) = seconds
            && !seconds.is_finite()
        {
            return Err(SessionError::NotFinite(seconds));
        }
        let frame_hop = self.frame_hop_for_clip(clip);
        // Clamped rather than refused, unlike most bounded numbers at this door, because the
        // number arrives from a drag: the hand at the edge of the range wants the edge.
        let seconds = seconds.map(|seconds| seconds.clamp(frame_hop, 10.0));
        self.record_repeating(Edit::SetPhonemeDuration(clip, note, phoneme));
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            if target.phoneme_seconds.len() < count {
                target.phoneme_seconds.resize(count, 0.0);
            }
            target.phoneme_seconds[phoneme] = seconds.unwrap_or(0.0);
            // Trailing zeros say nothing; dropping them keeps an unpinned note's file entry
            // exactly what it was before this field existed.
            while target.phoneme_seconds.last() == Some(&0.0) {
                target.phoneme_seconds.pop();
            }
        }
        Ok(())
    }

    /// Takes every pin off one note, handing the whole syllable back to the timing rule.
    pub fn clear_phoneme_timing(&mut self, clip: ClipId, note: usize) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        self.require_phoneme_support(clip, true)?;
        let pinned = self
            .project
            .midi_clip(clip)
            .and_then(|(_, target)| target.notes.get(note))
            .is_some_and(|target| !target.phoneme_seconds.is_empty());
        if !pinned {
            return Ok(());
        }
        self.record(Edit::ResetPhonemeTiming);
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            target.phoneme_seconds.clear();
        }
        Ok(())
    }

    /// Puts a scoop on one note — a rise into it from below — adjusts it, or takes it off.
    ///
    /// The ornament rides the note in [`Note::scoop`](auris_core::Note::scoop), and
    /// [`auris_vocal::ornament_offset`] is the one implementation of its shape. Numbers are
    /// clamped rather than refused, like a phoneme pin's, because they arrive from a drag:
    /// the hand at the edge of the range wants the edge. Repeats on one note fold into one
    /// undo step, because a drag arrives as repeats.
    pub fn set_note_scoop(
        &mut self,
        clip: ClipId,
        note: usize,
        scoop: Option<Scoop>,
    ) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        let frame_hop = self.frame_hop_for_clip(clip);
        let scoop = match scoop {
            Some(scoop) => Some(Scoop {
                depth: ornament_depth(scoop.depth)?,
                seconds: ornament_seconds(scoop.seconds, frame_hop)?,
            }),
            None => None,
        };
        self.record_repeating(Edit::SetScoop(clip, note));
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            target.scoop = scoop;
        }
        Ok(())
    }

    /// Puts a fall on one note — a drop away at its end — adjusts it, or takes it off.
    ///
    /// Everything said of [`Session::set_note_scoop`] holds here too.
    pub fn set_note_fall(
        &mut self,
        clip: ClipId,
        note: usize,
        fall: Option<Fall>,
    ) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        let frame_hop = self.frame_hop_for_clip(clip);
        let fall = match fall {
            Some(fall) => Some(Fall {
                depth: ornament_depth(fall.depth)?,
                seconds: ornament_seconds(fall.seconds, frame_hop)?,
            }),
            None => None,
        };
        self.record_repeating(Edit::SetFall(clip, note));
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            target.fall = fall;
        }
        Ok(())
    }

    fn frame_hop_for_clip(&self, clip: ClipId) -> f64 {
        self.project
            .tracks
            .iter()
            .filter_map(|track| track.kind.as_singer())
            .find(|singer| singer.clips.iter().any(|candidate| candidate.id == clip))
            .map_or(MIN_PHONEME_SECONDS, |singer| {
                singer.frame_hop.max(MIN_PHONEME_SECONDS)
            })
    }

    /// Puts a vibrato on one note — a sway around its pitch — adjusts it, or takes it off.
    ///
    /// Everything said of [`Session::set_note_scoop`] holds here too. The rate is clamped
    /// into 0.1–12 Hz: below is a slow bend nobody hears as vibrato, above is a trill no
    /// singer produces.
    pub fn set_note_vibrato(
        &mut self,
        clip: ClipId,
        note: usize,
        vibrato: Option<Vibrato>,
    ) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        let vibrato = match vibrato {
            Some(vibrato) => {
                for value in [vibrato.delay, vibrato.fade_in] {
                    if !value.is_finite() {
                        return Err(SessionError::NotFinite(value));
                    }
                }
                if !vibrato.rate.is_finite() {
                    return Err(SessionError::NotFinite(f64::from(vibrato.rate)));
                }
                Some(Vibrato {
                    depth: ornament_depth(vibrato.depth)?,
                    rate: vibrato.rate.clamp(0.1, 12.0),
                    delay: vibrato.delay.clamp(0.0, 10.0),
                    fade_in: vibrato.fade_in.clamp(0.0, 10.0),
                })
            }
            None => None,
        };
        self.record_repeating(Edit::SetVibrato(clip, note));
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            target.vibrato = vibrato;
        }
        Ok(())
    }

    /// Takes every pitch ornament off one note, in one step.
    pub fn clear_note_ornaments(&mut self, clip: ClipId, note: usize) -> Result<(), SessionError> {
        self.require_note(clip, note)?;
        let worn = self
            .project
            .midi_clip(clip)
            .and_then(|(_, target)| target.notes.get(note))
            .is_some_and(|target| {
                target.scoop.is_some() || target.fall.is_some() || target.vibrato.is_some()
            });
        if !worn {
            return Ok(());
        }
        self.record(Edit::ResetOrnaments);
        if let Some(target) = self
            .project
            .midi_clip_mut(clip)
            .and_then(|target| target.notes.get_mut(note))
        {
            target.scoop = None;
            target.fall = None;
            target.vibrato = None;
        }
        Ok(())
    }

    /// Sets the seconds-per-frame a singer track's features are sampled at.
    ///
    /// Clamped into 1–100 ms rather than refused: every value in that range is a hop some model
    /// somewhere uses, and outside it is either a frame per sample or a frame per phrase,
    /// neither of which anybody means.
    pub fn set_frame_hop(&mut self, track: TrackId, seconds: f64) -> Result<(), SessionError> {
        let singer = self.require_singer(track)?;
        let seconds = match seconds.is_finite() {
            true => seconds.clamp(0.001, 0.1),
            false => auris_core::default_frame_hop(),
        };
        if singer.frame_hop == seconds {
            return Ok(());
        }
        self.record(Edit::SetFrameHop);
        if let Some(singer) = self
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
        {
            singer.frame_hop = seconds;
        }
        Ok(())
    }

    /// The frames a singer track's voice model would be fed right now.
    ///
    /// A question, not a command: nothing is recorded and nothing changes. The frontend's
    /// export goes through this, and so can anything that wants to show the sequences.
    pub fn singer_frames(&self, track: TrackId) -> Result<SingerFrames, SessionError> {
        let singer = self.require_singer(track)?;
        Ok(self.render_singer_frames(singer))
    }

    /// The current take's backend pitch, hidden when its synthesis inputs have changed.
    /// Compare on edits and cache for painting: freshness checks sample the track's frames.
    pub fn singer_backend_pitch(&self, track: TrackId) -> Option<&auris_core::SingerPitch> {
        let pitch = self
            .require_singer(track)
            .ok()?
            .take
            .as_ref()?
            .backend_pitch
            .as_ref()?;
        (pitch.hop_seconds.is_finite()
            && pitch.hop_seconds > 0.0
            && self.singer_take_state(track).ok()? == SingerTakeState::Current)
            .then_some(pitch)
    }

    /// Writes a singer track's frames to `path` as JSON, and says how many frames there were.
    ///
    /// Compact JSON rather than the pretty form the project file uses: three arrays with an
    /// entry every ten milliseconds is a file a machine reads, and one number per line would
    /// quintuple it for nobody.
    pub fn export_singer_frames(
        &mut self,
        track: TrackId,
        path: &Path,
    ) -> Result<usize, SessionError> {
        let frames = self.singer_frames(track)?;
        let text = serde_json::to_string(&frames)
            .map_err(|error| SessionError::Io(auris_io::IoError::Json(error)))?;
        auris_io::stage_file_bytes(path, text.as_bytes())?.publish()?;
        Ok(frames.len())
    }

    /// Captures one singer track for worker-side frame rendering and JSON export.
    pub fn begin_singer_frames_export(
        &self,
        track: TrackId,
        path: &Path,
    ) -> Result<SingerFramesExportJob, SessionError> {
        let singer = self.require_singer(track)?.clone();
        Ok(SingerFramesExportJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            path: path.to_path_buf(),
            sources: self.capabilities_for_singer(&singer).curves,
            singer,
            tempo_map: self.project.tempo_map.clone(),
            tuning: self.project.tuning.clone(),
        })
    }

    /// Publishes a worker frame export if it still belongs to this unchanged document.
    pub fn continue_singer_frames_export(
        &self,
        result: SingerFramesExportResult,
    ) -> Option<Result<(PathBuf, usize), SessionError>> {
        if !Arc::ptr_eq(&self.registry, &result.owner) || self.revision != result.revision {
            return None;
        }
        Some(
            result
                .staged
                .publish()
                .map(|()| (result.path, result.frames))
                .map_err(SessionError::from),
        )
    }

    /// Reads frames off disk — [`Session::export_singer_frames`]'s file, or anything else
    /// written in its shape.
    ///
    /// An associated function rather than a method because no document is involved: the
    /// frames are one track's features already sampled, and where they came from is not this
    /// reader's business. That is the point of the door — [`Session::sing_frames`] is how a
    /// voice is handed curves that a corpus was *recorded* with, not curves the timing rules
    /// laid out, so what comes back can be held against the recording.
    pub fn read_singer_frames(path: &Path) -> Result<SingerFrames, SessionError> {
        let bytes = read_singer_frames_source(path, MAX_SINGER_FRAMES_FILE_BYTES, || {})?;
        let frames: SingerFrames = serde_json::from_slice(&bytes)
            .map_err(|error| SessionError::Io(auris_io::IoError::Json(error)))?;
        auris_singer::validate_frames(&frames)?;
        validate_singer_frame_limits(&frames)?;
        Ok(frames)
    }

    /// Sings frames through a voice model into the WAV file at `path`, and nothing else.
    ///
    /// The same inference a take goes through — the model from the same cache, loaded the way
    /// the acceleration setting says, cut into the same chunks and stitched the same way,
    /// written by the same recorder — with the notes taken off the front and the document off
    /// the back. That is what makes it a measuring instrument: hand it the curves a corpus
    /// was recorded with and compare what comes back with the recording, and every
    /// difference belongs to the export or to this host, because the score-to-frames step
    /// never ran. Nothing is recorded in the document, and there need not be one.
    ///
    /// The answer carries what a measurement wants beside the audio: how the timeline was
    /// chunked, how long the model took to open and to sing, and whether it sang on the GPU.
    /// The load time is zero when the voice was already open, which the second call in a
    /// batch always finds it.
    pub fn sing_frames(
        &mut self,
        voice: &Path,
        frames: &SingerFrames,
        speaker: Option<&str>,
        seed: u64,
        path: &Path,
    ) -> Result<SungFrames, SessionError> {
        let opening = Instant::now();
        let cached = self.voices.contains_key(voice);
        let model = self.voice_model_at(voice)?;
        let load_seconds = match cached {
            true => 0.0,
            false => opening.elapsed().as_secs_f64(),
        };
        let (samples, sung) = {
            let mut model = model.lock().expect("no thread panics holding a voice");
            let speaker = speaker_id(model.info(), speaker)?;
            let mut chunks = 0;
            let singing = Instant::now();
            let samples = model.sing_with(frames, speaker, seed, |_, total| {
                chunks = total;
                true
            })?;
            let render_seconds = singing.elapsed().as_secs_f64();
            let sample_rate = model.info().sample_rate;
            let sung = SungFrames {
                voice: voice_name(model.info(), voice),
                speaker: model.info().speakers()[speaker as usize].clone(),
                seconds: samples.len() as f64 / f64::from(sample_rate),
                sample_rate,
                frames: frames.len(),
                chunks,
                load_seconds,
                render_seconds,
                on_gpu: model.on_gpu(),
            };
            (samples, sung)
        };
        let mut recorder = auris_io::WavRecorder::create(path, f64::from(sung.sample_rate), 1)?;
        recorder.write(&samples)?;
        recorder.finish()?;
        Ok(sung)
    }

    /// Captures an explicit singer-voice load for a worker thread.
    pub fn begin_singer_voice_load(&mut self, file: &Path) -> SingerVoiceLoadJob {
        self.begin_singer_voice_load_with_access(file, VoicePathAccess::Explicit)
    }

    /// Captures a local-access voice load for an agent, enforcing the automatic path/URL policy.
    pub fn begin_local_singer_voice_load(&mut self, file: &Path) -> SingerVoiceLoadJob {
        self.begin_singer_voice_load_with_access(file, VoicePathAccess::Automatic)
    }

    /// Captures an explicit load of the voice currently selected on `track`.
    pub fn begin_singer_track_voice_load(
        &mut self,
        track: TrackId,
    ) -> Result<SingerVoiceLoadJob, SessionError> {
        let voice = self
            .require_singer(track)?
            .voice
            .as_ref()
            .ok_or(SessionError::NoVoice(track.0))?;
        let path = self
            .resolve_singer_asset(&voice.path, VoicePathAccess::Explicit)
            .ok_or(SessionError::NoVoice(track.0))?;
        Ok(self.begin_singer_voice_load_with_access(&path, VoicePathAccess::Explicit))
    }

    /// Captures a saved singer track's voice load for automatic background work.
    ///
    /// Network and device entry paths are refused before a job is returned. The singer backend
    /// applies the same automatic-access policy to manifest children and VOICEVOX URLs.
    pub fn begin_singer_voice_load_for_automatic_access(
        &mut self,
        track: TrackId,
    ) -> Result<SingerVoiceLoadJob, SessionError> {
        let voice = self
            .require_singer(track)?
            .voice
            .as_ref()
            .ok_or(SessionError::NoVoice(track.0))?;
        let path = self
            .resolve_singer_asset(&voice.path, VoicePathAccess::Automatic)
            .ok_or(SessionError::NoVoice(track.0))?;
        Ok(self.begin_singer_voice_load_with_access(&path, VoicePathAccess::Automatic))
    }

    /// Installs a worker-loaded voice if its session, document, path generation and acceleration
    /// still match the capture.
    pub fn continue_singer_voice_load(
        &mut self,
        result: SingerVoiceLoadResult,
    ) -> Option<SingerVoiceLoadResult> {
        if !self.voice_load_is_current(&result) {
            return None;
        }
        if result.loaded.stamp.is_some() {
            self.voices
                .insert(result.path.clone(), result.loaded.clone());
        }
        Some(result)
    }

    fn voice_load_is_current(&self, result: &SingerVoiceLoadResult) -> bool {
        Arc::ptr_eq(&self.registry, &result.owner)
            && self.revision == result.revision
            && self.acceleration == result.acceleration
            && result.generation.is_some_and(|generation| {
                self.voice_load_generations.get(&result.path).copied() == Some(generation)
            })
    }

    /// Detaches other resident voice models so a memory-constrained frontend can release them
    /// on its worker before loading another voice. Drop the returned value on that worker.
    pub fn release_other_singer_models(&mut self, keep: &Path) -> impl Send + use<> {
        let mut released = Vec::new();
        self.voices.retain(|path, voice| {
            if path == keep {
                return true;
            }
            released.push(Arc::clone(&voice.model));
            false
        });
        released
    }

    fn begin_singer_voice_load_with_access(
        &mut self,
        file: &Path,
        access: VoicePathAccess,
    ) -> SingerVoiceLoadJob {
        let generation = *self
            .voice_load_generations
            .entry(file.to_path_buf())
            .and_modify(|generation| *generation = generation.wrapping_add(1))
            .or_insert(1);
        self.capture_singer_voice_load(file, access, Some(generation))
    }

    // Catalog scans open and release each model on their worker. They neither hold the cache
    // alive nor supersede a load that can return a lease to the session.
    pub(super) fn begin_catalog_scan_voice_load(&self, file: &Path) -> SingerVoiceLoadJob {
        self.capture_singer_voice_load(file, VoicePathAccess::Automatic, None)
    }

    fn capture_singer_voice_load(
        &self,
        file: &Path,
        access: VoicePathAccess,
        generation: Option<u64>,
    ) -> SingerVoiceLoadJob {
        SingerVoiceLoadJob {
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            generation,
            path: file.to_path_buf(),
            acceleration: self.acceleration,
            access,
            cached: generation.and_then(|_| self.voices.get(file).cloned()),
        }
    }

    /// Points a singer track at a voice model, or takes its voice away.
    ///
    /// The file is opened *before* anything is recorded, so a path that is not a voice fails at
    /// the picker that chose it and costs no undo step. Choosing a voice also sets the track's
    /// frame hop to the model's own — the two disagreeing is an error every render would repeat
    /// — and writes the model's display name into the document, so a track header can say
    /// 波音リツ without opening two hundred megabytes first. Taking the voice away leaves any
    /// rendered take in place: the take is kept audio, not a setting.
    pub fn set_singer_voice(
        &mut self,
        track: TrackId,
        path: Option<&Path>,
    ) -> Result<(), SessionError> {
        self.require_singer(track)?;
        let chosen = match path {
            Some(file) => {
                let loaded = self.loaded_voice_at(file)?;
                Some(self.singer_voice_choice(file, &loaded))
            }
            None => None,
        };
        self.apply_singer_voice_choice(track, chosen);
        Ok(())
    }

    /// Points a singer track at a voice that a worker has already loaded and validated.
    ///
    /// Unlike [`Self::set_singer_voice`], this does not stat or reopen the selected path. The
    /// lease is rechecked against the session and load generation, then its owned metadata is
    /// copied into the document in the same short edit used by the synchronous command.
    pub fn set_singer_voice_from_load(
        &mut self,
        track: TrackId,
        voice_load: &SingerVoiceLoadResult,
    ) -> Result<(), SessionError> {
        self.set_singer_voice_selection_from_load(track, voice_load, None)
    }

    /// Chooses a validated voice and speaker together as one edit, with no filesystem access.
    /// An unknown speaker or stale load leaves the document and Undo history untouched.
    pub fn set_singer_voice_selection_from_load(
        &mut self,
        track: TrackId,
        voice_load: &SingerVoiceLoadResult,
        speaker: Option<&str>,
    ) -> Result<(), SessionError> {
        self.require_singer(track)?;
        if !self.voice_load_is_current(voice_load) {
            return Err(auris_singer::SingError::Cancelled.into());
        }
        voice_load.speaker_id(speaker)?;
        let mut chosen = self.singer_voice_choice(&voice_load.path, &voice_load.loaded);
        chosen.0.speaker = speaker.map(str::to_owned);
        self.apply_singer_voice_choice(track, Some(chosen));
        Ok(())
    }

    fn singer_voice_choice(&self, file: &Path, loaded: &LoadedVoice) -> (SingerVoice, f64) {
        let info = &loaded.info;
        // Copy the first speaker's timing tables into the document, so its layout does not
        // depend on the model being open or available on another machine.
        let relative = self
            .project_folder()
            .and_then(|folder| relative_path_for_asset(file, folder));
        let path = match relative {
            Some(relative) => AssetPath::inside(relative),
            None => AssetPath::external(file),
        };
        (
            SingerVoice {
                path,
                name: voice_name(info, file),
                consonants: None,
                levels: None,
                speaker: None,
            },
            info.hop_seconds(),
        )
    }

    fn apply_singer_voice_choice(&mut self, track: TrackId, chosen: Option<(SingerVoice, f64)>) {
        self.record(Edit::SetSingerVoice);
        if let Some(singer) = self
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
        {
            match chosen {
                Some((voice, hop)) => {
                    singer.voice = Some(voice);
                    singer.frame_hop = hop;
                }
                None => singer.voice = None,
            }
        }
    }

    /// Lists a voice file's saved speakers without creating or changing a track.
    ///
    /// May load model metadata; call on an explicit user action, never during painting.
    pub fn voice_speakers_at(&mut self, file: &Path) -> Result<Vec<String>, SessionError> {
        Ok(self.loaded_voice_at(file)?.info.speakers())
    }

    /// Snapshots a VOICEVOX file for a picker that has no track yet.
    pub fn voicevox_connection_at(
        &self,
        file: &Path,
        speaker: Option<&str>,
    ) -> Result<VoicevoxConnection, SessionError> {
        read_voicevox_connection(file, speaker, TrackId(0))
            .map_err(|error| auris_singer::SingError::Metadata(error.to_string()).into())
    }

    /// Registers a discovered VOICEVOX speaker for a composition without editing the project.
    ///
    /// The file and current selection must still match the discovery snapshot. Existing
    /// connection entries keep their names and indices, including after the sheet is closed.
    pub fn register_composed_voicevox_speaker(
        &mut self,
        file: &Path,
        speaker: Option<&str>,
        connection: &VoicevoxConnection,
        choice: &VoicevoxSpeakerChoice,
    ) -> Result<(), SessionError> {
        if &self.voicevox_connection_at(file, speaker)? != connection {
            return Err(auris_singer::SingError::Metadata(
                "The VOICEVOX connection or selected speaker changed; fetch the singers again"
                    .into(),
            )
            .into());
        }
        self.loaded_voice_at(file)?;
        append_voicevox_speaker(connection, choice).map_err(|error| {
            SessionError::from(auris_singer::SingError::Metadata(error.to_string()))
        })?;
        self.voices.remove(file);
        Ok(())
    }

    /// Writes a shelf row's Engine style into its connection file, and returns its saved name.
    ///
    /// The shelf lists every style the Engine advertises, but a track names a style by the name
    /// the file holds. The file is read again here rather than trusted from when the shelf was
    /// drawn, and the style is looked up by its pair of Engine IDs: a pair already saved under
    /// any name is that name, with nothing written; otherwise the catalogue's choice is appended
    /// exactly as the inspector's speaker menu would append it. No project edit occurs.
    pub fn save_voicevox_shelf_style(
        &mut self,
        file: &Path,
        catalog: &crate::VoicevoxCatalog,
        query_style_id: u32,
        decode_style_id: u32,
    ) -> Result<String, SessionError> {
        let metadata =
            |message: String| SessionError::from(auris_singer::SingError::Metadata(message));
        let connection = self.voicevox_connection_at(file, None)?;
        let same_pair = |style: &VoicevoxSpeakerChoice| {
            style.query_style_id == query_style_id && style.decode_style_id == decode_style_id
        };
        if let Some(saved) = connection.styles().iter().find(|style| same_pair(style)) {
            return Ok(saved.name.clone());
        }
        let choice = catalog
            .speaker_choices(&connection)
            .into_iter()
            .find(same_pair)
            .ok_or_else(|| {
                metadata(
                    "The VOICEVOX Engine no longer offers this style; refresh the library".into(),
                )
            })?;
        self.loaded_voice_at(file)?;
        append_voicevox_speaker(&connection, &choice)
            .map_err(|error| metadata(error.to_string()))?;
        self.voices.remove(file);
        Ok(choice.name)
    }

    /// The voice a singer track is sung by, when one has been chosen.
    pub fn singer_voice(&self, track: TrackId) -> Result<Option<&SingerVoice>, SessionError> {
        Ok(self.require_singer(track)?.voice.as_ref())
    }

    /// Reads a VOICEVOX connection for fetching its current Engine's singer catalogue.
    ///
    /// This reads only the small connection JSON: no HTTP request, model load, inference lock,
    /// file write or project edit occurs. Keep the snapshot with the asynchronous request and
    /// pass it to [`Self::set_voicevox_speaker`] when the user chooses a result.
    pub fn singer_voicevox_connection(
        &self,
        track: TrackId,
    ) -> Result<VoicevoxConnection, SessionError> {
        let path = self.singer_voice_path(track)?;
        if BackendKind::from_path(&path) != Some(BackendKind::Voicevox) {
            return Err(auris_singer::SingError::Metadata(
                "This singer does not use a VOICEVOX connection".into(),
            )
            .into());
        }
        let speaker = self
            .require_singer(track)?
            .voice
            .as_ref()
            .and_then(|voice| voice.speaker.as_deref());
        read_voicevox_connection(&path, speaker, track)
            .map_err(|error| auris_singer::SingError::Metadata(error.to_string()).into())
    }

    /// Selects an Engine-advertised singing voice without changing existing connection entries.
    ///
    /// The caller obtains `choice` from [`crate::VoicevoxCatalog::speaker_choices`]. The snapshot
    /// must still match this track's connection and speaker, including the connection file's
    /// original bytes. A new named pair is appended with an atomic file replacement, preserving
    /// every existing style's name, index and Engine IDs for other tracks and saved projects.
    /// The track's speaker change is one ordinary undoable edit; Undo keeps the library entry.
    pub fn set_voicevox_speaker(
        &mut self,
        track: TrackId,
        connection: &VoicevoxConnection,
        choice: &VoicevoxSpeakerChoice,
    ) -> Result<(), SessionError> {
        if &self.singer_voicevox_connection(track)? != connection {
            return Err(auris_singer::SingError::Metadata(
                "The VOICEVOX connection or selected speaker changed; fetch the singers again"
                    .into(),
            )
            .into());
        }
        // Validate the original configuration through the actual backend before writing. Loading
        // VOICEVOX reads JSON only, and the copied metadata never waits for an in-flight render.
        self.loaded_voice_at(&connection.path)?;
        append_voicevox_speaker(connection, choice).map_err(|error| {
            SessionError::from(auris_singer::SingError::Metadata(error.to_string()))
        })?;
        // Appending can leave a filesystem stamp unchanged on a coarse clock. Explicit eviction
        // also keeps already-running models alive through their worker's Arc without blocking.
        self.voices.remove(&connection.path);
        self.set_singer_speaker(track, Some(&choice.name))
    }

    /// Snapshots the selected voice for an artwork worker without any I/O or inference lock.
    ///
    /// Repainting may call this method. Run [`crate::load_singer_portrait`] on a worker only
    /// when the source changes or the user requests a refresh, and cache missing artwork and
    /// errors too. The default speaker stays `None` even after model metadata is loaded.
    pub fn singer_portrait_source(
        &self,
        track: TrackId,
    ) -> Result<Option<crate::SingerPortraitSource>, SessionError> {
        let Some(voice) = self.require_singer(track)?.voice.as_ref() else {
            return Ok(None);
        };
        let path = voice
            .path
            .resolve_for_automatic_access(self.project_folder())
            .ok_or(SessionError::NoVoice(track.0))?;
        Ok(Some(crate::SingerPortraitSource {
            track,
            backend: BackendKind::from_path(&path),
            path,
            speaker: voice.speaker.clone(),
            automatic: true,
            decode_style: None,
        }))
    }

    /// Reads saved and cached voice details without opening files or waiting for inference.
    ///
    /// The speaker list remains empty for a cold voice. An explicit action may call
    /// [`Self::singer_speakers`] to load it; repainting a window must not load a model.
    pub fn singer_voice_info(
        &self,
        track: TrackId,
    ) -> Result<Option<SingerVoiceInfo>, SessionError> {
        let Some(voice) = self.require_singer(track)?.voice.as_ref() else {
            return Ok(None);
        };
        let path = voice
            .path
            .resolve(self.project_folder())
            .ok_or(SessionError::NoVoice(track.0))?;
        let loaded = self.voices.get(&path);
        let backend = loaded
            .map_or_else(
                || BackendKind::from_path(&path),
                |voice| Some(voice.backend),
            )
            .ok_or(auris_singer::SingError::NotAVoice)?;
        let speakers = loaded
            .map(|voice| voice.info.speakers())
            .unwrap_or_default();
        let speaker = voice.speaker.clone().or_else(|| speakers.first().cloned());
        Ok(Some(SingerVoiceInfo {
            name: voice.name.clone(),
            path,
            backend,
            speakers,
            speaker,
            capabilities: loaded.map_or_else(|| backend.capabilities(), |voice| voice.capabilities),
        }))
    }

    /// The corrections a track's backend can use, without loading the voice.
    ///
    /// A track with no voice supports authoring phonemes and timing for a future voice.
    pub fn singer_capabilities(&self, track: TrackId) -> Result<VoiceCapabilities, SessionError> {
        let singer = self.require_singer(track)?;
        Ok(self.capabilities_for_singer(singer))
    }

    /// Tells a singer track which of its voice's speakers sings: a name from
    /// [`Session::singer_speakers`], or `None` for the model's first.
    ///
    /// The name is checked against the model before anything is recorded, so a speaker the
    /// voice does not have is refused here — naming what it does have — and costs no undo step.
    pub fn set_singer_speaker(
        &mut self,
        track: TrackId,
        speaker: Option<&str>,
    ) -> Result<(), SessionError> {
        let info = self.singer_metadata(track)?;
        let offered = info.speakers();
        if let Some(name) = speaker
            && !offered.iter().any(|known| known == name)
        {
            return Err(SessionError::NoSuchSpeaker {
                name: name.to_string(),
                offered,
            });
        }
        self.record(Edit::SetSingerSpeaker);
        if let Some(voice) = self
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
            .and_then(|singer| singer.voice.as_mut())
        {
            voice.speaker = speaker.map(str::to_string);
            voice.consonants = None;
            voice.levels = None;
        }
        Ok(())
    }

    /// The speakers a singer track's voice can sing as, in the model's id order.
    ///
    /// Opens the model, so it costs what choosing the voice cost; a track with no voice
    /// refuses the way singing does.
    pub fn singer_speakers(&mut self, track: TrackId) -> Result<Vec<String>, SessionError> {
        Ok(self.singer_metadata(track)?.speakers())
    }

    /// Returns the next name in model order, wrapping at the end. The default
    /// speaker is the first entry. A voice with no alternative returns None.
    pub fn next_singer_speaker(&mut self, track: TrackId) -> Result<Option<String>, SessionError> {
        let names = self.singer_speakers(track)?;
        let selected = self
            .singer_voice(track)?
            .and_then(|voice| voice.speaker.as_deref());
        Ok(next_speaker_name(&names, selected).cloned())
    }

    /// The id the track's chosen speaker has in its voice model, for a caller's own render.
    ///
    /// The audition half of the speaker rule, the way [`Session::singer_voice_model`] is of
    /// the voice: resolved against the model so a stale name fails here and not mid-render.
    pub fn singer_speaker(&mut self, track: TrackId) -> Result<u32, SessionError> {
        let chosen = self
            .require_singer(track)?
            .voice
            .as_ref()
            .and_then(|voice| voice.speaker.clone());
        let info = self.singer_metadata(track)?;
        speaker_id(&info, chosen.as_deref())
    }

    /// Renders a singer track through its voice model and keeps the result as its take.
    ///
    /// The whole pipeline in one synchronous call — frames, inference, the file, the document —
    /// which is what a CLI or a test wants; a window that must keep painting takes
    /// [`Session::sing_plan`], renders on its own thread, and lands the result through
    /// [`Session::land_singer_render`]. `seed` pins the render's random choices; `None` keeps the
    /// current take's seed (or 0 for a first take), so singing again after an edit is the same
    /// performance of the new text. Answers with the seconds of audio the take now holds.
    pub fn sing(&mut self, track: TrackId, seed: Option<u64>) -> Result<f64, SessionError> {
        let plan = self.sing_plan(track, seed)?;
        let model = self.voice_model_at(&plan.voice)?;
        let render = {
            let mut model = model.lock().expect("no thread panics holding a voice");
            model.sing_render_with(
                &plan.frames,
                &plan.score,
                plan.speaker,
                plan.seed,
                |_, _| true,
            )?
        };
        self.land_singer_render(&plan, &render)
    }

    /// Everything a background render needs, gathered and checked before any work is spent.
    ///
    /// Refusals come in the order a person can act on them: no voice chosen, then nothing to sing,
    /// and only then is the model file itself opened. The plan owns its frames, so the thread that
    /// renders it borrows nothing from the session.
    pub fn sing_plan(
        &mut self,
        track: TrackId,
        seed: Option<u64>,
    ) -> Result<SingPlan, SessionError> {
        self.sing_plan_with_access(track, seed, VoicePathAccess::Explicit)
    }

    /// Gathers a plan for background singing that was not started by a fresh user action.
    ///
    /// This has the same musical result and validation as [`Self::sing_plan`], but refuses an
    /// external Windows network or device path saved in the document. A repaint or debounce must
    /// not contact an arbitrary server using the current user's credentials. An explicit Sing
    /// command continues to use [`Self::sing_plan`] and may open the voice the user selected.
    pub fn sing_plan_for_automatic_access(
        &mut self,
        track: TrackId,
        seed: Option<u64>,
    ) -> Result<SingPlan, SessionError> {
        self.sing_plan_with_access(track, seed, VoicePathAccess::Automatic)
    }

    /// Checks the score-only part of a singer plan without opening the selected voice.
    ///
    /// GUI callers use this before dispatching a cold model load so an empty track or an invalid
    /// VOICEVOX lyric is reported immediately, in the same order as [`Self::sing_plan`]. The
    /// worker-backed continuation still repeats these checks against its captured revision.
    pub fn preflight_singer_plan(&self, track: TrackId) -> Result<(), SessionError> {
        let singer = self.require_singer(track)?;
        let voice = singer
            .voice
            .as_ref()
            .ok_or(SessionError::NoVoice(track.0))?;
        self.singer_score_for_backend(
            track,
            BackendKind::from_path(voice.path.as_stored())
                .ok_or(auris_singer::SingError::NotAVoice)?,
        )?;
        Ok(())
    }

    /// Builds a plan from a worker-validated voice without touching its file or invoking a loader.
    ///
    /// The result must first have passed [`Self::continue_singer_voice_load`]. Rechecking its
    /// owner, revision, generation, selected path and automatic-access policy here keeps a model
    /// lease from being reused after another callback changes the document or supersedes it.
    pub fn sing_plan_from_voice_load(
        &self,
        track: TrackId,
        seed: Option<u64>,
        voice_load: &SingerVoiceLoadResult,
    ) -> Result<SingPlan, SessionError> {
        if !self.voice_load_is_current(voice_load)
            || matches!(voice_load.access, VoicePathAccess::Automatic)
                && !voice_load.loaded.automatic_access_safe
        {
            return Err(auris_singer::SingError::Cancelled.into());
        }
        let singer = self.require_singer(track)?;
        let voice = singer.voice.clone().ok_or(SessionError::NoVoice(track.0))?;
        let seed = seed
            .or(singer.take.as_ref().map(|take| take.seed))
            .unwrap_or(0);
        let resolved = self
            .resolve_singer_asset(&voice.path, voice_load.access)
            .ok_or(SessionError::NoVoice(track.0))?;
        if resolved != voice_load.path {
            return Err(auris_singer::SingError::Cancelled.into());
        }
        let loaded = &voice_load.loaded;
        let (score, _) = self.singer_score_for_backend(track, loaded.backend)?;
        let frames = auris_vocal::render_frames_with_sources(
            self.require_singer(track)?,
            &self.project.tempo_map,
            &self.project.tuning,
            loaded.capabilities.curves,
        );
        let fingerprint =
            take_fingerprint(&frames, &score, &voice.path, voice.speaker.as_deref(), seed);
        let speaker = speaker_id(&loaded.info, voice.speaker.as_deref())?;
        Ok(SingPlan {
            track,
            frames,
            score,
            voice: resolved,
            speaker,
            seed,
            fingerprint,
            sample_rate: loaded.info.sample_rate,
        })
    }

    fn sing_plan_with_access(
        &mut self,
        track: TrackId,
        seed: Option<u64>,
        access: VoicePathAccess,
    ) -> Result<SingPlan, SessionError> {
        let singer = self.require_singer(track)?;
        let voice = singer.voice.clone().ok_or(SessionError::NoVoice(track.0))?;
        let seed = seed
            .or(singer.take.as_ref().map(|take| take.seed))
            .unwrap_or(0);
        let (score, _) = self.singer_score_for_backend(
            track,
            BackendKind::from_path(voice.path.as_stored())
                .ok_or(auris_singer::SingError::NotAVoice)?,
        )?;
        let resolved = self
            .resolve_singer_asset(&voice.path, access)
            .ok_or(SessionError::NoVoice(track.0))?;
        let loaded = self.loaded_voice_at_with_access(&resolved, access)?;
        // Load before sampling to use the backend's curve sources.
        let frames = auris_vocal::render_frames_with_sources(
            self.require_singer(track)?,
            &self.project.tempo_map,
            &self.project.tuning,
            loaded.capabilities.curves,
        );
        let fingerprint =
            take_fingerprint(&frames, &score, &voice.path, voice.speaker.as_deref(), seed);
        let speaker = speaker_id(&loaded.info, voice.speaker.as_deref())?;
        let sample_rate = loaded.info.sample_rate;
        Ok(SingPlan {
            track,
            frames,
            score,
            voice: resolved,
            speaker,
            seed,
            fingerprint,
            sample_rate,
        })
    }

    fn singer_score_for_backend(
        &self,
        track: TrackId,
        backend: BackendKind,
    ) -> Result<
        (
            SingerScore,
            Vec<Option<auris_vocal::frames::ScoreNoteOrigin>>,
        ),
        SessionError,
    > {
        let singer = self.require_singer(track)?;
        let (score, origins) = auris_vocal::frames::render_score_with_origins(
            singer,
            &self.project.tempo_map,
            &self.project.tuning,
        );
        if score.notes.is_empty() {
            return Err(SessionError::NothingToSing(track.0));
        }
        if backend == BackendKind::Voicevox {
            auris_singer::validate_voicevox_score(&score).map_err(|error| {
                if let auris_singer::SingError::InvalidLyric {
                    event, ref issue, ..
                } = error
                    && let Some(Some((clip, note))) = origins.get(event)
                    && let Some(source) = self
                        .project
                        .midi_clip(*clip)
                        .and_then(|(_, clip)| clip.notes.get(*note))
                {
                    return SessionError::SingerLyric {
                        clip: *clip,
                        note: *note,
                        lyric: source.lyric.clone(),
                        issue: issue.clone(),
                    };
                }
                SessionError::from(error)
            })?;
        }
        Ok((score, origins))
    }

    /// The loaded voice behind a singer track, for a caller's own render thread.
    ///
    /// The audition half of [`Session::sing_plan`]: no folder is needed because nothing
    /// lands, and no notes are needed because the note being auditioned is the caller's to
    /// describe. A track with no voice refuses the same way singing does.
    pub fn singer_voice_model(
        &mut self,
        track: TrackId,
    ) -> Result<Arc<Mutex<VoiceModel>>, SessionError> {
        let resolved = self.singer_voice_path(track)?;
        self.voice_model_at(&resolved)
    }

    fn singer_voice_path(&self, track: TrackId) -> Result<PathBuf, SessionError> {
        let voice = self
            .require_singer(track)?
            .voice
            .as_ref()
            .ok_or(SessionError::NoVoice(track.0))?;
        self.resolve_singer_asset(&voice.path, VoicePathAccess::Explicit)
            .ok_or(SessionError::NoVoice(track.0))
    }

    fn resolve_singer_asset(&self, path: &AssetPath, access: VoicePathAccess) -> Option<PathBuf> {
        match access {
            VoicePathAccess::Explicit => path.resolve(self.project_folder()),
            VoicePathAccess::Automatic => path.resolve_for_automatic_access(self.project_folder()),
        }
    }

    fn singer_metadata(&mut self, track: TrackId) -> Result<Arc<VoiceInfo>, SessionError> {
        let path = self.singer_voice_path(track)?;
        Ok(self.loaded_voice_at(&path)?.info)
    }

    /// The frames one auditioned note would sing, in a singer track's voice.
    ///
    /// A tiny score built around the note alone — its pitch, its phonemes, a fixed held
    /// length with a silent tail for the release — rendered through the same
    /// [`auris_vocal::render_frames_with_sources`] as the song, so a dragged note and the take
    /// will sing the same way. The velocity is the default on purpose: a preview keyed by
    /// every velocity would defeat the cache every caller wants to keep.
    pub fn preview_note_frames(
        &self,
        track: TrackId,
        pitch: u8,
        phonemes: &[String],
    ) -> Result<SingerFrames, SessionError> {
        let singer = self.require_singer(track)?;
        let tempo = &self.project.tempo_map;
        let held = tempo.seconds_to_ticks(auris_core::Seconds(PREVIEW_NOTE_SECONDS));
        let mut clip =
            auris_core::MidiClip::new(ClipId(0), "Preview", auris_core::Ticks::ZERO, held);
        let mut note = auris_core::Note::new(pitch, auris_core::Ticks::ZERO, held);
        note.phonemes = phonemes.to_vec();
        clip.notes.push(note);
        let one_note = auris_core::SingerTrack {
            instrument_id: singer.instrument_id.clone(),
            instrument_state: auris_core::PluginState::default(),
            clips: vec![clip],
            frame_hop: singer.frame_hop,
            // The real track's voice, so the preview's consonants take the widths the take
            // will — a dragged note and the song must stay one story.
            voice: singer.voice.clone(),
            take: None,
        };
        let mut frames = self.render_singer_frames(&one_note);
        // The tail is appended rather than scored: silence after the note is where the
        // model lets go of the syllable, and the first inventory entry is always SILENCE.
        let tail = (PREVIEW_TAIL_SECONDS / frames.hop_seconds).ceil() as usize;
        for _ in 0..tail {
            frames.phonemes.push(0);
            frames.f0_hz.push(0.0);
            frames.energy.push(0.0);
        }
        Ok(frames)
    }

    /// Builds the lyric-bearing score paired with [`Self::preview_note_frames`].
    ///
    /// The preview has no written lyric, so score-based engines receive the neutral Japanese
    /// vowel `ア`; the full take always receives the note's actual lyric.
    pub fn preview_note_score(&self, frames: &SingerFrames, pitch: u8) -> SingerScore {
        let tail = (PREVIEW_TAIL_SECONDS / frames.hop_seconds).ceil() as u32;
        let held = (frames.len() as u32).saturating_sub(tail);
        let mut notes = vec![auris_vocal::SingerNote {
            timing_pinned: false,
            key: None,
            frame_length: 1,
            lyric: String::new(),
        }];
        if held > 1 {
            // The key nearest where the note sounds, as the song's score has it.
            let sounding = self.project.tuning.sounding_pitch(pitch);
            notes.push(auris_vocal::SingerNote {
                timing_pinned: false,
                key: Some(sounding.round().clamp(0.0, 127.0) as u8),
                frame_length: held - 1,
                lyric: "ア".into(),
            });
        }
        if tail > 0 {
            notes.push(auris_vocal::SingerNote {
                timing_pinned: false,
                key: None,
                frame_length: tail,
                lyric: String::new(),
            });
        }
        SingerScore { notes }
    }

    /// Capture one note for background synthesis. The returned worker owns the score
    /// and takes the model lock only when invoked off the UI thread.
    pub fn prepare_sung_preview(
        &self,
        track: TrackId,
        pitch: u8,
        phonemes: &[String],
        seed: u64,
    ) -> Result<SungPreviewJob, SessionError> {
        let frames = self.preview_note_frames(track, pitch, phonemes)?;
        let score = self.preview_note_score(&frames, pitch);
        Ok(SungPreviewJob {
            frames,
            score,
            seed,
        })
    }

    /// Turns a preview render into the buffer the engine plays.
    ///
    /// The model sings at its own rate and the engine renders at the device's; the resample
    /// happens here, off the audio thread. The buffer comes back to the caller so the same
    /// note can be played again without another render.
    pub fn singer_preview_buffer(
        &self,
        samples: &[f32],
        source_rate: f64,
    ) -> Arc<auris_core::AudioBuffer> {
        let mut buffer = auris_core::AudioBuffer::new(1, samples.len(), source_rate);
        buffer.channel_mut(0)[..samples.len()].copy_from_slice(samples);
        let rate = self.engine.sample_rate();
        let buffer = match auris_io::resample_buffer(&buffer, rate) {
            Ok(resampled) => resampled,
            // A rate the resampler cannot bridge: the note previews at the wrong speed
            // rather than not at all.
            Err(_) => buffer,
        };
        Arc::new(buffer)
    }

    /// Plays a prepared preview buffer once on a track, immediately.
    ///
    /// The buffer crosses the command channel whole, the discipline every heap crossing to
    /// the audio thread follows; whatever the track was previewing before travels back to be
    /// dropped here on the next garbage sweep.
    pub fn play_singer_preview(&mut self, track: TrackId, buffer: &Arc<auris_core::AudioBuffer>) {
        if let Ok(index) = self.require_track(track) {
            self.send(auris_engine::EngineCommand::PlayOneShot {
                track: index,
                buffer: Arc::clone(buffer),
            });
        }
    }

    /// Silences a track's preview, the way a note-off ends an auditioned note.
    pub fn stop_singer_preview(&mut self, track: TrackId) {
        if let Ok(index) = self.require_track(track) {
            self.send(auris_engine::EngineCommand::StopOneShot { track: index });
        }
    }

    /// Every singing range this installation has measured.
    pub fn voice_ranges(&self) -> &crate::voice_ranges::VoiceRangeBook {
        &self.voice_ranges.book
    }

    /// The measured range of a voice file's speaker; `None` names its default speaker.
    pub fn voice_range(
        &self,
        voice: &Path,
        speaker: Option<&str>,
    ) -> Option<&crate::voice_ranges::VoiceRangeEntry> {
        self.voice_ranges.book.get(voice, speaker)
    }

    /// The measured range of the voice and speaker a singer track sings with, if it has been
    /// measured. Opens no file: the track's voice path is resolved, never loaded.
    pub fn singer_voice_range(
        &self,
        track: TrackId,
    ) -> Option<&crate::voice_ranges::VoiceRangeEntry> {
        let voice = self.require_singer(track).ok()?.voice.as_ref()?;
        let path = voice.path.resolve(self.project_folder())?;
        self.voice_range(&path, voice.speaker.as_deref())
    }

    /// The lowest and highest note a singer track writes, over its clips that are not muted:
    /// the span a voice for it has to sing. `None` for a track with no notes, or no singer.
    pub fn singer_melody_span(&self, track: TrackId) -> Option<(u8, u8)> {
        let singer = self.require_singer(track).ok()?;
        let pitches = singer
            .clips
            .iter()
            .filter(|clip| !clip.muted)
            .flat_map(|clip| clip.notes.iter().map(|note| note.pitch));
        pitches.fold(None, |span, pitch| match span {
            None => Some((pitch, pitch)),
            Some((low, high)) => Some((low.min(pitch), high.max(pitch))),
        })
    }

    /// The measured ranges of every singer track that has one, for the linter.
    pub(crate) fn singer_ranges(&self) -> std::collections::BTreeMap<TrackId, (u8, u8)> {
        self.project
            .tracks
            .iter()
            .filter_map(|track| {
                let usable = self.singer_voice_range(track.id)?.range.usable?;
                Some((track.id, usable))
            })
            .collect()
    }

    /// Captures a range probe of a voice a worker has loaded, for its speakers by name, or for
    /// every speaker when `speakers` is `None`.
    pub fn begin_voice_range_measure(
        &self,
        voice: &SingerVoiceLoadResult,
        speakers: Option<&[String]>,
    ) -> Result<crate::voice_ranges::VoiceRangeJob, SessionError> {
        range_job(&voice.path, &voice.loaded, speakers)
    }

    /// Measures a voice file's range for its speakers by name, or every speaker, and keeps the
    /// answers in the installation's book. The synchronous door, for a CLI or a test; a window
    /// takes [`Self::begin_voice_range_measure`] to a worker instead.
    pub fn measure_voice_range(
        &mut self,
        file: &Path,
        speakers: Option<&[String]>,
    ) -> Result<Vec<crate::voice_ranges::VoiceRangeEntry>, SessionError> {
        let loaded = self.loaded_voice_at(file)?;
        let job = range_job(file, &loaded, speakers)?;
        let entries = job
            .run(&AtomicBool::new(false))?
            .ok_or(auris_singer::SingError::Cancelled)?;
        self.keep_voice_ranges(entries.clone())?;
        Ok(entries)
    }

    /// Keeps measured ranges, replacing earlier measurements of the same voices and speakers.
    pub fn keep_voice_ranges(
        &mut self,
        entries: Vec<crate::voice_ranges::VoiceRangeEntry>,
    ) -> Result<(), SessionError> {
        self.voice_ranges.keep(entries)
    }

    /// Sings a voice file's timbre probe for its speakers by name, or every speaker. The
    /// synchronous door, for a CLI or a test; the voice map runs
    /// [`crate::voice_timbres::VoiceMapJob`] on a worker instead.
    pub fn sing_voice_timbre_probe(
        &mut self,
        file: &Path,
        speakers: Option<&[String]>,
    ) -> Result<Vec<crate::voice_timbres::VoiceProbe>, SessionError> {
        let loaded = self.loaded_voice_at(file)?;
        let job = timbre_job(file, &loaded, speakers, crate::voice_timbres::probe_notes())?;
        Ok(job
            .sing(&AtomicBool::new(false))?
            .ok_or(auris_singer::SingError::Cancelled)?)
    }
}

/// A timbre probe of a loaded voice. The probe names the voice by its absolute path: it is
/// sung and thrown away, never saved in a project.
/// A range probe of a loaded voice, for its speakers by name or every speaker. The voice is named
/// by its absolute path: the probe is sung, never saved, so where a document would keep it does
/// not matter.
fn range_job(
    file: &Path,
    loaded: &LoadedVoice,
    speakers: Option<&[String]>,
) -> Result<crate::voice_ranges::VoiceRangeJob, SessionError> {
    let chosen = probe_speakers(file, loaded, speakers, crate::voice_ranges::MAX_SPEAKERS)?;
    Ok(crate::voice_ranges::VoiceRangeJob {
        voice: file.to_path_buf(),
        model: Arc::clone(&loaded.model),
        singer: SingerVoice {
            path: AssetPath::external(file),
            name: voice_name(&loaded.info, file),
            consonants: None,
            levels: None,
            speaker: None,
        },
        frame_hop: loaded.info.hop_seconds(),
        sources: loaded.capabilities.curves,
        sample_rate: loaded.info.sample_rate,
        speakers: chosen,
    })
}

fn timbre_job(
    file: &Path,
    loaded: &LoadedVoice,
    speakers: Option<&[String]>,
    notes: Vec<(u8, &'static str)>,
) -> Result<crate::voice_timbres::VoiceTimbreJob, SessionError> {
    let chosen = probe_speakers(
        file,
        loaded,
        speakers,
        crate::voice_timbres::MAX_MAPPED_VOICES,
    )?;
    Ok(crate::voice_timbres::VoiceTimbreJob {
        voice: file.to_path_buf(),
        model: Arc::clone(&loaded.model),
        singer: SingerVoice {
            path: AssetPath::external(file),
            name: voice_name(&loaded.info, file),
            consonants: None,
            levels: None,
            speaker: None,
        },
        frame_hop: loaded.info.hop_seconds(),
        sources: loaded.capabilities.curves,
        sample_rate: loaded.info.sample_rate,
        speakers: chosen,
        notes,
    })
}

/// The speakers a probe sings, by position and name: those named, or every one the voice
/// offers. A voice with no speaker list has one speaker, its default.
fn probe_speakers(
    file: &Path,
    loaded: &LoadedVoice,
    speakers: Option<&[String]>,
    limit: usize,
) -> Result<Vec<(u32, String)>, SessionError> {
    let offered = loaded.info.speakers();
    let chosen: Vec<(u32, String)> = match speakers {
        Some(names) => names
            .iter()
            .map(|name| Ok((speaker_id(&loaded.info, Some(name))?, name.clone())))
            .collect::<Result<_, SessionError>>()?,
        None if offered.is_empty() => vec![(0, voice_name(&loaded.info, file))],
        None => offered
            .iter()
            .enumerate()
            .map(|(index, name)| (index as u32, name.clone()))
            .collect(),
    };
    if chosen.is_empty() || chosen.len() > limit {
        return Err(SessionError::TooManyRangeSpeakers {
            limit,
            offered: offered.len().max(1),
        });
    }
    Ok(chosen)
}

impl Session {
    /// The loaded model behind a plan's voice, for rendering on a caller's thread.
    pub fn voice_model_at(&mut self, file: &Path) -> Result<Arc<Mutex<VoiceModel>>, SessionError> {
        Ok(self.loaded_voice_at(file)?.model)
    }

    fn loaded_voice_at(&mut self, file: &Path) -> Result<LoadedVoice, SessionError> {
        self.loaded_voice_at_with_access(file, VoicePathAccess::Explicit)
    }

    fn loaded_voice_at_with_access(
        &mut self,
        file: &Path,
        access: VoicePathAccess,
    ) -> Result<LoadedVoice, SessionError> {
        let checked_file = voice_entry_for_access(file, access)?;
        self.invalidate_voice_load(file);
        let stamp = voice_stamp(&checked_file);
        if let Some(loaded) = self.voices.get(file)
            && stamp.is_some()
            && stamp == loaded.stamp
            && (matches!(access, VoicePathAccess::Explicit) || loaded.automatic_access_safe)
        {
            return Ok(loaded.clone());
        }
        let model = match access {
            VoicePathAccess::Explicit => VoiceModel::load(&checked_file, self.acceleration),
            VoicePathAccess::Automatic => {
                VoiceModel::load_for_automatic_access(&checked_file, self.acceleration)
            }
        }?;
        let loaded = loaded_voice(model, stamp);
        if loaded.stamp.is_some() {
            self.voices.insert(file.to_path_buf(), loaded.clone());
        }
        Ok(loaded)
    }

    fn invalidate_voice_load(&mut self, file: &Path) {
        self.voice_load_generations
            .entry(file.to_path_buf())
            .and_modify(|generation| *generation = generation.wrapping_add(1))
            .or_insert(1);
    }

    /// Chooses where singer voices run their inference, from now on.
    ///
    /// Not an edit, for [`Self::set_japanese_dictionary`]'s reason: which processor a machine
    /// sings on is a fact about the machine, and an Undo that moved a render to the CPU would
    /// be a surprise. Changing it drops every cached model, so the very next render loads the
    /// voice the new way; a render already in flight keeps the model it holds and finishes as
    /// it started.
    pub fn set_singer_acceleration(&mut self, acceleration: auris_singer::Acceleration) {
        if self.acceleration == acceleration {
            return;
        }
        self.acceleration = acceleration;
        self.voices.clear();
    }

    /// Where singer voices run their inference.
    pub fn singer_acceleration(&self) -> auris_singer::Acceleration {
        self.acceleration
    }

    /// Captures a rendered singer take's filesystem landing for a worker thread.
    pub fn begin_singer_landing(&self, plan: &SingPlan) -> Result<SingerLandingJob, SessionError> {
        self.require_singer(plan.track)?;
        let folder = self
            .project_folder()
            .expect("every session has a working folder")
            .to_path_buf();
        let track_name = self
            .project
            .track(plan.track)
            .map(|track| track.name.clone())
            .unwrap_or_else(|| "Singer".to_string());
        Ok(SingerLandingJob {
            input_sha256: {
                use sha2::Digest;
                hex::encode(sha2::Sha256::digest(
                    serde_json::to_vec(&(
                        "auris-singing-input-v1",
                        &plan.frames,
                        &plan.score,
                        plan.speaker,
                        plan.seed,
                        plan.sample_rate,
                    ))
                    .map_err(|e| auris_singer::SingError::Inference(e.to_string()))?,
                ))
            },
            owner: Arc::clone(&self.registry),
            revision: self.revision,
            folder,
            project_rate: self.project.sample_rate,
            track: plan.track,
            track_name,
            fingerprint: plan.fingerprint,
            seed: plan.seed,
            sample_rate: plan.sample_rate,
            frame_hop: plan.frames.hop_seconds,
            frame_count: plan.frames.len(),
        })
    }

    /// Writes a rendered take to disk and into the document, replacing any previous take.
    ///
    /// Everything that can fail — the file, the read-back through the importer — happens before
    /// anything is recorded, so a full disk costs no undo step. The waveform lands in `Audio/`
    /// under the track's name exactly as a recorded take would, is registered as an ordinary
    /// audio source (so reopening the project reloads it with everything else), and the previous
    /// take's source entry goes with the take that owned it; its file stays, as every replaced
    /// take's file does. One edit, one undo step. Answers with the seconds the take holds.
    pub fn land_singer_take(
        &mut self,
        plan: &SingPlan,
        samples: &[f32],
    ) -> Result<f64, SessionError> {
        self.land_singer_render(
            plan,
            &auris_singer::SingingRender {
                provenance: None,
                samples: samples.to_vec(),
                backend_pitch: None,
            },
        )
    }

    /// Saves the audio and backend pitch together as one undoable singer take.
    pub fn land_singer_render(
        &mut self,
        plan: &SingPlan,
        render: &auris_singer::SingingRender,
    ) -> Result<f64, SessionError> {
        validate_landing_pitch(plan, render.backend_pitch.as_ref())?;
        let landed = self
            .begin_singer_landing(plan)?
            .run(render.clone(), &AtomicBool::new(false))?
            .expect("an uncancelled singer landing returns a result");
        self.continue_singer_landing(landed)?
            .ok_or_else(|| auris_singer::SingError::Cancelled.into())
    }

    /// Publishes and records a worker-prepared take if the document is still its owner.
    pub fn continue_singer_landing(
        &mut self,
        result: SingerLandingResult,
    ) -> Result<Option<f64>, SessionError> {
        if !Arc::ptr_eq(&self.registry, &result.owner)
            || self.revision != result.revision
            || self.project_folder() != Some(result.folder.as_path())
            || self
                .singer_input_fingerprint_with_seed(result.track, result.seed)
                .ok()
                != Some(result.fingerprint)
        {
            return Ok(None);
        }
        let SingerLandingResult {
            provenance,
            track,
            fingerprint,
            seed,
            backend_pitch,
            file_name,
            inside,
            byte_size,
            buffer,
            staged,
            ..
        } = result;
        staged.publish_noclobber()?;
        let seconds = buffer.frame_count() as f64 / buffer.sample_rate();

        self.record(Edit::Sing);
        let previous = self
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
            .and_then(|singer| singer.take.take());
        if let Some(previous) = previous {
            self.project.audio_sources.remove(&previous.source);
        }
        let stem = Path::new(&file_name)
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or(file_name.clone());
        let source = self.project.add_audio_source(
            stem,
            AssetPath::inside(&inside),
            buffer.frame_count() as u64,
            buffer.sample_rate(),
            buffer.channel_count(),
        );
        if let Some(source) = self.project.audio_sources.get_mut(&source) {
            source.byte_size = byte_size;
        }
        if let Some(singer) = self
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
        {
            singer.take = Some(SingerTake {
                provenance: Some(provenance),
                source,
                fingerprint,
                seed,
                backend_pitch,
            });
        }
        self.install_source(source, std::sync::Arc::new(buffer));
        self.prune_sources();
        self.invalidate_graph();
        Ok(Some(seconds))
    }

    /// Whether a singer track's take still matches its notes.
    ///
    /// Playback uses the take regardless — a voice someone chose should not fall back to the
    /// formant preview the moment a word is edited — so this is how a frontend knows to say
    /// "behind the score" and offer to sing again. Cheap enough to ask on an edit, not meant
    /// for every paint: it renders the track's frames to compare fingerprints.
    pub fn singer_take_state(&self, track: TrackId) -> Result<SingerTakeState, SessionError> {
        let singer = self.require_singer(track)?;
        let Some(take) = &singer.take else {
            return Ok(SingerTakeState::Absent);
        };
        if singer.voice.is_none() {
            // The voice was taken away after the take was rendered; whatever the notes say now,
            // nothing could render them again unchanged.
            return Ok(SingerTakeState::Behind);
        }
        match self.singer_input_fingerprint(track)? == take.fingerprint {
            true => Ok(SingerTakeState::Current),
            false => Ok(SingerTakeState::Behind),
        }
    }

    /// Identifies the track's current synthesis inputs without loading or locking its model.
    pub fn singer_input_fingerprint(&self, track: TrackId) -> Result<u64, SessionError> {
        let singer = self.require_singer(track)?;
        let seed = singer.take.as_ref().map_or(0, |take| take.seed);
        self.singer_input_fingerprint_with_seed(track, seed)
    }

    fn singer_input_fingerprint_with_seed(
        &self,
        track: TrackId,
        seed: u64,
    ) -> Result<u64, SessionError> {
        let singer = self.require_singer(track)?;
        let voice = singer
            .voice
            .as_ref()
            .ok_or(SessionError::NoVoice(track.0))?;
        let frames = self.render_singer_frames(singer);
        let score = render_score(singer, &self.project.tempo_map, &self.project.tuning);
        Ok(take_fingerprint(
            &frames,
            &score,
            &voice.path,
            voice.speaker.as_deref(),
            seed,
        ))
    }

    fn require_phoneme_support(&self, clip: ClipId, timing: bool) -> Result<(), SessionError> {
        let (track, _) = self
            .project
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        // Note edits also apply to ordinary MIDI tracks, where phonemes can be authored before
        // the material is moved to a singer. Only a selected backend can limit the operation.
        let Some(singer) = self
            .project
            .track(track)
            .and_then(|track| track.kind.as_singer())
        else {
            return Ok(());
        };
        let Some(voice) = &singer.voice else {
            return Ok(());
        };
        let capabilities = BackendKind::from_path(voice.path.as_stored())
            .map(BackendKind::capabilities)
            .unwrap_or_default();
        if if timing {
            capabilities.phoneme_timing
        } else {
            capabilities.manual_phonemes
        } {
            return Ok(());
        }
        Err(auris_singer::SingError::Unsupported {
            backend: "VOICEVOX",
            reason: if timing {
                "manual phoneme timing"
            } else {
                "manual IPA pronunciation"
            }
            .into(),
        }
        .into())
    }

    /// The note, or the error naming what was missing — asked before an edit is recorded.
    fn require_note(&self, clip: ClipId, index: usize) -> Result<(), SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        match index < target.notes.len() {
            true => Ok(()),
            false => Err(SessionError::UnknownNote {
                clip: clip.0,
                index,
            }),
        }
    }

    /// The singer track, or the error saying what the track actually is.
    fn require_singer(&self, track: TrackId) -> Result<&auris_core::SingerTrack, SessionError> {
        let found = self
            .project
            .track(track)
            .ok_or(SessionError::UnknownTrack(track.0))?;
        found
            .kind
            .as_singer()
            .ok_or_else(|| SessionError::WrongTrackKind {
                id: track.0,
                actual: found.kind.label(),
                expected: "a singer track",
            })
    }
}

fn loaded_voice(model: VoiceModel, stamp: Option<VoiceStamp>) -> LoadedVoice {
    let automatic_access_safe = model.automatic_access_safe();
    LoadedVoice {
        catalog_version: None,
        stamp,
        info: Arc::new(model.info().clone()),
        backend: model.backend_kind(),
        capabilities: model.capabilities(),
        automatic_access_safe,
        model: Arc::new(Mutex::new(model)),
    }
}

fn expand_voicevox_singers(model: &mut VoiceModel, access: VoicePathAccess) -> Option<String> {
    // Only explicit user-driven loads may contact a live VOICEVOX Engine; automatic/agent
    // background loads must stay offline and read only the manifest's saved styles.
    if !matches!(access, VoicePathAccess::Explicit) {
        return None;
    }
    let (url, preferred_query_id) = if model.uses_voicevox_core() {
        ("voicevox://local", model.voicevox_style_ids(0)?.0)
    } else {
        model.voicevox_connection()?
    };
    let catalog = crate::voice_setup::fetch_voicevox_catalog(url).ok()?;
    let extra = catalog
        .all_speaker_choices(preferred_query_id, None)
        .into_iter()
        .map(|choice| (choice.name, choice.query_style_id, choice.decode_style_id))
        .collect();
    model.merge_voicevox_styles(extra);
    Some(catalog.version)
}

impl SingerVoiceLoadJob {
    // An unchanged manifest says nothing about the Engine's current styles.
    pub(crate) fn for_map(mut self) -> Self {
        if matches!(self.access, VoicePathAccess::Explicit)
            && crate::library::voice_source_kind(&self.path)
                == Some(crate::VoiceSourceKind::Voicevox)
        {
            self.cached = None;
        }
        self
    }

    pub(crate) fn entry_path(&self) -> Result<Cow<'_, Path>, SessionError> {
        voice_entry_for_access(&self.path, self.access)
    }

    /// Loads or revalidates the captured voice without blocking the session thread.
    pub fn run(
        self,
        cancelled: &AtomicBool,
    ) -> Result<Option<SingerVoiceLoadResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let checked_path = voice_entry_for_access(&self.path, self.access)?;
        let stamp = voice_stamp(&checked_path);
        let loaded = match self.cached {
            Some(cached)
                if stamp.is_some()
                    && stamp == cached.stamp
                    && (matches!(self.access, VoicePathAccess::Explicit)
                        || cached.automatic_access_safe) =>
            {
                cached
            }
            _ => {
                let mut model = match self.access {
                    VoicePathAccess::Explicit => VoiceModel::load(&checked_path, self.acceleration),
                    VoicePathAccess::Automatic => {
                        VoiceModel::load_for_automatic_access(&checked_path, self.acceleration)
                    }
                }?;
                let version = expand_voicevox_singers(&mut model, self.access);
                let mut loaded = loaded_voice(model, stamp);
                loaded.catalog_version = version;
                loaded
            }
        };
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(SingerVoiceLoadResult {
            owner: self.owner,
            revision: self.revision,
            generation: self.generation,
            path: self.path,
            acceleration: self.acceleration,
            access: self.access,
            loaded,
        }))
    }
}

impl SingerVoiceLoadResult {
    pub(crate) fn map_selection(&self, remaining: usize) -> Option<Vec<String>> {
        (self.loaded.info.n_speakers as usize > remaining).then(|| {
            let mut names = self.loaded.info.speakers();
            names.truncate(remaining);
            names
        })
    }

    pub(crate) fn catalog_version(&self) -> Option<&str> {
        self.loaded.catalog_version.as_deref()
    }

    /// Checks the loaded LeapSinger acoustic model and vocoder on a worker thread.
    /// A busy model is left alone. No take is created and no song audio is used.
    pub fn check_leapsinger(&self) -> Result<crate::LeapSingerCheck, crate::VoiceSetupError> {
        let mut model = self.loaded.model.try_lock().map_err(|_| {
            crate::VoiceSetupError::Invalid("The singer model is unavailable or busy".into())
        })?;
        crate::voice_setup::check_leapsinger_model(&mut model)
    }

    /// Resolved voice path this lease loaded and validated.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loaded model for inference on the caller's worker thread.
    pub fn model(&self) -> Arc<Mutex<VoiceModel>> {
        Arc::clone(&self.loaded.model)
    }

    /// Resolves a saved speaker name against the already-loaded model metadata.
    pub fn speaker_id(&self, speaker: Option<&str>) -> Result<u32, SessionError> {
        speaker_id(&self.loaded.info, speaker)
    }

    /// The voice's display name, as a track header shows it.
    pub fn voice_name(&self) -> String {
        voice_name(&self.loaded.info, &self.path)
    }

    /// A timbre probe of this voice for its speakers by name, or every speaker, singing
    /// `notes` as `(pitch, syllable)`. Needs no session: the map worker builds its probes here.
    pub fn timbre_job(
        &self,
        speakers: Option<&[String]>,
        notes: Vec<(u8, &'static str)>,
    ) -> Result<crate::voice_timbres::VoiceTimbreJob, SessionError> {
        timbre_job(&self.path, &self.loaded, speakers, notes)
    }

    /// A range probe of this voice for its speakers by name, or every speaker. Needs no
    /// session: the range scan builds its probes on the worker that loaded the voice.
    pub fn range_job(
        &self,
        speakers: Option<&[String]>,
    ) -> Result<crate::voice_ranges::VoiceRangeJob, SessionError> {
        range_job(&self.path, &self.loaded, speakers)
    }
}

/// A detached single-note audition. Rendering does not commit a take or change the song.
pub struct SungPreviewJob {
    frames: SingerFrames,
    score: SingerScore,
    seed: u64,
}

impl SungPreviewJob {
    /// Run on a worker thread and return mono samples at the voice model's native rate.
    pub fn run(
        self,
        model: Arc<Mutex<VoiceModel>>,
        speaker: u32,
    ) -> Result<(Vec<f32>, f64), String> {
        let mut model = model
            .lock()
            .map_err(|_| "Voice model unavailable".to_owned())?;
        let rate = f64::from(model.info().sample_rate);
        model
            .sing_score(&self.frames, &self.score, speaker, self.seed)
            .map(|samples| (samples, rate))
            .map_err(|error| error.to_string())
    }
}

impl SingerLandingJob {
    /// Renders and stages a take on a worker with the same cancellation boundaries for each GUI.
    pub fn render(
        self,
        plan: &SingPlan,
        model: &Mutex<VoiceModel>,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<Option<SingerLandingResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let render = model
            .lock()
            .expect("no thread panics holding a voice")
            .sing_render_with(
                &plan.frames,
                &plan.score,
                plan.speaker,
                plan.seed,
                |done, total| {
                    progress(done, total);
                    !cancelled.load(Ordering::Relaxed)
                },
            )?;
        self.run(render, cancelled)
    }

    /// Encodes and imports the take through a private sibling without changing the destination.
    pub fn run(
        self,
        render: auris_singer::SingingRender,
        cancelled: &AtomicBool,
    ) -> Result<Option<SingerLandingResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        validate_landing_pitch_geometry(
            self.frame_hop,
            self.frame_count,
            render.backend_pitch.as_ref(),
        )?;
        let audio_dir = self.folder.join(auris_io::AUDIO_DIR);
        std::fs::create_dir_all(&audio_dir)
            .map_err(|error| auris_io::IoError::from_fs(&audio_dir, error))?;
        let file_name = super::record::take_file_name(&self.folder, &self.track_name);
        let inside = PathBuf::from(auris_io::AUDIO_DIR).join(&file_name);
        let path = self.folder.join(&inside);
        let mut provenance = render.provenance.unwrap_or_else(|| {
            Box::new(auris_core::synthesis::SynthesisProvenance {
                schema_version: 1,
                identity: auris_core::synthesis::SynthesisIdentity {
                    backend: "unknown".into(),
                    ..Default::default()
                },
                seed: self.seed,
                ..Default::default()
            })
        });
        // Bind persisted evidence to the actual landing input and output even for external callers.
        provenance.input_sha256 = self.input_sha256;
        provenance.seed = self.seed;
        provenance
            .settings
            .insert("sample_rate".into(), self.sample_rate.to_string());
        provenance.settings.insert(
            "sample_encoding".into(),
            "mono_float32_little_endian".into(),
        );
        {
            use sha2::Digest;
            let mut hash = sha2::Sha256::new();
            for sample in &render.samples {
                hash.update(sample.to_le_bytes());
            }
            provenance.output_audio_sha256 = hex::encode(hash.finalize());
        }
        let buffer = AudioBuffer::from_planar(vec![render.samples], f64::from(self.sample_rate))?;
        let settings = auris_io::AudioExportSettings::from(auris_io::WavExportSettings {
            sample_rate: self.sample_rate,
            ..auris_io::WavExportSettings::default()
        });
        let mut writer = auris_io::AudioExportWriter::create(
            &path,
            buffer.channel_count(),
            buffer.frame_count(),
            &settings,
        )?;
        writer.write(&buffer)?;
        let staged = writer.finish_staged()?;
        {
            use sha2::Digest;
            use std::io::Read;
            let mut file = std::fs::File::open(staged.staged_path())
                .map_err(|e| auris_io::IoError::from_fs(staged.staged_path(), e))?;
            let mut hash = sha2::Sha256::new();
            let mut bytes = [0u8; 65536];
            loop {
                let count = file
                    .read(&mut bytes)
                    .map_err(|e| auris_io::IoError::from_fs(staged.staged_path(), e))?;
                if count == 0 {
                    break;
                }
                hash.update(&bytes[..count]);
            }
            provenance.output_wav_sha256 = Some(hex::encode(hash.finalize()));
        }
        // `import_audio_file` allocates the project-rate buffer. Release the model-rate render
        // first so a take near the shared decoded-audio ceiling cannot transiently retain two
        // complete copies (plus the resampler's working storage) on this worker.
        drop(buffer);
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }

        // Decode the final encoded bytes before publishing, exactly as a recorded take is read
        // back. The engine receives the project-rate version, not the voice's native rate.
        let imported = auris_io::import_audio_file(staged.staged_path(), self.project_rate)?;
        let byte_size = staged.byte_size()?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(SingerLandingResult {
            provenance,
            owner: self.owner,
            revision: self.revision,
            folder: self.folder,
            track: self.track,
            fingerprint: self.fingerprint,
            seed: self.seed,
            backend_pitch: render.backend_pitch,
            file_name,
            inside,
            byte_size,
            buffer: imported,
            staged,
        }))
    }
}

fn validate_landing_pitch(
    plan: &SingPlan,
    pitch: Option<&auris_core::SingerPitch>,
) -> Result<(), SessionError> {
    validate_landing_pitch_geometry(plan.frames.hop_seconds, plan.frames.len(), pitch)
}

fn validate_landing_pitch_geometry(
    frame_hop: f64,
    frame_count: usize,
    pitch: Option<&auris_core::SingerPitch>,
) -> Result<(), SessionError> {
    if pitch.is_some_and(|pitch| {
        !pitch.hop_seconds.is_finite()
            || pitch.hop_seconds <= 0.0
            || pitch.hop_seconds != frame_hop
            || pitch.hz.len() != frame_count
            || pitch.hz.iter().any(|hz| !hz.is_finite() || *hz < 0.0)
    }) {
        return Err(
            auris_singer::SingError::Inference("invalid rendered pitch frame grid".into()).into(),
        );
    }
    Ok(())
}

fn read_singer_frames_source(
    path: &Path,
    limit: usize,
    after_metadata: impl FnOnce(),
) -> Result<Vec<u8>, SessionError> {
    let file = File::open(path)
        .map_err(|error| SessionError::Io(auris_io::IoError::from_fs(path, error)))?;
    let metadata_len = file
        .metadata()
        .map_err(|error| SessionError::Io(auris_io::IoError::from_fs(path, error)))?
        .len();
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    if metadata_len > limit_u64 {
        return Err(singer_frames_file_too_large(path, metadata_len, limit));
    }

    after_metadata();

    let capacity = usize::try_from(metadata_len).unwrap_or(limit).min(limit);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity).map_err(|error| {
        SessionError::Io(auris_io::IoError::from_fs(
            path,
            std::io::Error::new(
                std::io::ErrorKind::OutOfMemory,
                format!("could not reserve {capacity} bytes for singer frames: {error}"),
            ),
        ))
    })?;
    file.take(limit_u64.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| SessionError::Io(auris_io::IoError::from_fs(path, error)))?;
    if bytes.len() > limit {
        return Err(singer_frames_file_too_large(
            path,
            bytes.len() as u64,
            limit,
        ));
    }
    Ok(bytes)
}

fn singer_frames_file_too_large(path: &Path, observed: u64, limit: usize) -> SessionError {
    SessionError::SingerFramesFileTooLarge {
        path: path.to_path_buf(),
        observed,
        limit: limit as u64,
    }
}

fn validate_singer_frame_limits(frames: &SingerFrames) -> Result<(), SessionError> {
    validate_singer_frame_limits_with(
        frames,
        MAX_SINGER_FRAMES,
        MAX_SINGER_FRAME_INVENTORY,
        MAX_SINGER_FRAME_TOKEN_BYTES,
    )
}

fn validate_singer_frame_limits_with(
    frames: &SingerFrames,
    max_frames: usize,
    max_inventory: usize,
    max_token_bytes: usize,
) -> Result<(), SessionError> {
    if frames.len() > max_frames {
        return Err(SessionError::SingerFramesLimit {
            field: "frame count",
            observed: frames.len(),
            limit: max_frames,
        });
    }
    if frames.inventory.len() > max_inventory {
        return Err(SessionError::SingerFramesLimit {
            field: "phoneme inventory",
            observed: frames.inventory.len(),
            limit: max_inventory,
        });
    }
    if let Some(token) = frames
        .inventory
        .iter()
        .find(|token| token.len() > max_token_bytes)
    {
        return Err(SessionError::SingerFramesLimit {
            field: "phoneme token bytes",
            observed: token.len(),
            limit: max_token_bytes,
        });
    }
    Ok(())
}

impl SingerFramesExportJob {
    /// Renders, serialises, and stages the captured singer frames with cancellation boundaries.
    pub fn run(
        self,
        cancelled: &AtomicBool,
    ) -> Result<Option<SingerFramesExportResult>, SessionError> {
        self.run_before_commit(cancelled, || {})
    }

    fn run_before_commit(
        self,
        cancelled: &AtomicBool,
        before_commit: impl FnOnce(),
    ) -> Result<Option<SingerFramesExportResult>, SessionError> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let frames = auris_vocal::render_frames_with_sources(
            &self.singer,
            &self.tempo_map,
            &self.tuning,
            self.sources,
        );
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let frame_count = frames.len();
        let text = serde_json::to_string(&frames)
            .map_err(|error| SessionError::Io(auris_io::IoError::Json(error)))?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let staged = auris_io::stage_file_bytes(&self.path, text.as_bytes())?;
        before_commit();
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Some(SingerFramesExportResult {
            owner: self.owner,
            revision: self.revision,
            path: self.path,
            frames: frame_count,
            staged,
        }))
    }
}

/// Everything a render needs, checked and gathered by [`Session::sing_plan`].
///
/// Owns its frames so a worker thread can hold it without borrowing the session: the window
/// keeps answering commands while the voice sings.
#[derive(Clone, Debug)]
pub struct SingPlan {
    /// The track the take will land on.
    pub track: TrackId,
    /// The frames the model will be fed, at the track's hop.
    pub frames: SingerFrames,
    /// The same timeline as lyric-bearing notes and rests for score-based backends.
    pub score: SingerScore,
    /// The resolved path of the model file.
    pub voice: PathBuf,
    /// The id of the speaker who sings, in the model's own numbering.
    pub speaker: u32,
    /// The seed pinning the render's random choices.
    pub seed: u64,
    /// What [`take_fingerprint`] said of exactly these inputs, stored into the landed take.
    pub fingerprint: u64,
    /// The rate the model sings at — the rate the take's file is written at.
    pub sample_rate: u32,
}

/// What [`Session::sing_frames`] wrote, and what it cost.
///
/// Serialisable so a frontend can hand the whole account to whatever asked for the file — a
/// measurement wants the timings beside the audio, and a number retyped from a status line is
/// a number retyped wrong.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct SungFrames {
    /// The voice's display name, from its card, or the file's stem where the card has none.
    pub voice: String,
    /// The speaker who sang, by the name the model gives the id.
    pub speaker: String,
    /// Seconds of audio the file holds.
    pub seconds: f64,
    /// The rate the file was written at — the model's own.
    pub sample_rate: u32,
    /// How many frames were sung.
    pub frames: usize,
    /// How many inferences the timeline was cut into.
    pub chunks: usize,
    /// Seconds spent opening the model, or zero when it was already open.
    pub load_seconds: f64,
    /// Seconds the model spent singing, the chunks together.
    pub render_seconds: f64,
    /// Whether the GPU provider was in the session when the last chunk was sung.
    pub on_gpu: bool,
}

/// The name a voice goes by in a document: its card's, or its file's where the card has none.
fn voice_name(info: &VoiceInfo, file: &Path) -> String {
    let card = info.display_name();
    match card.is_empty() {
        true => file
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "Voice".to_string()),
        false => card.to_string(),
    }
}

fn next_speaker_name<'a>(names: &'a [String], selected: Option<&str>) -> Option<&'a String> {
    if names.len() < 2 {
        return None;
    }
    let current = selected
        .and_then(|name| names.iter().position(|item| item == name))
        .unwrap_or(0);
    names.get((current + 1) % names.len())
}

/// The id a speaker's name has in a model, `None` being the first speaker.
///
/// One rule for every path that sings — the take, the audition, a frames file — so a name
/// the model does not know is refused the same way at each, naming what it does know.
fn speaker_id(info: &auris_singer::VoiceInfo, name: Option<&str>) -> Result<u32, SessionError> {
    match name {
        None => Ok(0),
        Some(name) => info
            .speaker_id(name)
            .ok_or_else(|| SessionError::NoSuchSpeaker {
                name: name.to_string(),
                offered: info.speakers(),
            }),
    }
}

/// How a singer track's take stands against its notes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SingerTakeState {
    /// No take has been rendered.
    Absent,
    /// The take was rendered from exactly what the track says now.
    Current,
    /// The notes, the voice or the seed have moved on since the take was rendered.
    Behind,
}

/// A finite ornament depth, clamped into the bend's own range.
fn ornament_depth(depth: f32) -> Result<f32, SessionError> {
    match depth.is_finite() {
        true => Ok(depth.clamp(0.0, BEND_LIMIT)),
        false => Err(SessionError::NotFinite(f64::from(depth))),
    }
}

/// A finite scoop or fall span, clamped between one frame and two seconds.
///
/// The floor is [`MIN_PHONEME_SECONDS`] for the pin's reason — narrower rounds to no frames
/// and reads as the drag refusing to work — and past two seconds the gesture is a slide the
/// bend curve draws better.
fn ornament_seconds(seconds: f64, frame_hop: f64) -> Result<f64, SessionError> {
    match seconds.is_finite() {
        true => Ok(seconds.clamp(frame_hop, 2.0)),
        false => Err(SessionError::NotFinite(seconds)),
    }
}

/// One number naming everything a render reads: the frames, score, voice, speaker and seed.
///
/// FNV-1a, written out the way [`auris_core::rng`] writes it and for the same reason: the value
/// is stored in project files, so it has to mean the same thing next year, and std's hashers
/// promise no such thing. Each variable-length part is preceded by its length so two adjacent
/// parts cannot trade bytes and hash the same.
pub fn take_fingerprint(
    frames: &SingerFrames,
    score: &SingerScore,
    voice: &AssetPath,
    speaker: Option<&str>,
    seed: u64,
) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    let mut eat = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(PRIME);
        }
    };
    eat(&seed.to_le_bytes());
    let speaker = speaker.unwrap_or("");
    eat(&(speaker.len() as u64).to_le_bytes());
    eat(speaker.as_bytes());
    let stored = voice.as_stored().to_string_lossy();
    eat(&(stored.len() as u64).to_le_bytes());
    eat(stored.as_bytes());
    eat(&frames.hop_seconds.to_le_bytes());
    eat(&(frames.inventory.len() as u64).to_le_bytes());
    for token in &frames.inventory {
        eat(&(token.len() as u64).to_le_bytes());
        eat(token.as_bytes());
    }
    eat(&(frames.phonemes.len() as u64).to_le_bytes());
    for id in &frames.phonemes {
        eat(&id.to_le_bytes());
    }
    for f0 in &frames.f0_hz {
        eat(&f0.to_le_bytes());
    }
    for energy in &frames.energy {
        eat(&energy.to_le_bytes());
    }
    if !frames.tension.is_empty() {
        eat(b"tension");
        eat(&(frames.tension.len() as u64).to_le_bytes());
        for tension in &frames.tension {
            eat(&tension.to_le_bytes());
        }
    }
    // Musical controls can be identical across different note boundaries. A score-based
    // backend still articulates those notes separately, so the score is an input of its own.
    eat(&(score.notes.len() as u64).to_le_bytes());
    for note in &score.notes {
        // Keep the fingerprint of ordinary notes stable. Pinned timing
        // can change the performance even for identical host frames.
        let flags = u8::from(note.key.is_some()) | (u8::from(note.timing_pinned) << 1);
        eat(&[flags, note.key.unwrap_or(0)]);
        eat(&note.frame_length.to_le_bytes());
        eat(&(note.lyric.len() as u64).to_le_bytes());
        eat(note.lyric.as_bytes());
    }
    hash
}

#[cfg(test)]
#[path = "singer_range_tests.rs"]
mod range_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{Scratch, session};
    use auris_core::time::Ticks;
    use auris_core::{Note, default_frame_hop};
    use std::fs::OpenOptions;
    use std::io::Write;

    /// Opt in with the real dictionary also used by auris-vocal's pronunciation test.
    /// The folder must be on the shipped search path; no settings override is applied here.
    #[test]
    fn the_shipped_dictionary_loads_at_startup_and_after_clearing_an_override() {
        let Some(expected) = std::env::var_os("AURIS_JAPANESE_DICTIONARY") else {
            return;
        };
        let expected = std::path::PathBuf::from(expected);
        let mut session =
            Session::new(crate::SessionOptions::headless().with_shipped_dictionary(true)).unwrap();
        for _ in 0..2 {
            let loaded = session
                .japanese_dictionary()
                .expect("the shipped dictionary loaded");
            assert_eq!(
                std::fs::canonicalize(loaded).unwrap(),
                std::fs::canonicalize(&expected).unwrap()
            );
            let measured = session.measure_lyrics("歌", auris_core::time::TimeSignature::new(4, 4));
            assert_eq!(
                measured.notes, 2,
                "kanji is read as う・た without a settings override"
            );
            assert_eq!(measured.lines, [Some(2)]);
            session.set_japanese_dictionary(None).unwrap();
        }
    }

    /// A session holding one singer track with one four-beat clip of `count` quarter notes.
    fn sung(count: usize) -> (crate::Session, TrackId, ClipId) {
        let mut session = session();
        let track = session.add_singer_track("Melody");
        let clip = session
            .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::from_beats(4.0))
            .expect("a singer track takes a note clip");
        for at in 0..count {
            session
                .add_note(
                    clip,
                    Note::new(60 + at as u8, Ticks::from_beats(at as f64), Ticks::QUARTER),
                )
                .unwrap();
        }
        (session, track, clip)
    }

    fn write_voicevox_fixture(path: &Path) {
        std::fs::write(
            path,
            r#"{
            "format_version": 1, "name": "Test voice", "url": "http://127.0.0.1:1",
            "styles": [
                {"name": "First", "query_style_id": 6000, "decode_style_id": 3001},
                {"name": "Second", "query_style_id": 6000, "decode_style_id": 3002}
            ]
        }"#,
        )
        .unwrap();
    }

    fn voicevox_fixture(scratch: &Scratch) -> PathBuf {
        let path = scratch.join("test.voicevox.json");
        write_voicevox_fixture(&path);
        path
    }

    fn create_directory_redirect(target: &Path, link: &Path) {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).unwrap();
        }
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "could not create the junction fixture: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn remove_directory_redirect(link: &Path) {
        #[cfg(unix)]
        std::fs::remove_file(link).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(link).unwrap();
    }

    fn redirected_voicevox_fixture(scratch: &Scratch) -> (PathBuf, PathBuf) {
        let target = scratch.join("target");
        let redirect = scratch.join("redirect");
        std::fs::create_dir(&target).unwrap();
        write_voicevox_fixture(&target.join("test.voicevox.json"));
        create_directory_redirect(&target, &redirect);
        let entry = redirect.join("test.voicevox.json");
        (entry, redirect)
    }

    #[test]
    fn backend_pitch_follows_the_take_through_edits_undo_and_reopening() {
        let scratch = Scratch::new("backend-pitch");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, clip) = sung(2);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let plan = session.sing_plan(track, Some(7)).unwrap();
        let pitch = auris_core::SingerPitch {
            hop_seconds: plan.frames.hop_seconds,
            hz: (0..plan.frames.len())
                .map(|i| if i % 3 == 0 { 0.0 } else { 443.0 })
                .collect(),
        };
        let render = auris_singer::SingingRender {
            provenance: Some(Box::new(auris_core::synthesis::SynthesisProvenance {
                schema_version: 1,
                identity: auris_core::synthesis::SynthesisIdentity {
                    backend: "voicevox".into(),
                    model: auris_core::synthesis::SynthesisComponent {
                        id: auris_core::synthesis::IdentityEvidence::new(
                            Some("server-model-a"),
                            auris_core::synthesis::EvidenceSource::ServerDeclaration,
                        ),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            })),
            samples: vec![0.0; plan.frames.len() * 256],
            backend_pitch: Some(pitch.clone()),
        };
        session.land_singer_render(&plan, &render).unwrap();
        assert_eq!(session.singer_backend_pitch(track), Some(&pitch));
        let provenance = session
            .require_singer(track)
            .unwrap()
            .take
            .as_ref()
            .unwrap()
            .provenance
            .clone()
            .unwrap();
        assert_eq!(provenance.identity.backend, "voicevox");
        assert_eq!(provenance.input_sha256.len(), 64);
        assert_eq!(provenance.output_audio_sha256.len(), 64);
        assert_eq!(provenance.output_wav_sha256.as_ref().unwrap().len(), 64);
        let mut next_render = render.clone();
        next_render
            .provenance
            .as_mut()
            .unwrap()
            .identity
            .model
            .id
            .value = Some("server-model-b".into());
        session.land_singer_render(&plan, &next_render).unwrap();
        assert_eq!(
            session
                .require_singer(track)
                .unwrap()
                .take
                .as_ref()
                .unwrap()
                .provenance
                .as_ref()
                .unwrap()
                .identity
                .model
                .id
                .value
                .as_deref(),
            Some("server-model-b")
        );
        session.undo();
        assert_eq!(
            session
                .require_singer(track)
                .unwrap()
                .take
                .as_ref()
                .unwrap()
                .provenance
                .as_ref(),
            Some(&provenance)
        );
        session.undo();
        assert!(session.singer_backend_pitch(track).is_none());
        session.redo();
        assert_eq!(session.singer_backend_pitch(track), Some(&pitch));
        session.transpose_notes(clip, &[0], 2).unwrap();
        assert!(session.singer_backend_pitch(track).is_none());
        session.undo();
        assert_eq!(session.singer_backend_pitch(track), Some(&pitch));
        session.set_singer_speaker(track, Some("Second")).unwrap();
        assert!(session.singer_backend_pitch(track).is_none());
        session.undo();
        let saved = session.save_as(&scratch.join("Pitch.auris")).unwrap();
        session.open(&saved.document).unwrap();
        assert_eq!(session.singer_backend_pitch(track), Some(&pitch));
        assert_eq!(
            session
                .require_singer(track)
                .unwrap()
                .take
                .as_ref()
                .unwrap()
                .provenance
                .as_ref(),
            Some(&provenance)
        );

        let manifest_path = scratch.join("take.manifest.json");
        let analysis: crate::live_agent::Command = serde_json::from_value(serde_json::json!({
            "action":"render", "destination":{"kind":"mix","path":scratch.join("take.analysis.wav")},
            "analysis":{"sample_rate":48000,"range":{"unit":"frames","start":0,"end":480},"manifest_path":manifest_path}
        })).unwrap();
        let cancelled = AtomicBool::new(false);
        let rendered = session
            .begin_agent_file_job(analysis)
            .unwrap()
            .run(&cancelled)
            .unwrap();
        session
            .continue_agent_file_job(rendered, &cancelled)
            .unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(manifest_path).unwrap()).unwrap();
        assert_eq!(
            manifest["singers"][0]["synthesis_provenance"],
            serde_json::to_value(&provenance).unwrap()
        );

        let take = session
            .require_singer(track)
            .unwrap()
            .take
            .as_ref()
            .unwrap();
        let mut legacy = serde_json::to_value(take).unwrap();
        legacy.as_object_mut().unwrap().remove("backend_pitch");
        let legacy: SingerTake = serde_json::from_value(legacy).unwrap();
        assert!(legacy.backend_pitch.is_none(), "old projects still load");

        let mut invalid = render;
        invalid.backend_pitch.as_mut().unwrap().hz.pop();
        let revision = session.revision();
        assert!(session.land_singer_render(&plan, &invalid).is_err());
        assert_eq!(session.revision(), revision);
        assert_eq!(session.singer_backend_pitch(track), Some(&pitch));
        session.land_singer_take(&plan, &[0.0; 256]).unwrap();
        assert!(
            session.singer_backend_pitch(track).is_none(),
            "waveform-only takes clear old pitch"
        );
    }

    #[test]
    fn stale_or_cancelled_landing_never_publishes_its_staged_take() {
        let scratch = Scratch::new("stale-singer-landing");
        let voice = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&voice)).unwrap();
        let plan = session.sing_plan(track, Some(3)).unwrap();
        let path = session
            .project_folder()
            .unwrap()
            .join(auris_io::AUDIO_DIR)
            .join(crate::session::record::take_file_name(
                session.project_folder().unwrap(),
                "Melody",
            ));

        let cancelled = AtomicBool::new(true);
        assert!(
            session
                .begin_singer_landing(&plan)
                .unwrap()
                .run(
                    auris_singer::SingingRender {
                        provenance: None,
                        samples: vec![0.0; 256],
                        backend_pitch: None,
                    },
                    &cancelled,
                )
                .unwrap()
                .is_none()
        );
        assert!(!path.exists());

        let staged = session
            .begin_singer_landing(&plan)
            .unwrap()
            .run(
                auris_singer::SingingRender {
                    provenance: None,
                    samples: vec![0.0; 256],
                    backend_pitch: None,
                },
                &AtomicBool::new(false),
            )
            .unwrap()
            .unwrap();
        assert!(!path.exists(), "worker work must remain private");
        session.add_singer_track("Newer edit");
        assert!(session.continue_singer_landing(staged).unwrap().is_none());
        assert!(!path.exists(), "stale completion published a take");
        assert!(session.require_singer(track).unwrap().take.is_none());
    }

    #[test]
    fn landing_loses_a_destination_race_without_replacing_the_winner() {
        let scratch = Scratch::new("racing-singer-landing");
        let voice = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&voice)).unwrap();
        let plan = session.sing_plan(track, Some(5)).unwrap();
        let staged = session
            .begin_singer_landing(&plan)
            .unwrap()
            .run(
                auris_singer::SingingRender {
                    provenance: None,
                    samples: vec![0.0; 256],
                    backend_pitch: None,
                },
                &AtomicBool::new(false),
            )
            .unwrap()
            .unwrap();
        let path = session.project_folder().unwrap().join(&staged.inside);
        let winner = b"another writer's take";
        std::fs::write(&path, winner).unwrap();

        match session.continue_singer_landing(staged) {
            Err(SessionError::Io(auris_io::IoError::ExportDestinationExists(existing))) => {
                assert_eq!(existing, path);
            }
            other => panic!("unexpected landing result: {other:?}"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), winner);
        assert!(session.require_singer(track).unwrap().take.is_none());
    }

    #[test]
    fn loaded_curve_capabilities_override_format_defaults_without_locking_inference() {
        let scratch = Scratch::new("model-curve-sources");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(2);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let model = session.voices[&path].model.clone();
        let _render_in_progress = model.lock().unwrap();
        let sources = auris_singer::CurveSources {
            pitch: auris_singer::CurveSource::Backend,
            energy: auris_singer::CurveSource::Host,
        };
        session.voices.get_mut(&path).unwrap().capabilities.curves = sources;
        let expected = auris_vocal::render_frames_with_sources(
            session.require_singer(track).unwrap(),
            &session.project.tempo_map,
            &session.project.tuning,
            sources,
        );
        assert_eq!(session.singer_capabilities(track).unwrap().curves, sources);
        assert_eq!(
            session
                .singer_voice_info(track)
                .unwrap()
                .unwrap()
                .capabilities
                .curves,
            sources
        );
        assert_eq!(session.singer_frames(track).unwrap(), expected);
        let plan = session.sing_plan(track, None).unwrap();
        assert_eq!(plan.frames, expected);
        assert_eq!(
            plan.fingerprint,
            session.singer_input_fingerprint(track).unwrap()
        );
        let preview = session
            .preview_note_frames(track, 69, &["a".into()])
            .unwrap();
        assert_eq!(
            preview.energy[0], 0.0,
            "host energy retains its attack envelope"
        );
    }

    #[test]
    fn voicevox_preview_and_take_use_engine_expression_controls() {
        let scratch = Scratch::new("voicevox-expression");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(2);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let singer = session.require_singer(track).unwrap();
        let expected = auris_vocal::render_expression_frames(
            singer,
            &session.project.tempo_map,
            &session.project.tuning,
        );
        assert_eq!(session.singer_frames(track).unwrap(), expected);
        let plan = session.sing_plan(track, None).unwrap();
        assert_eq!(plan.frames, expected);
        assert_eq!(
            plan.fingerprint,
            session.singer_input_fingerprint(track).unwrap()
        );
        let preview = session
            .preview_note_frames(track, 69, &["a".into()])
            .unwrap();
        assert!(
            preview.energy[0] > 0.0,
            "the Engine supplies the preview attack"
        );
    }

    #[test]
    fn voicevox_note_boundaries_invalidate_takes_even_when_control_frames_match() {
        let scratch = Scratch::new("voicevox-score-fingerprint");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, clip) = sung(1);
        session
            .add_note(clip, Note::new(60, Ticks::QUARTER, Ticks::QUARTER))
            .unwrap();
        session.set_note_lyric(clip, 0, "あ").unwrap();
        session.set_note_lyric(clip, 1, "あ").unwrap();
        session.set_singer_voice(track, Some(&path)).unwrap();
        let original = session.sing_plan(track, None).unwrap();
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .take = Some(SingerTake {
            provenance: None,
            backend_pitch: None,
            source: auris_core::SourceId(999),
            fingerprint: original.fingerprint,
            seed: original.seed,
        });
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Current
        );

        session.remove_notes(clip, &[1]).unwrap();
        session.resize_note(clip, 0, Ticks::QUARTER * 2).unwrap();
        let edited = session.sing_plan(track, None).unwrap();
        assert_eq!(
            original.frames, edited.frames,
            "identical held notes have the same pitch and expression controls"
        );
        assert_ne!(
            original.score, edited.score,
            "the Engine receives a new articulation"
        );
        assert_ne!(
            original.fingerprint, edited.fingerprint,
            "score boundaries must invalidate a take even when its control frames are unchanged"
        );
        assert_eq!(
            session.singer_input_fingerprint(track).unwrap(),
            edited.fingerprint
        );
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Behind
        );
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Current,
            "undo restores the score that the take sang"
        );
    }

    #[test]
    fn selecting_an_engine_singer_preserves_legacy_styles_and_survives_save_and_undo() {
        let scratch = Scratch::new("voicevox-catalog-selection");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        let other = session.add_singer_track("Other singer");
        session.set_singer_voice(track, Some(&path)).unwrap();
        session.set_singer_voice(other, Some(&path)).unwrap();
        session.set_singer_speaker(other, Some("Second")).unwrap();
        let old_model = session.singer_voice_model(track).unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        session.voices.clear();
        let before = session.revision();
        let connection = session.singer_voicevox_connection(track).unwrap();
        assert_eq!(connection.speaker, "First");
        assert_eq!(connection.query_style_id, 6000);
        assert_eq!(connection.decode_style_id, 3001);
        assert!(
            session.voices.is_empty(),
            "reading a catalogue snapshot cannot load a model"
        );
        assert_eq!(
            before,
            session.revision(),
            "discovery cannot edit the project"
        );
        assert_eq!(
            original,
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap()
        );

        let choice = VoicevoxSpeakerChoice {
            name: "ずんだもん / ノーマル".into(),
            query_style_id: 6000,
            decode_style_id: 3003,
        };
        // A worker can keep using the previous backend while the UI chooses a new speaker.
        let held = old_model.lock().unwrap();
        session
            .set_voicevox_speaker(track, &connection, &choice)
            .unwrap();
        drop(held);
        assert_eq!(session.singer_speaker(track).unwrap(), 2);
        assert_eq!(session.singer_speaker(other).unwrap(), 1);
        assert_eq!(
            session.singer_speakers(track).unwrap(),
            ["First", "Second", "ずんだもん / ノーマル"]
        );
        assert!(!Arc::ptr_eq(
            &old_model,
            &session.singer_voice_model(track).unwrap()
        ));
        let updated: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(updated["styles"][0], original["styles"][0]);
        assert_eq!(updated["styles"][1], original["styles"][1]);
        assert_eq!(updated["styles"][2]["decode_style_id"], 3003);
        let saved = session.save_as(&scratch.join("Song.auris")).unwrap();
        assert_eq!(session.sing_plan(track, None).unwrap().speaker, 2);
        let mut reopened = crate::session::fixtures::session();
        reopened.open(&saved.document).unwrap();
        assert_eq!(reopened.singer_speaker(track).unwrap(), 2);
        assert_eq!(reopened.singer_speaker(other).unwrap(), 1);
        session.undo();
        assert!(
            session
                .singer_voice(track)
                .unwrap()
                .unwrap()
                .speaker
                .is_none()
        );
        assert_eq!(session.singer_speaker(track).unwrap(), 0);
        assert_eq!(session.singer_speaker(other).unwrap(), 1);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            serde_json::to_vec_pretty(&updated).unwrap(),
            "undo leaves the added library entry available"
        );
    }

    #[test]
    fn stale_or_conflicting_engine_choices_cannot_change_the_document_or_connection() {
        let scratch = Scratch::new("voicevox-stale-catalog");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let original = std::fs::read(&path).unwrap();
        let connection = session.singer_voicevox_connection(track).unwrap();
        let choice = VoicevoxSpeakerChoice {
            name: "New singer / Normal".into(),
            query_style_id: 6000,
            decode_style_id: 3003,
        };
        let other = session.add_singer_track("Same connection");
        session.set_singer_voice(other, Some(&path)).unwrap();
        let revision = session.revision();
        assert!(
            session
                .set_voicevox_speaker(other, &connection, &choice)
                .is_err()
        );
        assert_eq!(session.revision(), revision);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        session.set_singer_speaker(track, Some("Second")).unwrap();
        let revision = session.revision();
        assert!(
            session
                .set_voicevox_speaker(track, &connection, &choice)
                .is_err()
        );
        assert_eq!(session.revision(), revision);
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let connection = session.singer_voicevox_connection(track).unwrap();
        let external_edit = [original.as_slice(), b"\n"].concat();
        std::fs::write(&path, &external_edit).unwrap();
        assert!(
            session
                .set_voicevox_speaker(track, &connection, &choice)
                .is_err()
        );
        assert_eq!(session.revision(), revision);
        assert_eq!(std::fs::read(&path).unwrap(), external_edit);

        let connection = session.singer_voicevox_connection(track).unwrap();
        for name in ["First", "  "] {
            let invalid = VoicevoxSpeakerChoice {
                name: name.into(),
                ..choice.clone()
            };
            assert!(
                session
                    .set_voicevox_speaker(track, &connection, &invalid)
                    .is_err()
            );
            assert_eq!(session.revision(), revision);
            assert_eq!(std::fs::read(&path).unwrap(), external_edit);
        }
        assert_eq!(
            session
                .singer_voice(track)
                .unwrap()
                .unwrap()
                .speaker
                .as_deref(),
            Some("Second")
        );
    }

    #[test]
    fn a_selected_catalog_pair_reaches_both_engine_endpoints() {
        use std::io::{Read, Write};
        let scratch = Scratch::new("voicevox-selected-engine-ids");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let path = voicevox_fixture(&scratch);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("127.0.0.1:1", &address.to_string());
        std::fs::write(&path, text).unwrap();
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let connection = session.singer_voicevox_connection(track).unwrap();
        session
            .set_voicevox_speaker(
                track,
                &connection,
                &VoicevoxSpeakerChoice {
                    name: "Engine singer / Soft".into(),
                    query_style_id: 6010,
                    decode_style_id: 3099,
                },
            )
            .unwrap();
        session.save_as(&scratch.join("Song.auris")).unwrap();
        let plan = session.sing_plan(track, None).unwrap();
        let worker = std::thread::spawn(move || {
            let mut paths = Vec::new();
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            for index in 0..2 {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                Instant::now() < deadline,
                                "Engine request {index} did not arrive"
                            );
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                        Err(error) => panic!("Engine test listener failed: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0; 4096];
                let header_end = loop {
                    let count = stream.read(&mut chunk).unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&chunk[..count]);
                    if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&bytes[..header_end]);
                paths.push(headers.split_whitespace().nth(1).unwrap().to_string());
                let length: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                while bytes.len() < header_end + length {
                    let read = stream.read(&mut chunk).unwrap();
                    assert!(read > 0);
                    bytes.extend_from_slice(&chunk[..read]);
                }
                let body = if index == 0 {
                    let request: serde_json::Value =
                        serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap();
                    let count: usize = request["notes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|note| note["frame_length"].as_u64().unwrap() as usize)
                        .sum();
                    serde_json::json!({"f0": vec![0.0; count], "volume": vec![0.0; count], "phonemes": [{"phoneme": "pau", "frame_length": count}]})
                        .to_string()
                } else {
                    "{}".into()
                };
                let status = if index == 0 {
                    "200 OK"
                } else {
                    "500 Test complete"
                };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
            paths
        });
        let model = session.singer_voice_model(track).unwrap();
        assert!(
            model
                .lock()
                .unwrap()
                .sing_score(&plan.frames, &plan.score, plan.speaker, plan.seed)
                .is_err()
        );
        assert_eq!(
            worker.join().unwrap(),
            [
                "/sing_frame_audio_query?speaker=6010",
                "/frame_synthesis?speaker=3099"
            ]
        );
    }

    #[test]
    fn speaker_commands_and_planning_do_not_wait_for_an_active_render() {
        let scratch = Scratch::new("voice-metadata-lock");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, clip) = sung(1);
        session.set_note_lyric(clip, 0, "か").unwrap();
        session.save_as(&scratch.join("Song.auris")).unwrap();
        session.set_singer_voice(track, Some(&path)).unwrap();
        let notes = session.midi_clip(clip).unwrap().notes.clone();
        let model = session.singer_voice_model(track).unwrap();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker_model = Arc::clone(&model);
        let worker = std::thread::spawn(move || {
            let _render = worker_model.lock().unwrap();
            locked_tx.send(()).unwrap();
            release_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .is_ok()
        });
        locked_rx.recv().unwrap();

        assert_eq!(session.singer_speakers(track).unwrap(), ["First", "Second"]);
        session.set_singer_speaker(track, Some("Second")).unwrap();
        assert_eq!(session.singer_speaker(track).unwrap(), 1);
        let info = session.singer_voice_info(track).unwrap().unwrap();
        assert_eq!(info.speaker.as_deref(), Some("Second"));
        assert_eq!(info.backend, BackendKind::Voicevox);
        let plan = session.sing_plan(track, None).unwrap();
        assert_eq!(plan.speaker, 1);
        assert_eq!(
            plan.fingerprint,
            session.singer_input_fingerprint(track).unwrap()
        );
        assert!(
            !session
                .preview_note_frames(track, 60, &["a".into()])
                .unwrap()
                .is_empty()
        );
        session.set_singer_voice(track, Some(&path)).unwrap();
        assert!(Arc::ptr_eq(
            &model,
            &session.singer_voice_model(track).unwrap()
        ));
        let released = release_tx.send(()).is_ok();
        let completed_without_timeout = worker.join().unwrap();
        assert!(
            released && completed_without_timeout,
            "metadata reads or switching waited for the render mutex"
        );
        assert_eq!(
            session.midi_clip(clip).unwrap().notes,
            notes,
            "switching preserves the notes and lyrics"
        );
    }

    #[test]
    fn reading_voice_details_does_not_open_a_cold_or_missing_model() {
        let (mut session, track, _) = sung(1);
        put_voice(&mut session, track);
        let voice = session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap();
        voice.path = AssetPath::external("/missing/cold.voicevox.json");
        let info = session.singer_voice_info(track).unwrap().unwrap();
        assert_eq!(info.backend, BackendKind::Voicevox);
        assert!(info.speakers.is_empty());
        assert!(info.speaker.is_none());
        assert!(!info.capabilities.manual_phonemes);
        assert!(!info.capabilities.phoneme_timing);
        assert!(
            session.voices.is_empty(),
            "painting the voice details must not load a model"
        );
    }

    #[test]
    fn portrait_discovery_does_not_contact_a_network_path_from_the_document() {
        let (mut session, track, _) = sung(1);
        put_voice(&mut session, track);
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap()
            .path = AssetPath::external(r"\\server\share\cold.voicevox.json");

        assert!(matches!(
            session.singer_portrait_source(track),
            Err(SessionError::NoVoice(id)) if id == track.0
        ));
    }

    #[test]
    fn automatic_singing_refuses_a_document_network_voice_but_explicit_access_does_not() {
        let (mut session, track, _) = sung(1);
        put_voice(&mut session, track);
        let network = PathBuf::from(r"\\server\share\cold.voicevox.json");
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap()
            .path = AssetPath::external(&network);

        assert_eq!(
            session.singer_voice_path(track).unwrap(),
            network,
            "an explicit command retains access to the voice the user selected"
        );
        assert!(matches!(
            session.sing_plan_for_automatic_access(track, None),
            Err(SessionError::NoVoice(id)) if id == track.0
        ));
        assert!(
            session.voices.is_empty(),
            "the automatic refusal happens before file metadata or a model is loaded"
        );
    }

    #[test]
    fn voice_load_jobs_reject_cancelled_stale_and_superseded_completions() {
        let scratch = Scratch::new("voice-load-job-races");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        session.voices.clear();

        let cancelled = session.begin_singer_track_voice_load(track).unwrap();
        assert!(
            cancelled.run(&AtomicBool::new(true)).unwrap().is_none(),
            "pre-cancelled work must not produce a cache handoff"
        );
        assert!(session.voices.is_empty());

        let superseded = session.begin_singer_track_voice_load(track).unwrap();
        let current = session.begin_singer_track_voice_load(track).unwrap();
        let superseded = superseded.run(&AtomicBool::new(false)).unwrap().unwrap();
        assert!(session.continue_singer_voice_load(superseded).is_none());
        assert!(session.voices.is_empty());
        let current = current.run(&AtomicBool::new(false)).unwrap().unwrap();
        let current = session.continue_singer_voice_load(current).unwrap();
        assert_eq!(current.path(), path);

        session.voices.clear();
        let stale = session.begin_singer_track_voice_load(track).unwrap();
        let stale = stale.run(&AtomicBool::new(false)).unwrap().unwrap();
        session.add_singer_track("Newer edit");
        assert!(session.continue_singer_voice_load(stale).is_none());
        assert!(session.voices.is_empty());
    }

    #[test]
    fn automatic_voice_job_rechecks_an_explicitly_cached_remote_voicevox_url() {
        let scratch = Scratch::new("automatic-cached-voicevox-policy");
        let path = scratch.join("remote.voicevox.json");
        std::fs::write(
            &path,
            r#"{
                "format_version": 1,
                "name": "Remote",
                "url": "http://192.0.2.1:50021",
                "styles": [{"name":"Singer","query_style_id":1,"decode_style_id":1}]
            }"#,
        )
        .unwrap();
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        assert!(!session.voices[&path].automatic_access_safe);

        let error = match session
            .begin_singer_voice_load_for_automatic_access(track)
            .unwrap()
            .run(&AtomicBool::new(false))
        {
            Err(error) => error,
            Ok(_) => panic!("automatic work reused an explicitly authorised remote voice"),
        };
        assert!(matches!(
            error,
            SessionError::Sing(auris_singer::SingError::UnsafeAutomaticAccess { .. })
        ));
    }

    #[test]
    fn automatic_voice_job_rejects_a_redirected_entry_before_reusing_an_explicit_cache() {
        let scratch = Scratch::new("automatic-cached-entry-policy");
        let (entry, redirect) = redirected_voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&entry)).unwrap();
        let cache_was_automatic_safe = session.voices[&entry].automatic_access_safe;

        let automatic_error = session
            .begin_singer_voice_load_for_automatic_access(track)
            .unwrap()
            .run(&AtomicBool::new(false))
            .err();
        let explicit_result = session
            .begin_singer_track_voice_load(track)
            .unwrap()
            .run(&AtomicBool::new(false));

        remove_directory_redirect(&redirect);
        assert!(cache_was_automatic_safe);
        assert!(matches!(
            automatic_error,
            Some(SessionError::Sing(
                auris_singer::SingError::UnsafeAutomaticAccess { .. }
            ))
        ));
        assert!(
            explicit_result.is_ok(),
            "explicit cache reuse remains permitted: {:?}",
            explicit_result.err()
        );
    }

    #[test]
    fn automatic_synchronous_plan_rejects_a_redirected_entry_before_cache_lookup() {
        let scratch = Scratch::new("automatic-sync-entry-policy");
        let (entry, redirect) = redirected_voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&entry)).unwrap();

        let error = session.sing_plan_for_automatic_access(track, None).err();

        remove_directory_redirect(&redirect);
        assert!(matches!(
            error,
            Some(SessionError::Sing(
                auris_singer::SingError::UnsafeAutomaticAccess { .. }
            ))
        ));
    }

    #[test]
    fn automatic_plan_uses_its_verified_lease_after_the_entry_file_is_replaced() {
        let scratch = Scratch::new("automatic-voice-lease-race");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        session.voices.clear();

        let loaded = session
            .begin_singer_voice_load_for_automatic_access(track)
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        std::fs::write(
            &path,
            r#"{
                "format_version": 1,
                "name": "Replacement",
                "url": "http://192.0.2.1:50021",
                "styles": [{"name":"Singer","query_style_id":1,"decode_style_id":1}]
            }"#,
        )
        .unwrap();

        let lease = session.continue_singer_voice_load(loaded).unwrap();
        let plan = session
            .sing_plan_from_voice_load(track, None, &lease)
            .unwrap();
        assert_eq!(plan.voice, path);
        assert!(
            lease.model().lock().unwrap().automatic_access_safe(),
            "the plan retained the loopback model the automatic worker verified"
        );
    }

    #[test]
    fn choosing_a_voice_uses_the_worker_lease_without_reloading_a_replaced_entry() {
        let scratch = Scratch::new("choose-voice-lease-race");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);

        let loaded = session
            .begin_singer_voice_load(&path)
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        std::fs::write(
            &path,
            r#"{
                "format_version": 1,
                "name": "Replacement that the UI must not reload",
                "url": "http://192.0.2.1:50021",
                "styles": [{"name":"Singer","query_style_id":1,"decode_style_id":1}]
            }"#,
        )
        .unwrap();

        let lease = session.continue_singer_voice_load(loaded).unwrap();
        session.set_singer_voice_from_load(track, &lease).unwrap();
        assert_eq!(
            session.singer_voice(track).unwrap().unwrap().name,
            "Test voice",
            "the short UI continuation must use the already-loaded metadata"
        );
        assert!(Arc::ptr_eq(&lease.model(), &session.voices[&path].model));
    }

    #[test]
    fn voicevox_rejects_unsupported_manual_corrections_without_losing_existing_ones() {
        let scratch = Scratch::new("voicevox-corrections");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, clip) = sung(1);
        session.set_note_lyric(clip, 0, "か").unwrap();
        session.set_phoneme_duration(clip, 0, 0, Some(0.1)).unwrap();
        let notes = session.midi_clip(clip).unwrap().notes.clone();
        session.set_singer_voice(track, Some(&path)).unwrap();
        let revision = session.revision();
        for result in [
            session.set_note_phonemes(clip, 0, vec!["s".into(), "a".into()]),
            session.set_phoneme_duration(clip, 0, 0, Some(0.2)),
            session.clear_phoneme_timing(clip, 0),
        ] {
            assert!(matches!(
                result,
                Err(SessionError::Sing(
                    auris_singer::SingError::Unsupported { .. }
                ))
            ));
        }
        assert_eq!(
            session.revision(),
            revision,
            "a rejected edit costs no history entry"
        );
        assert_eq!(session.midi_clip(clip).unwrap().notes, notes);
        session.set_singer_voice(track, None).unwrap();
        assert!(session.singer_capabilities(track).unwrap().manual_phonemes);
        session
            .set_note_phonemes(clip, 0, vec!["s".into(), "a".into()])
            .unwrap();
    }

    #[test]
    fn changed_connection_files_refresh_metadata_beside_the_model() {
        let scratch = Scratch::new("voice-metadata-refresh");
        let path = voicevox_fixture(&scratch);
        let (mut session, track, _) = sung(1);
        session.set_singer_voice(track, Some(&path)).unwrap();
        let old = session.singer_voice_model(track).unwrap();
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("First", "Replacement");
        std::fs::write(&path, text).unwrap();
        assert_eq!(
            session.singer_speakers(track).unwrap(),
            ["Replacement", "Second"]
        );
        let info = session.singer_voice_info(track).unwrap().unwrap();
        assert_eq!(info.speaker.as_deref(), Some("Replacement"));
        assert!(!Arc::ptr_eq(
            &old,
            &session.singer_voice_model(track).unwrap()
        ));
    }

    #[test]
    fn phoneme_controls_follow_pins_reset_and_note_length() {
        let (mut session, _, clip) = sung(1);
        session.set_note_lyric(clip, 0, "か").unwrap();
        let original = session.phoneme_boundaries(clip, 0);
        assert_eq!(original.len(), 1);
        let duration = original[0].1 * 0.5;
        session
            .set_phoneme_duration(clip, 0, 0, Some(duration))
            .unwrap();
        let adjusted = session.phoneme_boundaries(clip, 0);
        assert!((adjusted[0].0 - duration).abs() < 1e-6);
        session.clear_phoneme_timing(clip, 0).unwrap();
        assert_eq!(session.phoneme_boundaries(clip, 0), original);
        session.set_note_lyric(clip, 0, "あ").unwrap();
        assert!(session.phoneme_boundaries(clip, 0).is_empty());
    }

    #[test]
    fn a_pinned_phoneme_moves_the_frames_and_a_new_word_takes_the_pin_off() {
        let (mut session, track, clip) = sung(1);
        session.set_note_lyric(clip, 0, "か").unwrap();

        // Pin the k to 150 ms: the boundary in the frames moves to match.
        session
            .set_phoneme_duration(clip, 0, 0, Some(0.150))
            .unwrap();
        let frames = session.singer_frames(track).unwrap();
        let k = frames
            .inventory
            .iter()
            .position(|entry| entry == "k")
            .unwrap() as u32;
        let held = frames.phonemes.iter().filter(|id| **id == k).count();
        assert_eq!(held, 15, "150 ms of k at a 10 ms hop");

        // A drag is repeats on one address: they fold into a single undo step, and undoing
        // it lands back at no pin at all.
        session
            .set_phoneme_duration(clip, 0, 0, Some(0.200))
            .unwrap();
        session.undo();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.phoneme_seconds.is_empty(), "one gesture, one step");

        // Pin again, then retype the word: the pin belongs to phonemes that are gone.
        session
            .set_phoneme_duration(clip, 0, 0, Some(0.150))
            .unwrap();
        session.set_note_lyric(clip, 0, "さ").unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.phoneme_seconds.is_empty(), "a new word unpins");

        // A stale address is forgiven, and unpinning by hand trims the field away whole.
        session.set_phoneme_duration(clip, 0, 9, Some(0.5)).unwrap();
        session
            .set_phoneme_duration(clip, 0, 1, Some(0.300))
            .unwrap();
        session.set_phoneme_duration(clip, 0, 1, None).unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(
            note.phoneme_seconds.is_empty(),
            "trailing zeros are dropped"
        );

        // And a reset takes every pin off in one step.
        session
            .set_phoneme_duration(clip, 0, 0, Some(0.100))
            .unwrap();
        session.clear_phoneme_timing(clip, 0).unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.phoneme_seconds.is_empty());
    }

    #[test]
    fn a_phoneme_pin_is_at_least_one_frame_at_the_tracks_hop() {
        let (mut session, track, clip) = sung(1);
        session.set_note_lyric(clip, 0, "か").unwrap();
        session.set_frame_hop(track, 0.05).unwrap();
        session
            .set_phoneme_duration(clip, 0, 0, Some(0.001))
            .unwrap();

        assert_eq!(
            session.midi_clip(clip).unwrap().notes[0].phoneme_seconds[0],
            0.05
        );
    }

    #[test]
    fn an_ornament_moves_the_frames_and_survives_a_new_word() {
        use auris_core::plugin::pitch_to_hz;
        let (mut session, track, clip) = sung(1);
        session.set_note_lyric(clip, 0, "あ").unwrap();

        // Wild numbers are clamped rather than refused — the hand at the edge wants the edge.
        session
            .set_note_scoop(
                clip,
                0,
                Some(Scoop {
                    depth: 99.0,
                    seconds: 99.0,
                }),
            )
            .unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        let scoop = note.scoop.unwrap();
        assert_eq!(scoop.depth, BEND_LIMIT);
        assert_eq!(scoop.seconds, 2.0);

        // The frames start the full clamped depth under the note and settle onto it — the
        // span itself is capped at half the note by the shape.
        let frames = session.singer_frames(track).unwrap();
        let sung: Vec<f32> = frames
            .f0_hz
            .iter()
            .copied()
            .filter(|hz| *hz > 0.0)
            .collect();
        assert!((sung[0] - pitch_to_hz(60.0 - BEND_LIMIT)).abs() < 1.0);
        assert!((sung[sung.len() - 1] - pitch_to_hz(60.0)).abs() < 0.5);

        // A drag is repeats on one address: they fold into one step, and undo takes it off.
        session
            .set_note_scoop(
                clip,
                0,
                Some(Scoop {
                    depth: 1.0,
                    seconds: 0.1,
                }),
            )
            .unwrap();
        session.undo();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.scoop.is_none(), "one gesture, one step");

        // Ornaments are pitch, not phonemes: a new word keeps them, unlike a timing pin.
        session
            .set_note_vibrato(
                clip,
                0,
                Some(Vibrato {
                    rate: 99.0,
                    ..Vibrato::default()
                }),
            )
            .unwrap();
        session.set_note_lyric(clip, 0, "さ").unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        let vibrato = note.vibrato.unwrap();
        assert_eq!(vibrato.rate, 12.0, "the trill is clamped to a vibrato");

        // The sway reaches above the note, which no other ornament does.
        session
            .set_note_vibrato(
                clip,
                0,
                Some(Vibrato {
                    depth: 0.5,
                    rate: 6.0,
                    delay: 0.0,
                    fade_in: 0.0,
                }),
            )
            .unwrap();
        let frames = session.singer_frames(track).unwrap();
        let ceiling = frames.f0_hz.iter().copied().fold(0.0f32, f32::max);
        assert!(ceiling > pitch_to_hz(60.2), "the crest rises over the note");

        // One reset takes every ornament off, and a note past the clip refuses.
        session
            .set_note_fall(clip, 0, Some(Fall::default()))
            .unwrap();
        session.clear_note_ornaments(clip, 0).unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.scoop.is_none() && note.fall.is_none() && note.vibrato.is_none());
        assert!(session.set_note_scoop(clip, 9, None).is_err());
    }

    #[test]
    fn detached_preview_captures_phonemes_pitch_and_seed_without_editing() {
        let (session, track, _) = sung(1);
        let revision = session.revision();
        let words = ["r".to_owned(), "a".to_owned()];
        let frames = session.preview_note_frames(track, 69, &words).unwrap();
        let job = session.prepare_sung_preview(track, 69, &words, 37).unwrap();
        assert_eq!(session.revision(), revision);
        drop(session);
        assert_eq!(job.seed, 37);
        assert_eq!(job.frames.phonemes, frames.phonemes);
        assert_eq!(job.frames.f0_hz, frames.f0_hz);
    }

    #[test]
    fn a_preview_note_is_a_tiny_score_with_a_silent_tail() {
        let (session, track, _clip) = sung(1);
        let frames = session
            .preview_note_frames(track, 69, &["r".to_string(), "a".to_string()])
            .unwrap();
        // The note sings at its pitch — A4 at 440 Hz, consonant frames included, since a
        // consonant carries its vowel's pitch through the contour...
        let voiced: Vec<f32> = frames
            .f0_hz
            .iter()
            .copied()
            .filter(|hz| *hz > 0.0)
            .collect();
        assert!(!voiced.is_empty());
        assert!(
            voiced.iter().all(|hz| (*hz - 440.0).abs() < 0.5),
            "A4 previews at 440 Hz"
        );
        // ...for its fixed length, and the frames past it are silence for the release.
        let held = (PREVIEW_NOTE_SECONDS / frames.hop_seconds).round() as usize;
        assert!(frames.len() > held, "the tail extends past the note");
        assert_eq!(*frames.phonemes.last().unwrap(), 0, "the tail is silence");
        assert_eq!(*frames.f0_hz.last().unwrap(), 0.0);
        // The same syllable at another pitch is the same length — what a cache wants.
        let other = session
            .preview_note_frames(track, 57, &["a".to_string()])
            .unwrap();
        assert_eq!(other.len(), frames.len());
    }

    /// Puts a voice on the track without opening a model file — the doors can be tested
    /// without two hundred megabytes on the machine.
    fn put_voice(session: &mut crate::Session, track: TrackId) {
        if let Some(singer) = session
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
        {
            singer.voice = Some(SingerVoice {
                path: AssetPath::external("/voices/Test/dsconfig.yaml"),
                name: "Test Voice".into(),
                consonants: None,
                levels: None,
                speaker: None,
            });
        }
    }

    #[test]
    fn a_voice_that_cannot_be_opened_is_refused_before_anything_is_recorded() {
        let (mut session, track, _) = sung(1);
        let error = session
            .set_singer_voice(track, Some(std::path::Path::new("nowhere/voice.onnx")))
            .unwrap_err();
        assert!(matches!(error, SessionError::Sing(_)), "{error}");
        assert_eq!(
            session.undo(),
            Some(crate::history::Edit::AddNote),
            "the refusal must cost no undo step"
        );
    }

    #[test]
    fn next_speaker_cycles_in_model_order_and_keeps_the_default_fallback() {
        let names = ["Tenor", "Alto", "Bass"].map(String::from);
        assert_eq!(next_speaker_name(&[], None), None);
        assert_eq!(next_speaker_name(&names[..1], None), None);
        assert_eq!(next_speaker_name(&names, None), Some(&names[1]));
        assert_eq!(next_speaker_name(&names, Some("stale")), Some(&names[1]));
        assert_eq!(next_speaker_name(&names, Some("Alto")), Some(&names[2]));
        assert_eq!(next_speaker_name(&names, Some("Bass")), Some(&names[0]));
    }

    #[test]
    fn a_speaker_cannot_be_chosen_before_a_voice() {
        let (mut session, track, _) = sung(0);
        assert!(matches!(
            session.set_singer_speaker(track, Some("alto")),
            Err(SessionError::NoVoice(_))
        ));
        assert!(matches!(
            session.singer_speakers(track),
            Err(SessionError::NoVoice(_))
        ));
        assert_ne!(
            session.undo(),
            Some(crate::history::Edit::SetSingerSpeaker),
            "a refusal costs no undo step"
        );
    }

    #[test]
    fn an_unsaved_project_reaches_the_voice_instead_of_refusing_for_want_of_a_folder() {
        let (mut session, track, clip) = sung(0);
        assert!(matches!(
            session.sing(track, None),
            Err(SessionError::NoVoice(_))
        ));
        put_voice(&mut session, track);
        assert!(matches!(
            session.sing(track, None),
            Err(SessionError::NothingToSing(_))
        ));
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        assert!(session.project_folder().is_some());
        assert!(!matches!(
            session.sing(track, None),
            Err(SessionError::SingingNeedsFolder)
        ));
    }

    #[test]
    fn singer_preflight_reports_score_errors_without_opening_a_missing_voice() {
        let scratch = Scratch::new("singer-score-preflight");
        let missing = scratch.join("missing.voicevox.json");
        let (mut session, track, clip) = sung(0);
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice = Some(SingerVoice {
            path: AssetPath::external(&missing),
            name: "Missing connection".into(),
            consonants: None,
            levels: None,
            speaker: None,
        });

        assert!(matches!(
            session.preflight_singer_plan(track),
            Err(SessionError::NothingToSing(id)) if id == track.0
        ));

        let mut note = Note::new(60, Ticks::ZERO, Ticks::QUARTER);
        note.lyric = "🙂".into();
        session.add_note(clip, note).unwrap();
        assert!(matches!(
            session.preflight_singer_plan(track),
            Err(SessionError::SingerLyric {
                clip: failed_clip,
                note: 0,
                ..
            }) if failed_clip == clip
        ));
        assert!(
            !missing.exists(),
            "preflight must not create or open the voice"
        );
    }

    #[test]
    fn an_unsaved_singer_take_lives_in_working_storage_then_follows_save_as() {
        let scratch = Scratch::new("unsaved-singer-take");
        let (mut session, track, _) = sung(1);
        let working = session.project_folder().unwrap().to_path_buf();
        let voice = PathBuf::from("unused.onnx");
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice = Some(SingerVoice {
            path: AssetPath::external(&voice),
            name: "Unused fixture".to_string(),
            consonants: None,
            levels: None,
            speaker: None,
        });
        let frames = session.singer_frames(track).unwrap();
        let fingerprint = session
            .singer_input_fingerprint_with_seed(track, 7)
            .unwrap();
        let plan = SingPlan {
            track,
            frames,
            score: SingerScore::default(),
            voice,
            speaker: 0,
            seed: 7,
            fingerprint,
            sample_rate: 48_000,
        };

        session.land_singer_take(&plan, &[0.0; 480]).unwrap();
        let source = session
            .require_singer(track)
            .unwrap()
            .take
            .as_ref()
            .unwrap()
            .source;
        let cached = session.project().audio_sources[&source]
            .path
            .resolve(session.project_folder())
            .unwrap();
        assert!(cached.starts_with(&working));
        assert!(cached.is_file());
        assert!(session.path().is_none());

        let report = session.save_as(&scratch.join("Song.auris")).unwrap();
        let saved = session.project().audio_sources[&source]
            .path
            .resolve(session.project_folder())
            .unwrap();
        assert!(saved.starts_with(report.document.parent().unwrap()));
        assert!(saved.is_file());
    }

    #[test]
    fn the_fingerprint_pins_frames_score_voice_and_seed() {
        let (mut session, track, clip) = sung(1);
        let voice = AssetPath::external("/voices/Test/dsconfig.yaml");
        let frames = session.singer_frames(track).unwrap();
        let score = render_score(
            session.require_singer(track).unwrap(),
            &session.project.tempo_map,
            &session.project.tuning,
        );
        assert_eq!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&frames, &score, &voice, None, 3),
            "the same inputs are the same number, today and next year"
        );
        let mut pinned = score.clone();
        pinned.notes[0].timing_pinned = !pinned.notes[0].timing_pinned;
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&frames, &pinned, &voice, None, 3),
        );
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&frames, &score, &voice, None, 4),
            "another seed is another take"
        );
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(
                &frames,
                &score,
                &AssetPath::external("/voices/Other/dsconfig.yaml"),
                None,
                3
            ),
            "another voice is another take"
        );
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&frames, &score, &voice, Some("alto"), 3),
            "another speaker is another take"
        );
        let mut new_words = score.clone();
        new_words
            .notes
            .iter_mut()
            .find(|note| note.key.is_some())
            .unwrap()
            .lyric = "カ".into();
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&frames, &new_words, &voice, None, 3),
            "score-based engines read the lyrics independently of the frame phonemes"
        );
        session
            .add_note(clip, Note::new(64, Ticks::QUARTER, Ticks::QUARTER))
            .unwrap();
        let edited = session.singer_frames(track).unwrap();
        let edited_score = render_score(
            session.require_singer(track).unwrap(),
            &session.project.tempo_map,
            &session.project.tuning,
        );
        assert_ne!(
            take_fingerprint(&frames, &score, &voice, None, 3),
            take_fingerprint(&edited, &edited_score, &voice, None, 3),
            "an edited score is another take"
        );
    }

    #[test]
    fn take_state_reads_absent_current_and_behind() {
        let (mut session, track, clip) = sung(1);
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Absent
        );

        put_voice(&mut session, track);
        session
            .project
            .track_mut(track)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap()
            .path = AssetPath::external("/voices/legacy.onnx");
        let frames = session.singer_frames(track).unwrap();
        let score = render_score(
            session.require_singer(track).unwrap(),
            &session.project.tempo_map,
            &session.project.tuning,
        );
        let voice = AssetPath::external("/voices/legacy.onnx");
        let fingerprint = take_fingerprint(&frames, &score, &voice, None, 0);
        if let Some(singer) = session
            .project
            .track_mut(track)
            .and_then(|track| track.kind.as_singer_mut())
        {
            singer.take = Some(SingerTake {
                provenance: None,
                backend_pitch: None,
                source: auris_core::SourceId(999),
                fingerprint,
                seed: 0,
            });
        }
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Current
        );

        assert!(matches!(
            session.sing_plan(track, None),
            Err(SessionError::Sing(auris_singer::SingError::NotAVoice))
        ));
        assert_eq!(
            session
                .require_singer(track)
                .unwrap()
                .take
                .as_ref()
                .unwrap()
                .source,
            auris_core::SourceId(999),
            "refusing an unsupported voice preserves the saved take"
        );

        session
            .add_note(clip, Note::new(72, Ticks::QUARTER, Ticks::QUARTER))
            .unwrap();
        assert_eq!(
            session.singer_take_state(track).unwrap(),
            SingerTakeState::Behind,
            "the edit moved the score past the take"
        );
    }

    #[test]
    fn a_kana_lyric_lands_with_its_phonemes_and_undoes_as_one_step() {
        let (mut session, _, clip) = sung(1);
        session.set_note_lyric(clip, 0, "きょ").unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert_eq!(note.lyric, "きょ");
        assert_eq!(note.phonemes, ["kʲ", "o"]);

        session.undo();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.lyric.is_empty() && note.phonemes.is_empty());
    }

    #[test]
    fn a_prolonged_sound_is_sung_as_the_vowel_it_stretches() {
        // こーひー across four notes: the ー notes must carry the vowel of the mora before
        // them. They used to arrive with no phonemes at all — ー asked alone answers nothing —
        // and fall through to the open-vowel placeholder, singing こあひあ.
        let (mut session, _, clip) = sung(4);
        let filled = session
            .write_lyrics(clip, &[0, 1, 2, 3], "こーひー")
            .unwrap();
        assert_eq!(filled, 4);

        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[1].lyric, "ー");
        assert_eq!(notes[1].phonemes, ["o"], "こー stretches o");
        assert_eq!(notes[3].lyric, "ー");
        assert_eq!(notes[3].phonemes, ["i"], "ひー stretches i");
    }

    #[test]
    fn lyric_entry_visits_simultaneous_notes_once_then_stops() {
        let (mut session, _, clip) = sung(4);
        let notes = &mut session.project.midi_clip_mut(clip).unwrap().notes;
        for (note, (start, pitch)) in notes.iter_mut().zip([(0, 66), (0, 60), (0, 60), (960, 55)]) {
            note.start = Ticks(start);
            note.pitch = pitch;
        }
        assert_eq!(session.next_sung_note(clip, 1), Some(2));
        assert_eq!(session.next_sung_note(clip, 2), Some(0));
        assert_eq!(session.next_sung_note(clip, 0), Some(3));
        assert_eq!(session.next_sung_note(clip, 3), None);
        assert_eq!(session.next_sung_note(clip, 4), None);
    }

    #[test]
    fn continuation_keeps_the_notes_own_reading_without_a_dictionary() {
        let (mut session, track, clip) = sung(2);
        session.set_note_lyric(clip, 0, "ひ").unwrap();
        session.set_note_lyric(clip, 1, "か").unwrap();
        session
            .set_phoneme_duration(clip, 1, 0, Some(0.08))
            .unwrap();
        let before = session.project().clone();
        session.set_note_lyric(clip, 1, " + ").unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[1];
        assert_eq!(note.lyric, "+");
        assert_eq!(note.phonemes, ["k", "a"]);
        assert!(note.phoneme_seconds.is_empty());
        assert_eq!(session.sung_lyric_lines(Some(track))[0].text, "ひ");
        session.undo();
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn an_empty_lyric_takes_the_word_off_the_note() {
        let (mut session, _, clip) = sung(1);
        session.set_note_lyric(clip, 0, "さ").unwrap();
        session.set_note_lyric(clip, 0, "  ").unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.lyric.is_empty() && note.phonemes.is_empty());
    }

    #[test]
    fn kanji_without_a_dictionary_fails_whole_and_names_the_cure() {
        let (mut session, _, clip) = sung(1);
        let error = session.set_note_lyric(clip, 0, "歌").unwrap_err();
        assert!(matches!(
            error,
            SessionError::Vocal(auris_vocal::VocalError::NeedsDictionary { .. })
        ));
        // Nothing was written and nothing was recorded: the last undoable step is still the
        // note that was added, not a lyric that never landed.
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert!(note.lyric.is_empty());
        assert_eq!(session.undo(), Some(crate::history::Edit::AddNote));
    }

    #[test]
    fn phonemes_can_be_corrected_without_touching_the_word() {
        let (mut session, _, clip) = sung(1);
        session.set_note_lyric(clip, 0, "は").unwrap();
        session
            .set_note_phonemes(clip, 0, vec!["ɸ".into(), " ".into(), "a".into()])
            .unwrap();
        let note = &session.midi_clip(clip).unwrap().notes[0];
        assert_eq!(note.lyric, "は", "the word stays as written");
        assert_eq!(note.phonemes, ["ɸ", "a"], "blank tokens are dropped");
    }

    #[test]
    fn a_kana_phrase_falls_one_mora_to_a_note_in_timeline_order() {
        let (mut session, _, clip) = sung(5);
        // Indices deliberately shuffled: the phrase follows the music, not the selection.
        let filled = session
            .write_lyrics(clip, &[3, 0, 4, 1, 2], "こんにちは")
            .unwrap();
        assert_eq!(filled, 5);
        let notes = &session.midi_clip(clip).unwrap().notes;
        let lyrics: Vec<&str> = notes.iter().map(|note| note.lyric.as_str()).collect();
        assert_eq!(lyrics, ["こ", "ん", "に", "ち", "は"]);
        assert_eq!(notes[1].phonemes, ["ɴ"]);

        // One step: a pasted phrase undoes as a phrase.
        session.undo();
        assert!(
            session
                .midi_clip(clip)
                .unwrap()
                .notes
                .iter()
                .all(|note| note.lyric.is_empty())
        );
    }

    #[test]
    fn a_written_phrase_sings_its_particles_as_spoken() {
        let (mut session, _, clip) = sung(9);
        let filled = session
            .write_lyrics(clip, &(0..9).collect::<Vec<_>>(), "きみは そらへ はしる")
            .unwrap();
        assert_eq!(filled, 9);
        let notes = &session.midi_clip(clip).unwrap().notes;
        // One note, one mora: the particle keeps its spelling while it sings *wa*.
        assert_eq!(notes[0].lyric, "き");
        assert_eq!(notes[2].lyric, "は");
        assert_eq!(notes[2].phonemes, ["w", "a"]);
        assert_eq!(notes[5].phonemes, ["e"]);
        assert_eq!(notes[6].phonemes, ["h", "a"], "はしる starts a word");

        // A kana reading beside written text is read the same way.
        let (mut session, _, clip) = sung(4);
        session
            .write_lyrics_with_reading(clip, &[0, 1, 2, 3], "夢は", Some("ゆめは"))
            .unwrap();
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[2].phonemes, ["w", "a"]);

        // An unspaced word keeps one kana to a note, as written.
        let (mut session, _, clip) = sung(3);
        session.write_lyrics(clip, &[0, 1, 2], "ゆめは").unwrap();
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[2].lyric, "は", "the note shows the kana as written");
        assert_eq!(notes[2].phonemes, ["w", "a"]);
    }

    #[test]
    fn a_grouped_reading_holds_long_vowels_and_rests_on_sokuon() {
        let (mut session, _, clip) = sung(4);
        let all = [0, 1, 2, 3];
        // Back-to-back notes leave no rest for っ to be sung as.
        let refused = session
            .write_lyrics_with_reading(clip, &all, "さあ一緒に", Some("さあ| いっ|しょ|に"))
            .unwrap_err()
            .to_string();
        assert!(refused.contains("rest"), "{refused}");
        assert!(
            session
                .midi_clip(clip)
                .unwrap()
                .notes
                .iter()
                .all(|n| n.lyric.is_empty())
        );

        if let Some(target) = session.project.midi_clip_mut(clip) {
            target.notes[1].length = Ticks::from_beats(0.75);
        }
        let filled = session
            .write_lyrics_with_reading(clip, &all, "さあ一緒に", Some("さあ| いっ|しょ|に"))
            .unwrap();
        assert_eq!(filled, 4);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(
            notes[0].lyric, "さあ",
            "each note is labelled with the kana it sings"
        );
        assert_eq!(notes[0].phonemes, ["s", "a", "a"]);
        assert_eq!(notes[1].lyric, "いっ");
        assert_eq!(
            notes[1].phonemes,
            ["i"],
            "the closure is the rest, not a phoneme"
        );
        assert_eq!(notes[2].phonemes, ["ɕ", "o"]);

        // Two sung moras never share a note.
        assert!(
            session
                .write_lyrics_with_reading(clip, &all, "桜", Some("さく|ら"))
                .is_err()
        );
    }

    #[test]
    fn write_lyrics_with_sokuon_rests_turns_sokuon_into_score_rests() {
        // Case A: 3 eighth notes for "ずっと" -> middle note becomes a genuine score rest.
        let (mut session, _, clip) = sung(3);
        if let Some(target) = session.project.midi_clip_mut(clip) {
            for (i, n) in target.notes.iter_mut().enumerate() {
                n.start = Ticks(i as i64 * 480);
                n.length = Ticks(480);
            }
        }
        let outcome = session
            .write_lyrics_with_sokuon_rests(clip, &[0, 1, 2], "ずっと", None)
            .unwrap();
        assert_eq!(outcome.filled, 2);
        assert_eq!(outcome.filled_indices, vec![0, 1]);
        assert_eq!(outcome.sokuon_rests, 1);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].lyric, "ずっ");
        assert_eq!(notes[0].phonemes, ["dz", "ɯ"]);
        assert_eq!(notes[1].lyric, "と");
        assert_eq!(
            notes[1].start - (notes[0].start + notes[0].length),
            Ticks(480)
        );

        // Case A (clamped): quarter-note っ (960 ticks) extends prior note and leaves a 16th rest.
        let (mut session, _, clip) = sung(3);
        let outcome = session
            .write_lyrics_with_sokuon_rests(clip, &[0, 1, 2], "ずっと", None)
            .unwrap();
        assert_eq!(outcome.sokuon_rests, 1);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes.len(), 2);
        assert_eq!(
            notes[1].start - (notes[0].start + notes[0].length),
            DEFAULT_SOKUON_REST
        );

        // Case B: melody already omitted the っ note ("ずっと" on 2 touching notes) -> carves rest.
        let (mut session, _, clip) = sung(2);
        let outcome = session
            .write_lyrics_with_sokuon_rests(clip, &[0, 1], "ずっと", None)
            .unwrap();
        assert_eq!(outcome.filled, 2);
        assert_eq!(outcome.sokuon_rests, 1);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[0].lyric, "ずっ");
        assert_eq!(notes[0].phonemes, ["dz", "ɯ"]);
        assert!(notes[1].start - (notes[0].start + notes[0].length) >= SOKUON_REST);

        // Grouped reading (`|`) on touching notes also auto-carves the sokuon rest.
        let (mut session, _, clip) = sung(4);
        let outcome = session
            .write_lyrics_with_sokuon_rests(
                clip,
                &[0, 1, 2, 3],
                "さあ一緒に",
                Some("さあ| いっ|しょ|に"),
            )
            .unwrap();
        assert_eq!(outcome.filled, 4);
        assert_eq!(outcome.sokuon_rests, 1);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[1].lyric, "いっ");
        assert!(notes[2].start - (notes[1].start + notes[1].length) >= SOKUON_REST);
    }

    #[test]
    fn every_note_is_labelled_with_its_own_mora_in_the_script_it_was_typed_in() {
        let (mut session, _, clip) = sung(3);
        session.write_lyrics(clip, &[0, 1, 2], "サクラ").unwrap();
        let labels = |session: &Session| -> Vec<String> {
            let notes = &session.midi_clip(clip).unwrap().notes;
            notes.iter().map(|n| n.lyric.clone()).collect()
        };
        assert_eq!(labels(&session), ["サ", "ク", "ラ"]);
        // Kanji with a reading: every note sings, and shows, its own mora.
        session
            .write_lyrics_with_reading(clip, &[0, 1, 2], "桜", Some("さくら"))
            .unwrap();
        assert_eq!(labels(&session), ["さ", "く", "ら"]);
    }

    #[test]
    fn a_short_phrase_leaves_the_notes_past_it_alone() {
        let (mut session, _, clip) = sung(3);
        session.set_note_lyric(clip, 2, "ら").unwrap();
        let filled = session.write_lyrics(clip, &[0, 1, 2], "さく").unwrap();
        assert_eq!(filled, 2);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[2].lyric, "ら", "the third note keeps its word");
    }

    #[test]
    fn a_singer_clip_keeps_the_name_it_is_given_through_lyric_edits() {
        let (mut session, _, clip) = sung(3);
        session.rename_clip(clip, "桜咲く").unwrap();
        session.write_lyrics(clip, &[0, 1, 2], "さくら").unwrap();
        session.set_note_lyric(clip, 2, "は").unwrap();
        assert_eq!(session.midi_clip(clip).unwrap().name, "桜咲く");
        session.undo();
        session.undo();
        assert_eq!(session.midi_clip(clip).unwrap().name, "桜咲く");
    }

    #[test]
    fn lyrics_that_do_not_fit_are_rejected_without_truncation_or_history() {
        let (mut session, _, clip) = sung(2);
        let before = session.project().clone();
        assert!(session.write_lyrics(clip, &[0, 1], "さくら").is_err());
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn the_frame_hop_is_a_singer_setting_and_a_bus_is_told_so() {
        let (mut session, track, _) = sung(1);
        session.set_frame_hop(track, 0.005).unwrap();
        let singer = |session: &crate::Session, track| {
            session
                .project()
                .track(track)
                .unwrap()
                .kind
                .as_singer()
                .unwrap()
                .frame_hop
        };
        assert_eq!(singer(&session, track), 0.005);
        // Nonsense clamps or falls back rather than refusing.
        session.set_frame_hop(track, f64::NAN).unwrap();
        assert_eq!(singer(&session, track), default_frame_hop());
        session.set_frame_hop(track, 99.0).unwrap();
        assert_eq!(singer(&session, track), 0.1);

        let bus = session.add_bus_track("Mix");
        assert!(matches!(
            session.set_frame_hop(bus, 0.01),
            Err(SessionError::WrongTrackKind { .. })
        ));
    }

    #[test]
    fn exported_frames_land_on_disk_and_read_back() {
        let (mut session, track, clip) = sung(2);
        session.write_lyrics(clip, &[0, 1], "さく").unwrap();

        let dir = std::env::temp_dir().join("auris-singer-frames-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("melody.frames.json");
        let count = session.export_singer_frames(track, &path).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let frames: SingerFrames = serde_json::from_str(&text).unwrap();
        assert_eq!(frames.len(), count);
        assert!(count > 0);
        assert_eq!(frames.inventory[0], auris_vocal::SILENCE);
        assert!(frames.inventory.iter().any(|p| p == "s"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn detached_frame_export_cancels_before_writing_and_rejects_stale_completion() {
        let (mut session, track, clip) = sung(2);
        session.write_lyrics(clip, &[0, 1], "さく").unwrap();
        let scratch = Scratch::new("detached-frame-export");
        let cancelled_path = scratch.join("cancelled.frames.json");
        assert!(
            session
                .begin_singer_frames_export(track, &cancelled_path)
                .unwrap()
                .run(&AtomicBool::new(true))
                .unwrap()
                .is_none()
        );
        assert!(!cancelled_path.exists());

        let stale_path = scratch.join("snapshot.frames.json");
        let job = session
            .begin_singer_frames_export(track, &stale_path)
            .unwrap();
        session.set_frame_hop(track, 0.02).unwrap();
        let result = std::thread::spawn(move || job.run(&AtomicBool::new(false)))
            .join()
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(session.continue_singer_frames_export(result).is_none());
        assert!(
            !stale_path.exists(),
            "a stale snapshot is never published over the destination"
        );

        let current_path = scratch.join("current.frames.json");
        let result = session
            .begin_singer_frames_export(track, &current_path)
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        let (_, count) = session
            .continue_singer_frames_export(result)
            .expect("the unchanged session accepts its completion")
            .unwrap();
        assert!(count > 0);
        assert_eq!(
            Session::read_singer_frames(&current_path).unwrap().len(),
            count
        );
    }

    #[test]
    fn frames_read_back_from_where_they_were_exported() {
        let (mut session, track, clip) = sung(2);
        session.write_lyrics(clip, &[0, 1], "さく").unwrap();
        let scratch = crate::session::fixtures::Scratch::new("frames-read");
        let path = scratch.join("melody.frames.json");
        session.export_singer_frames(track, &path).unwrap();
        let read = crate::Session::read_singer_frames(&path).unwrap();
        assert_eq!(read, session.singer_frames(track).unwrap());
    }

    #[test]
    fn a_file_that_is_not_frames_is_refused_as_a_file_error() {
        let scratch = crate::session::fixtures::Scratch::new("frames-refused");
        let path = scratch.join("notes.txt");
        std::fs::write(&path, "these are not frames").unwrap();
        match crate::Session::read_singer_frames(&path) {
            Err(SessionError::Io(_)) => {}
            other => panic!("expected a file error, got {other:?}"),
        }
        match crate::Session::read_singer_frames(&scratch.join("absent.json")) {
            Err(SessionError::Io(_)) => {}
            other => panic!("expected a file error, got {other:?}"),
        }
    }

    #[test]
    fn a_frames_file_with_mismatched_sequences_is_refused_without_panicking() {
        let scratch = crate::session::fixtures::Scratch::new("frames-mismatched");
        let path = scratch.join("broken.frames.json");
        std::fs::write(
            &path,
            r#"{"hop_seconds":0.01,"inventory":["<sil>","a"],"phonemes":[1,1,1],"f0_hz":[],"energy":[0.5]}"#,
        )
        .unwrap();

        match crate::Session::read_singer_frames(&path) {
            Err(SessionError::Sing(auris_singer::SingError::InvalidFrames {
                phonemes: 3,
                f0_hz: 0,
                energy: 1,
            })) => {}
            other => panic!("expected a frame-length error, got {other:?}"),
        }
    }

    #[test]
    fn singer_frame_source_is_bounded_even_if_it_grows_after_metadata() {
        const LIMIT: usize = 32;
        let scratch = Scratch::new("bounded-frames");
        for length in [LIMIT - 1, LIMIT] {
            let path = scratch.join(&format!("edge-{length}.json"));
            std::fs::write(&path, vec![b' '; length]).unwrap();
            assert_eq!(
                read_singer_frames_source(&path, LIMIT, || {})
                    .unwrap()
                    .len(),
                length
            );
        }

        let path = scratch.join("growing.json");
        std::fs::write(&path, vec![b' '; LIMIT]).unwrap();
        let result = read_singer_frames_source(&path, LIMIT, || {
            let mut append = OpenOptions::new().append(true).open(&path).unwrap();
            append.write_all(b"x").unwrap();
            append.flush().unwrap();
        });
        assert!(matches!(
            result,
            Err(SessionError::SingerFramesFileTooLarge {
                observed,
                limit,
                ..
            }) if observed == (LIMIT + 1) as u64 && limit == LIMIT as u64
        ));
    }

    #[test]
    fn decoded_singer_frame_collections_have_explicit_limits() {
        let frames = SingerFrames {
            hop_seconds: 0.01,
            inventory: vec!["<sil>".into(), "a".into()],
            phonemes: vec![0, 1, 1],
            f0_hz: vec![0.0; 3],
            energy: vec![0.0; 3],
            tension: Vec::new(),
        };
        assert!(matches!(
            validate_singer_frame_limits_with(&frames, 2, 4, 16),
            Err(SessionError::SingerFramesLimit {
                field: "frame count",
                observed: 3,
                limit: 2,
            })
        ));

        let mut inventory = frames.clone();
        assert!(matches!(
            validate_singer_frame_limits_with(&inventory, 3, 1, 16),
            Err(SessionError::SingerFramesLimit {
                field: "phoneme inventory",
                observed: 2,
                limit: 1,
            })
        ));
        inventory.inventory[1] = "abcdefghijklmnopq".into();
        assert!(matches!(
            validate_singer_frame_limits_with(&inventory, 3, 2, 16),
            Err(SessionError::SingerFramesLimit {
                field: "phoneme token bytes",
                observed: 17,
                limit: 16,
            })
        ));
    }

    #[test]
    fn cancelling_after_frame_export_staging_preserves_an_existing_destination() {
        let (session, track, _) = sung(1);
        let scratch = Scratch::new("cancelled-staged-frame-export");
        let path = scratch.join("frames.json");
        std::fs::write(&path, b"existing frames").unwrap();
        let cancelled = AtomicBool::new(false);
        let job = session.begin_singer_frames_export(track, &path).unwrap();

        let result = job
            .run_before_commit(&cancelled, || cancelled.store(true, Ordering::Relaxed))
            .unwrap();

        assert!(result.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), b"existing frames");
    }

    #[test]
    fn singing_frames_without_a_voice_writes_nothing() {
        let (mut session, track, clip) = sung(1);
        session.write_lyrics(clip, &[0], "ら").unwrap();
        let frames = session.singer_frames(track).unwrap();
        let scratch = crate::session::fixtures::Scratch::new("frames-no-voice");
        let output = scratch.join("take.wav");
        let error = session
            .sing_frames(
                Path::new("nowhere/no-such-voice.onnx"),
                &frames,
                None,
                0,
                &output,
            )
            .expect_err("a voice that is not there cannot sing");
        assert!(matches!(error, SessionError::Sing(_)), "{error}");
        assert!(
            !output.exists(),
            "the file is only made once there is something to write"
        );
    }

    #[test]
    fn a_singer_track_previews_through_the_vocal_instrument() {
        let (session, track, _) = sung(1);
        let singer = session
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_singer()
            .unwrap();
        assert_eq!(singer.instrument_id, auris_synth::Vocal::ID);
        assert_eq!(singer.frame_hop, default_frame_hop());
    }
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct VoiceStamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

fn voice_stamp(file: &Path) -> Option<VoiceStamp> {
    let metadata = std::fs::metadata(file).ok()?;
    Some(VoiceStamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
    })
}

fn relative_path_for_asset(file: &Path, folder: &Path) -> Option<PathBuf> {
    if let Ok(relative) = file.strip_prefix(folder) {
        return Some(relative.to_path_buf());
    }
    if !cfg!(target_os = "windows") {
        return None;
    }
    let file_components: Vec<_> = file.components().collect();
    let folder_components: Vec<_> = folder.components().collect();
    if folder_components.len() > file_components.len()
        || !folder_components
            .iter()
            .zip(&file_components)
            .all(|(folder, file)| {
                folder
                    .as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&file.as_os_str().to_string_lossy())
            })
    {
        return None;
    }
    let mut relative = PathBuf::new();
    for component in &file_components[folder_components.len()..] {
        relative.push(component.as_os_str());
    }
    Some(relative)
}
