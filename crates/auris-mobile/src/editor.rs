#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "../../auris-gpui/src/ui/drum_rows.rs"]
mod drum_rows;
#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) use drum_rows::DrumRowsMode;

use auris_i18n::Key as EditorKey;
#[cfg(any(
    test,
    not(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))
))]
use auris_i18n::Language as EditorLanguage;

// Resolve the language when reporting an error so an open project follows locale changes.
#[cfg(all(
    not(test),
    any(feature = "gpui-experiment", feature = "gpui-desktop-probe")
))]
use crate::gpui_roll::ui_language as editor_language;

#[cfg(all(
    not(test),
    not(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))
))]
fn editor_language() -> EditorLanguage {
    EditorLanguage::English
}

#[cfg(test)]
thread_local! {static TEST_LANGUAGE:std::cell::Cell<EditorLanguage>=const{std::cell::Cell::new(EditorLanguage::English)};}
#[cfg(test)]
fn editor_language() -> EditorLanguage {
    TEST_LANGUAGE.get()
}

fn editor_text(key: EditorKey) -> &'static str {
    key.get(editor_language())
}

use std::{
    error::Error,
    path::{Path, PathBuf},
};

use auris_session::prelude::{
    ClipId, DrumRole, Edit, EffectSlot, EffectSlotId, MidiClip, MixerStrip, Note, OfflineOptions,
    ParamTarget, PluginCategory, PluginKind, Session, SessionOptions, TICKS_PER_QUARTER, TempoMap,
    Ticks, TrackId, midi_name,
};

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
use auris_session::prelude::{
    ParamDescriptor, ParamId, Quantize, SignatureMap, TimeSignature, WaveformPeaks,
};

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
use auris_session::prelude::{Destination, Tap};

#[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
use auris_session::prelude::{ClipPreset, ClipRecipe, Glissando, Project};

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "audio_check.rs"]
mod audio_check;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "agent_analysis.rs"]
pub(super) mod agent_analysis;

#[path = "../../auris-gpui/src/ui/key_face.rs"]
#[allow(dead_code)] // The mobile keyboard only builds faces for the visible page.
pub(super) mod key_face;

pub(super) type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub(super) const STEP_TICKS: i64 = TICKS_PER_QUARTER / 4;
pub(super) const BAR: Ticks = Ticks(4 * TICKS_PER_QUARTER);
#[cfg(any(test, target_os = "android"))]
const LEGACY_MAX_BARS: i64 = 32;
// The native sketch shows one fixed octave. GPUI pages through the MIDI range.
const PIANO_KEYS: std::ops::RangeInclusive<u8> = 60..=71;
#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) const ROLL_OCTAVES: std::ops::RangeInclusive<i8> = -1..=9;
const MAX_EFFECTS: usize = 8;

/// One row of the piano roll, listed from the top of the screen down.
pub(super) struct Row {
    pub(super) pitch: u8,
    pub(super) label: String,
    /// Shaded like a black key.
    pub(super) dark: bool,
    /// The tuning's period boundary, independent of the visible MIDI page.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) period_start: bool,
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) lane: Option<(u64, String)>,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) struct TrackRow<'a> {
    pub(super) id: TrackId,
    pub(super) name: &'a str,
    pub(super) untuned: bool,
    pub(super) color: u32,
    pub(super) selected: bool,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) struct ClipRow<'a> {
    pub(super) selected: bool,
    pub(super) id: ClipId,
    pub(super) name: &'a str,
    pub(super) start: Ticks,
    pub(super) length: Ticks,
    pub(super) content_length: Ticks,
    pub(super) muted: bool,
    pub(super) notes: &'a [Note],
    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) glissandi: &'a [Glissando],
    pub(super) audio: Option<AudioPreview<'a>>,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) struct AudioPreview<'a> {
    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) source: auris_session::prelude::SourceId,
    pub(super) peaks: Option<&'a std::sync::Arc<WaveformPeaks>>,
    pub(super) offset_frames: u64,
    pub(super) length_frames: u64,
    pub(super) fades: (u64, u64),
    pub(super) curves: (
        auris_session::prelude::FadeCurve,
        auris_session::prelude::FadeCurve,
    ),
    pub(super) gain_db: f32,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum AudioClipEdit {
    TrimStart(Ticks),
    TrimEnd(Ticks),
    FadeIn(Ticks),
    FadeOut(Ticks),
}

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[derive(Clone, Copy)]
pub(super) enum AudioClipOption {
    FadeIn(auris_session::prelude::FadeCurve),
    FadeOut(auris_session::prelude::FadeCurve),
    ClearFades,
    FollowTempo(bool),
    SourceTempo(Option<f64>),
}

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[derive(Clone, Copy)]
pub(super) enum RoutingChange {
    Destination(Destination),
    SwitchTap(Destination, Tap),
    Remove(Destination, Tap),
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct RollNote {
    pub(super) clip: ClipId,
    pub(super) index: usize,
    pub(super) start: Ticks,
    pub(super) length: Ticks,
    pub(super) pitch: u8,
    pub(super) velocity: f32,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum RollEdit {
    Move { delta: Ticks, pitch: u8 },
    Resize(Ticks),
    Velocity(u8),
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum NoteCommand {
    Cut,
    Pitch(i32),
    Nudge(Ticks),
    Dynamics(u8),
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum BarEdit {
    Copy,
    Paste,
    Duplicate,
    Insert,
    Delete,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
impl RollEdit {
    pub(super) fn preview(self, mut note: RollNote, clip_length: Ticks) -> RollNote {
        match self {
            Self::Move { delta, pitch } => {
                note.start =
                    (note.start + delta).clamp(Ticks::ZERO, (clip_length - note.length).max_zero());
                note.pitch = pitch;
            }
            Self::Resize(end) => note.length = (end.min(clip_length) - note.start).max(Ticks(1)),
            Self::Velocity(value) => note.velocity = f32::from(value) / 127.0,
        }
        note
    }
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) fn roll_translation(
    notes: &[RollNote],
    length: Ticks,
    delta: Ticks,
    pitch: i32,
) -> (Ticks, i32) {
    let first = notes
        .iter()
        .map(|note| note.start)
        .min()
        .unwrap_or_default();
    let last = notes
        .iter()
        .map(|note| note.start + note.length)
        .max()
        .unwrap_or_default();
    let lowest = notes.iter().map(|note| note.pitch).min().unwrap_or(0);
    let highest = notes.iter().map(|note| note.pitch).max().unwrap_or(127);
    (
        delta.clamp(Ticks::ZERO - first, (length - last).max_zero()),
        pitch.clamp(-i32::from(lowest), 127 - i32::from(highest)),
    )
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum TrackSwitch {
    Mute,
    Solo,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum BatchClipEdit {
    Mute(bool),
    Loop,
    Split(Ticks),
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(super) enum ClipAction {
    Copy,
    Cut,
    Delete,
}

#[cfg(any(
    feature = "gpui-desktop-probe",
    all(target_os = "android", feature = "gpui-experiment")
))]
pub(crate) struct VibrationView {
    pub(super) gain: f32,
    pub(super) orbit: (f32, f32),
    pub(super) last: Option<(f32, f32)>,
}
#[cfg(any(
    feature = "gpui-desktop-probe",
    all(target_os = "android", feature = "gpui-experiment")
))]
impl Default for VibrationView {
    fn default() -> Self {
        Self {
            gain: 24.,
            orbit: (-32., 34.),
            last: None,
        }
    }
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
struct ClipDraft {
    revision: u64,
    ids: Vec<ClipId>,
    joining: bool,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "../../auris-gpui/src/ui/untuned.rs"]
mod untuned;

pub(super) struct Editor {
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) drum_mode: DrumRowsMode,
    session: Session,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    untuned: untuned::UntunedTracks,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    problems: Option<auris_session::lint::LintReport>,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) effect_monitor: effect_monitor::EffectMonitor,
    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) vibration: VibrationView,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    audio_check: audio_check::State,
    selected: TrackId,
    selected_clip: Option<ClipId>,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    clip_draft: Option<ClipDraft>,
    document: PathBuf,
    missing_assets: Vec<auris_session::MissingAsset>,
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    clipped_strips: std::collections::HashSet<Option<TrackId>>,
}

#[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(super) enum HistoryTarget<'a> {
    Version(&'a str),
    Branch(u64),
}

impl Editor {
    pub(super) fn open(root: &Path, options: SessionOptions) -> Result<Self> {
        let document = root.join("Sketch/Sketch.auris");
        if document.try_exists()? {
            let editor = Self::open_document(&document, options)?;
            let tracks = &editor.session.project().tracks;
            if tracks.is_empty()
                || tracks
                    .iter()
                    .any(|track| track.kind.as_instrument().is_none())
            {
                return Err(editor_text(EditorKey::MobileEditorInstrumentRequired).into());
            }
            if tracks
                .iter()
                .filter_map(|track| track.kind.note_clips())
                .flatten()
                .any(|clip| clip.start < Ticks::ZERO || clip.length <= Ticks::ZERO)
            {
                return Err(editor_text(EditorKey::MobileEditorClipBounds).into());
            }
            if editor
                .missing_assets
                .iter()
                .any(|asset| asset.kind == auris_session::MissingAssetKind::Audio)
            {
                return Err(editor_text(EditorKey::MobileEditorMissingAudio).into());
            }
            return Ok(editor);
        }
        std::fs::create_dir_all(root)?;
        Self::new_document(&root.join("Sketch.auris"), options)
    }

    pub(super) fn new_document(chosen: &Path, options: SessionOptions) -> Result<Self> {
        let mut session = Session::new(options)?;
        let track = session.add_default_instrument_track("Piano")?;
        session.add_midi_clip(track, "Piano", Ticks::ZERO, BAR)?;
        session.set_loop_region(Ticks::ZERO, BAR);
        session.set_loop_enabled(true);
        Self::save_new_document(session, chosen)
    }

    pub(super) fn save_new_document(mut session: Session, chosen: &Path) -> Result<Self> {
        let document = session.save_as(chosen)?.document;
        session.forget_history();
        let selected = session
            .project()
            .tracks
            .first()
            .map_or(TrackId(0), |track| track.id);
        Ok(Self::with_document(session, document, selected))
    }

    pub(super) fn open_document(document: &Path, options: SessionOptions) -> Result<Self> {
        let mut session = Session::new(options)?;
        let missing_assets = session.open(document)?;
        let selected = session
            .project()
            .tracks
            .first()
            .map_or(TrackId(0), |track| track.id);
        let document = session
            .path()
            .expect("opened session has a path")
            .to_owned();
        let mut editor = Self::with_document(session, document, selected);
        editor.missing_assets = missing_assets;
        Ok(editor)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn adopt_recovery(
        current: &mut Result<Self>,
        mut fresh: Option<Session>,
        recovery: auris_session::RecoveryResult,
        proposed_name: String,
    ) -> Result<(Self, auris_session::RecoveryCleanupJob)> {
        let stale = "The project changed during recovery";
        let session = match (&mut fresh, current.as_mut()) {
            (Some(session), Err(_)) => session,
            (None, Ok(editor)) => &mut editor.session,
            _ => return Err(stale.into()),
        };
        let (missing_assets, cleanup) = session.continue_recover_autosave(recovery).ok_or(stale)?;
        // Only take ownership after successful adoption. Rebuild all editor state
        // so no selection, diagnostics or draft survives from the previous song.
        let session = match fresh {
            Some(session) => session,
            None => {
                std::mem::replace(
                    current,
                    Err(editor_text(EditorKey::MobileProjectClosed).into()),
                )?
                .session
            }
        };
        let selected = session
            .project()
            .tracks
            .first()
            .map_or(TrackId(0), |track| track.id);
        let mut editor = Self::with_document(session, PathBuf::from(proposed_name), selected);
        editor.missing_assets = missing_assets;
        Ok((editor, cleanup))
    }

    fn with_document(session: Session, document: PathBuf, selected: TrackId) -> Self {
        Self {
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            problems: None,
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            effect_monitor: Default::default(),
            #[cfg(any(
                feature = "gpui-desktop-probe",
                all(target_os = "android", feature = "gpui-experiment")
            ))]
            vibration: Default::default(),
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            audio_check: audio_check::State::new(session.revision()),
            session,
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            untuned: Default::default(),
            selected,
            selected_clip: None,
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            drum_mode: DrumRowsMode::Map,
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            clip_draft: None,
            document,
            missing_assets: Vec::new(),
            #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            clipped_strips: Default::default(),
        }
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn missing_assets(&self) -> &[auris_session::MissingAsset] {
        &self.missing_assets
    }

    #[cfg(any(
        all(target_os = "android", feature = "gpui-experiment"),
        all(test, feature = "gpui-desktop-probe")
    ))]
    pub(super) fn opening_notice(&self) -> Option<String> {
        let missing = self.missing_assets();
        let foreign = self.session.saved_by_another_build();
        if missing.is_empty() && foreign.is_none() {
            return None;
        }
        let name = self.document.file_name()?.to_string_lossy();
        let status = crate::gpui_roll::missing_assets::missing_status(missing);
        let language = crate::gpui_roll::ui_language();
        Some(if self.session.path().is_none() {
            status.recovered(language, &name)
        } else {
            status.opened(language, &name, foreign)
        })
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn document(&self) -> &Path {
        &self.document
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn save_document_as(&mut self, path: &Path) -> Result<usize> {
        self.save()?;
        let report = self.session.save_as(path)?;
        self.document = report.document;
        Ok(report.uncollected.len())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn place_pads(
        &mut self,
        track: TrackId,
        samples: Vec<(std::path::PathBuf, auris_session::prelude::AudioBuffer)>,
        target: Option<(u8, bool)>,
    ) -> Result<()> {
        if self.track() != track
            || !self.is_drum()
            || samples.is_empty()
            || (target.is_some() && samples.len() != 1)
        {
            return Err(editor_text(EditorKey::MobileEditorPadInvalid).into());
        }
        self.session.begin_transaction(Edit::LoadSample);
        let result: Result<()> = samples.into_iter().try_for_each(|(file, audio)| {
            let (note, layer) = match target {
                Some(pair) => pair,
                None => (
                    self.session
                        .free_drum_pad_key(track)
                        .ok_or_else(|| editor_text(EditorKey::MobileEditorPadsFull))?,
                    false,
                ),
            };
            let id = self
                .session
                .place_drum_sample(track, note, &file, audio, layer)?;
            if !self
                .session
                .project()
                .audio_sources
                .get(&id)
                .is_some_and(|source| source.path.is_inside())
            {
                return Err(editor_text(EditorKey::MobileEditorDrumSampleCopy).into());
            }
            Ok(())
        });
        if result.is_ok() {
            self.session.end_transaction();
        } else {
            self.session.revert_transaction();
        }
        result
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn pad_session(&mut self, track: TrackId, revision: u64) -> Result<&mut Session> {
        if self.track() != track || self.session.revision() != revision || !self.is_drum() {
            return Err(editor_text(EditorKey::MobileEditorKitChanged).into());
        }
        Ok(&mut self.session)
    }

    /// SAF provides a temporary copy. Keep the edit only when the session collected it.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn place_recordings(
        &mut self,
        track: TrackId,
        samples: Vec<(std::path::PathBuf, auris_session::prelude::AudioBuffer)>,
        replace: bool,
    ) -> Result<()> {
        if self.track() != track || self.is_drum() || self.current_instrument().is_none() {
            return Err(editor_text(EditorKey::MobileEditorMelodyRequired).into());
        }
        self.session.begin_transaction(Edit::LoadSample);
        let result = self
            .session
            .place_samples(track, samples, replace)
            .map_err(Box::<dyn Error>::from)
            .and_then(|sources| {
                if sources.iter().all(|id| {
                    self.session
                        .project()
                        .audio_sources
                        .get(id)
                        .is_some_and(|source| source.path.is_inside())
                }) {
                    Ok(())
                } else {
                    Err(editor_text(EditorKey::MobileEditorRecordingCopy).into())
                }
            });
        if result.is_ok() {
            self.session.end_transaction();
        } else {
            self.session.revert_transaction();
        }
        result
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn sample_session(&mut self, track: TrackId, revision: u64) -> Result<&mut Session> {
        if self.track() != track
            || self.session.revision() != revision
            || self.current_instrument() != Some(auris_session::prelude::SAMPLER_ID)
            || !self.session.track_plays_recordings(track)
        {
            return Err(editor_text(EditorKey::MobileEditorMapChanged).into());
        }
        Ok(&mut self.session)
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn place_imported_audio(
        &mut self,
        source: &Path,
        audio: auris_session::prelude::AudioBuffer,
        at: Ticks,
    ) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::ImportAudio);
        let result = self
            .session
            .place_audio(source, audio, at)
            .map_err(Box::<dyn Error>::from)
            .and_then(|clip| {
                let project = self.session.project();
                let copied = project
                    .audio_clip(clip)
                    .and_then(|clip| project.audio_sources.get(&clip.source))
                    .is_some_and(|source| source.path.is_inside());
                if !copied {
                    return Err(editor_text(EditorKey::MobileEditorAudioCopy).into());
                }
                self.select_clip(clip)
            });
        if result.is_ok() {
            self.finish_timeline_edit(follow);
        } else {
            self.session.revert_transaction();
        }
        result
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn prepare_midi_export(&self, path: &Path) -> auris_session::MidiExportJob {
        self.session.begin_midi_export(path)
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn publish_midi_export(
        &self,
        result: auris_session::MidiExportResult,
    ) -> Result<auris_session::MidiExportReport> {
        Ok(self
            .session
            .continue_midi_export(result, &std::sync::atomic::AtomicBool::new(false))?
            .ok_or_else(|| editor_text(EditorKey::MobileEditorExportChanged))?)
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn prepare_project_copy(
        &mut self,
        directory: &Path,
    ) -> Result<auris_session::SaveJob> {
        let name = self
            .document
            .file_name()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorFileNameMissing))?;
        Ok(self.session.begin_save_as(&directory.join(name))?)
    }

    #[cfg(any(test, feature = "gpui-experiment"))]
    pub(super) fn rename_document(&mut self, path: &Path) -> Result<()> {
        self.save()?;
        self.session.rename_saved_document(path)?;
        self.document = self
            .session
            .path()
            .expect("renamed session has a path")
            .to_owned();
        Ok(())
    }

    /// The selected track, falling back to the first when an undo removed it.
    pub(super) fn track(&self) -> TrackId {
        let project = self.session.project();
        if let Some(track) = self.selected_clip.and_then(|id| project.track_of_clip(id)) {
            return track;
        }
        if project.track(self.selected).is_some() {
            self.selected
        } else {
            // An untouched desktop project can be saved before it has any tracks.
            project.tracks.first().map_or(TrackId(0), |track| track.id)
        }
    }

    /// Capture the exact roll selection, ignoring stale notes from another clip or edit.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn agent_selection(&self, notes: &[RollNote]) -> serde_json::Value {
        let project = self.session.project();
        let track = self.track();
        let primary = self
            .selected_clip
            .filter(|id| project.track_of_clip(*id) == Some(track))
            .or_else(|| self.clip().map(|clip| clip.id));
        let clips = self
            .drag_selection()
            .iter()
            .copied()
            .chain(primary)
            .collect();
        let indices = notes
            .iter()
            .filter(|note| Some(note.clip) == primary)
            .map(|note| (note.index, *note))
            .collect::<std::collections::BTreeMap<_, _>>();
        let selected = self
            .roll_notes()
            .filter(|note| indices.get(&note.index) == Some(note))
            .map(|note| note.index)
            .collect();
        crate::agent_selection::context(&self.session, Some(track), primary, &clips, &selected)
    }

    fn clip(&self) -> Option<&MidiClip> {
        let clips = self
            .session
            .project()
            .track(self.track())?
            .kind
            .note_clips()?;
        self.selected_clip
            .and_then(|id| clips.iter().find(|clip| clip.id == id))
            .or_else(|| clips.iter().min_by_key(|clip| (clip.start, clip.id.0)))
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn agent_clip(&self) -> Option<&MidiClip> {
        self.clip().filter(|clip| !clip.notes.is_empty())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn save_agent_clip(
        &self,
        directory: &std::path::Path,
    ) -> std::result::Result<std::path::PathBuf, String> {
        let clip = self
            .agent_clip()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorNotesRequired))?;
        let project = self.session.project();
        auris_session::midi_reference::MidiReference::from_clip(
            clip,
            project.tempo_map.clone(),
            project.signatures.clone(),
        )?
        .save_snapshot(directory)
    }

    pub(super) fn is_drum(&self) -> bool {
        self.session
            .project()
            .track(self.track())
            .is_some_and(|track| track.kind.is_drum())
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        self.rows_for(PIANO_KEYS)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn octave_rows(&self, octave: i8) -> Vec<Row> {
        if self.is_drum() {
            return self.drum_roll_rows();
        }
        let start = ((octave.clamp(*ROLL_OCTAVES.start(), *ROLL_OCTAVES.end()) + 1) * 12) as u8;
        self.rows_for(start..=(start + 11).min(127))
    }

    pub(super) fn rows_for(&self, pitches: std::ops::RangeInclusive<u8>) -> Vec<Row> {
        if self.is_drum() {
            return self.drum_rows();
        }
        let tuning = self.session.tuning();
        pitches
            .rev()
            .map(|pitch| {
                let face = key_face::key_face(tuning, pitch);
                Row {
                    pitch,
                    label: key_face::sounding_name(tuning, pitch),
                    dark: face.black,
                    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
                    period_start: face.period_start,
                    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
                    lane: None,
                }
            })
            .collect()
    }

    // The lane manager edits the authored map only. The roll also exposes
    // unmapped hits, including those in neighbouring clips on this track.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn drum_roll_rows(&self) -> Vec<Row> {
        let track = self.track();
        let map = self.session.drum_assignments(track).unwrap_or_default();
        let pitches = self
            .session
            .project()
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .into_iter()
            .flat_map(|instrument| &instrument.clips)
            .flat_map(|clip| clip.notes.iter().map(|n| n.pitch));
        drum_rows::rows_for(&map, pitches, self.drum_mode)
            .into_iter()
            .map(|row| Row {
                pitch: row.pitch,
                #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
                lane: row.lane.map(|id| (id, row.name.clone())),
                label: if !row.name.is_empty() {
                    row.name
                } else if let Some(role) = row.roles.first() {
                    role_name(*role).to_owned()
                } else {
                    midi_name(i32::from(row.pitch))
                },
                period_start: false,
                dark: false,
            })
            .collect()
    }

    fn drum_rows(&self) -> Vec<Row> {
        self.session
            .drum_lanes(self.track())
            .unwrap_or_default()
            .into_iter()
            .map(|lane| Row {
                pitch: lane.note,
                #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
                lane: Some((lane.id, lane.name.clone())),
                label: if !lane.name.is_empty() {
                    lane.name
                } else if let Some(role) = lane.roles.first() {
                    role_name(*role).to_string()
                } else {
                    midi_name(i32::from(lane.note))
                },
                dark: false,
                #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
                period_start: false,
            })
            .collect()
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn edit_drum_source(
        &mut self,
        path: Option<&Path>,
        edit: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let old_track = self.track();
        let before = self.session.drum_map_source(old_track);
        edit(self)?;
        let track = self.track();
        let Some(source) = self.session.drum_map_source(track) else {
            return Ok(());
        };
        if track != old_track || before.as_ref() != Some(&source) {
            let map = path
                .and_then(|path| {
                    auris_session::DrumMapBook::load_at(path)
                        .map_for(&source)
                        .map(|saved| saved.map.clone())
                })
                .or_else(|| self.session.suggested_drum_map(track));
            if let Some(map) = map {
                self.session.set_drum_source_map(track, map)?;
            }
        }
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn remember_drum_map(
        &self,
        track: TrackId,
        path: &Path,
    ) -> std::result::Result<(), auris_session::SessionError> {
        let session = self.session();
        if let (Some(entry), Some(source), Some(map)) = (
            session.project().track(track),
            session.drum_map_source(track),
            session.drum_assignments(track),
        ) {
            auris_session::DrumMapBook::keep_saved_at(path, &entry.name, source, map)?;
        }
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn add_drum_lane(&mut self, track: TrackId, note: u8) -> Result<u64> {
        Ok(self.session.add_drum_lane(track, note, "")?)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn lane_index(rows: &[Row], lane: u64) -> Option<usize> {
        rows.iter()
            .position(|row| row.lane.as_ref().is_some_and(|(id, _)| *id == lane))
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn remap_lane(
        &mut self,
        track: TrackId,
        lane: u64,
        note: u8,
        move_hits: bool,
    ) -> Result<()> {
        self.session
            .set_drum_lane_note(track, lane, note, move_hits)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn move_lane(&mut self, track: TrackId, lane: u64, offset: i32) -> Result<()> {
        self.session.move_drum_lane(track, lane, offset)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn assign_lane_role(
        &mut self,
        track: TrackId,
        lane: u64,
        role: DrumRole,
        enabled: bool,
    ) -> Result<()> {
        self.session
            .set_drum_lane_role(track, lane, role, enabled)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn rename_drum_lane(&mut self, track: TrackId, lane: u64, name: &str) -> Result<()> {
        self.session.rename_drum_lane(track, lane, name)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn remove_drum_lane(&mut self, track: TrackId, lane: u64) -> Result<()> {
        self.session.remove_drum_lane(track, lane)?;
        Ok(())
    }

    pub(super) fn notes(&self) -> impl Iterator<Item = (i64, u8)> + '_ {
        self.clip()
            .into_iter()
            .flat_map(|clip| &clip.notes)
            .map(|note| (note.start.raw() / STEP_TICKS, note.pitch))
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn roll_notes(&self) -> impl Iterator<Item = RollNote> + '_ {
        self.clip().into_iter().flat_map(|clip| {
            clip.notes
                .iter()
                .enumerate()
                .map(move |(index, note)| RollNote {
                    clip: clip.id,
                    index,
                    start: note.start,
                    length: note.length,
                    pitch: note.pitch,
                    velocity: note.velocity,
                })
        })
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_roll_note(&mut self, note: RollNote, edit: RollEdit) -> Result<()> {
        if self.roll_notes().nth(note.index) != Some(note) {
            return Err(editor_text(EditorKey::MobileEditorNoteChanged).into());
        }
        let next = edit.preview(note, self.length());
        match edit {
            RollEdit::Move { delta, pitch } => {
                self.move_roll_notes(&[note], delta, i32::from(pitch) - i32::from(note.pitch))?
            }
            RollEdit::Resize(_) => {
                self.session
                    .resize_note(note.clip, note.index, note.start + next.length)?
            }
            RollEdit::Velocity(_) => {
                self.session
                    .set_note_velocity(note.clip, &[note.index], next.velocity)?
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_project_grid(&mut self, division: Ticks) {
        self.session.set_grid(division);
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn quantize_roll_notes(
        &mut self,
        notes: &[RollNote],
        mode: Quantize,
    ) -> Result<usize> {
        let clip = self.roll_selection_clip(notes)?;
        let indices: Vec<_> = notes.iter().map(|note| note.index).collect();
        // Match the desktop command even when Smart follows the current zoom.
        let grid = self.session.project().grid;
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::QuantizeNotes);
        match self.session.quantize_notes(clip, &indices, grid, mode) {
            Ok(count) => {
                self.finish_timeline_edit(follow);
                Ok(count)
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_roll_notes(&mut self, notes: &[RollNote]) -> Result<()> {
        let clip = self.roll_selection_clip(notes)?;
        let indices: Vec<_> = notes.iter().map(|note| note.index).collect();
        self.session.remove_notes(clip, &indices)?;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn move_roll_notes(
        &mut self,
        notes: &[RollNote],
        delta: Ticks,
        pitch: i32,
    ) -> Result<()> {
        let clip = self.roll_selection_clip(notes)?;
        let (delta, pitch) = roll_translation(notes, self.length(), delta, pitch);
        let origins: Vec<_> = notes
            .iter()
            .map(|note| (note.index, note.start, note.pitch))
            .collect();
        self.session.begin_transaction(Edit::MoveNotes);
        if let Err(error) = self.session.move_notes(clip, &origins, delta, pitch) {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.session.end_transaction();
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn roll_preview(
        &self,
        notes: &[RollNote],
    ) -> Result<auris_session::NoteSelectionPreview> {
        let clip = self.roll_selection_clip(notes)?;
        let indices: Vec<_> = notes.iter().map(|note| note.index).collect();
        self.session
            .note_selection_preview(clip, &indices)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorPreviewNotes).into())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn roll_selection_clip(&self, notes: &[RollNote]) -> Result<ClipId> {
        let clip = notes
            .first()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorSelectNote))?
            .clip;
        let active: Vec<_> = self.roll_notes().collect();
        if notes
            .iter()
            .any(|note| active.get(note.index) != Some(note))
        {
            return Err(editor_text(EditorKey::MobileEditorNotesChanged).into());
        }
        Ok(clip)
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clipboard(&self) -> &auris_session::Clipboard {
        self.session.clipboard()
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn copy_roll_notes(&mut self, notes: &[RollNote]) -> Result<()> {
        let clip = self.roll_selection_clip(notes)?;
        let indices: Vec<_> = notes.iter().map(|note| note.index).collect();
        self.session.copy_notes(clip, &indices);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn command_roll_notes(
        &mut self,
        notes: &[RollNote],
        command: NoteCommand,
    ) -> Result<()> {
        let clip = self.roll_selection_clip(notes)?;
        let indices = || notes.iter().map(|note| note.index).collect::<Vec<_>>();
        let origins = || {
            notes
                .iter()
                .map(|n| (n.index, n.start, n.pitch))
                .collect::<Vec<_>>()
        };
        match command {
            NoteCommand::Cut => {
                self.session.cut_notes(clip, &indices())?;
            }
            NoteCommand::Pitch(shift) if self.is_drum() => {
                let pitches: Vec<_> = self.drum_roll_rows().iter().map(|row| row.pitch).collect();
                self.session
                    .move_drum_notes_by_row(clip, &origins(), &pitches, -shift)?;
            }
            NoteCommand::Pitch(shift) => self.session.transpose_notes(clip, &indices(), shift)?,
            NoteCommand::Nudge(delta) => self.session.move_notes(clip, &origins(), delta, 0)?,
            NoteCommand::Dynamics(midi) => {
                self.session
                    .set_note_velocity(clip, &indices(), f32::from(midi) / 127.0)?
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn duplicate_roll_notes(&mut self, notes: &[RollNote]) -> Result<Vec<RollNote>> {
        let clip = self.roll_selection_clip(notes)?;
        let indices: Vec<_> = notes.iter().map(|note| note.index).collect();
        self.add_roll_notes(Edit::DuplicateNotes, |session| {
            session.duplicate_notes(clip, &indices)
        })
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn paste_roll_notes(&mut self, at: Ticks) -> Result<Vec<RollNote>> {
        let clip = self
            .clip()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorMidiRequired))?
            .id;
        self.add_roll_notes(Edit::PasteNotes, |session| session.paste_notes(clip, at))
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn add_roll_notes(
        &mut self,
        edit: Edit,
        operation: impl FnOnce(
            &mut Session,
        ) -> std::result::Result<Vec<usize>, auris_session::SessionError>,
    ) -> Result<Vec<RollNote>> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(edit);
        match operation(&mut self.session) {
            Ok(indices) => {
                self.finish_timeline_edit(follow);
                Ok(self
                    .roll_notes()
                    .filter(|note| indices.binary_search(&note.index).is_ok())
                    .collect())
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_bar(&mut self, bar: u32, operation: BarEdit) -> Result<()> {
        if !self.roll_bars().is_some_and(|bars| bars.contains(&bar)) {
            return Err(editor_text(EditorKey::MobileEditorClipBar).into());
        }
        let clip = self
            .clip()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorMidiRequired))?;
        let id = clip.id;
        let signatures = self.signatures();
        let start = signatures.bar_start(bar);
        let end = signatures.bar_start(bar.saturating_add(1));
        let next = signatures.bar_start(bar.saturating_add(2));
        let range = start - clip.start..end - clip.start;
        if matches!(operation, BarEdit::Copy) {
            self.session.copy_clip_time(id, range)?;
            return Ok(());
        }
        let edit = match operation {
            BarEdit::Paste => Edit::PasteNotes,
            BarEdit::Duplicate => Edit::DuplicateNotes,
            BarEdit::Insert => Edit::InsertClipTime,
            BarEdit::Delete => Edit::DeleteClipTime,
            BarEdit::Copy => unreachable!("copy does not change the document"),
        };
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(edit);
        let result = match operation {
            BarEdit::Paste => self
                .session
                .paste_clip_time(id, range.start.max_zero(), end - start),
            BarEdit::Duplicate => self.session.duplicate_clip_time(id, range, next - end),
            BarEdit::Insert => {
                self.session
                    .insert_clip_time(id, range.start.max_zero(), end - start)
            }
            BarEdit::Delete => self.session.delete_clip_time(id, range),
            BarEdit::Copy => unreachable!("copy does not change the document"),
        };
        if let Err(error) = result {
            self.session.revert_transaction();
            return Err(error.into());
        }
        if matches!(operation, BarEdit::Delete)
            && !follow
            && let Some((start, end)) = self.loop_region()
            && end > self.timeline_end()
        {
            let end = self.timeline_end();
            self.session.set_loop_region(start.min(end), end);
        }
        self.finish_timeline_edit(follow);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn edit_roll_event(
        &mut self,
        clip: ClipId,
        event: auris_session::EventRef,
        edit: auris_session::EventEdit,
    ) -> Result<auris_session::EventRef> {
        Ok(self.session.edit_clip_event(clip, event, edit)?)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn edit_roll_curve(
        &mut self,
        clip: ClipId,
        which: auris_session::prelude::ClipCurve,
        from: Option<Ticks>,
        point: auris_session::prelude::CurvePoint,
    ) -> Result<()> {
        if let Some(from) = from {
            self.session
                .move_curve_point(clip, which, from, point.at, point.value)
                .ok_or_else(|| editor_text(EditorKey::MobileEditorCurvePoint))?;
        } else {
            self.session
                .set_curve_point(clip, which, point.at, point.value);
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn erase_roll_curve(
        &mut self,
        clip: ClipId,
        which: auris_session::prelude::ClipCurve,
        at: Option<Ticks>,
    ) -> Result<()> {
        if self.roll_clip() != Some(clip) {
            return Err(auris_i18n::Key::MobileCurveChanged
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        if let Some(at) = at {
            self.session.remove_curve_point(clip, which, at);
        } else {
            self.session.clear_curve(clip, which);
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn bake_run(
        &mut self,
        clip: ClipId,
        line: &auris_session::prelude::Glissando,
    ) -> Result<()> {
        if self.clip().map(|c| c.id) != Some(clip)
            || self.session.glissando(clip, line.id) != Some(line)
        {
            return Err(editor_text(EditorKey::MobileEditorGlissandoChanged).into());
        }
        self.session.bake_glissando(clip, line.id)?;
        Ok(())
    }

    /// One stroke is one undo step, including when a later hit fails validation.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn add_drum_hits(
        &mut self,
        clip: ClipId,
        hits: &std::collections::BTreeSet<(u8, Ticks)>,
        step: Ticks,
    ) -> Result<bool> {
        if self.roll_clip() != Some(clip) || !self.is_drum() {
            return Err(editor_text(EditorKey::MobileEditorDrumClip).into());
        }
        let rows = self.drum_roll_rows();
        let length = self.length();
        let existing: std::collections::BTreeSet<_> =
            self.roll_notes().map(|n| (n.pitch, n.start)).collect();
        let pending: Vec<_> = hits.difference(&existing).copied().collect();
        if pending.is_empty() {
            return Ok(false);
        }
        if step <= Ticks::ZERO
            || pending.iter().any(|(pitch, start)| {
                *start < Ticks::ZERO
                    || *start >= length
                    || !rows.iter().any(|row| row.pitch == *pitch)
            })
        {
            return Err(editor_text(EditorKey::MobileEditorDrumLanesChanged).into());
        }
        self.session.begin_transaction(Edit::AddNote);
        for (pitch, start) in pending {
            if let Err(err) = self
                .session
                .add_note(clip, Note::new(pitch, start, step.min(length - start)))
            {
                self.session.revert_transaction();
                return Err(err.into());
            }
        }
        self.session.end_transaction();
        Ok(true)
    }

    /// Commit a finished pointer gesture once, rejecting a stale preview.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn commit_run(
        &mut self,
        clip: ClipId,
        before: Option<&auris_session::prelude::Glissando>,
        after: Option<auris_session::prelude::Glissando>,
    ) -> Result<()> {
        if self.clip().map(|c| c.id) != Some(clip) {
            return Err(editor_text(EditorKey::MobileEditorClipChanged).into());
        }
        if let Some(old) = before {
            if self.session.glissando(clip, old.id) != Some(old) {
                return Err(editor_text(EditorKey::MobileEditorGlissandoChanged).into());
            }
            match after {
                Some(line) if line != *old => self.session.set_glissando(clip, line)?,
                None => self.session.remove_glissando(clip, old.id)?,
                _ => {}
            }
        } else if let Some(line) = after {
            let [a, b] = line.path.as_slice() else {
                return Err(editor_text(EditorKey::MobileEditorEndpoints).into());
            };
            self.session
                .add_glissando(clip, (a.at, a.value), (b.at, b.value), line.steps)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn roll_glissandi(&self, clip: ClipId) -> &[auris_session::prelude::Glissando] {
        self.session.glissandi(clip)
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn accompany_selection(&mut self, clip: ClipId) -> Result<String> {
        if self.roll_clip() != Some(clip) {
            return Err(auris_i18n::Key::NoClipToAccompany
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        let seed = self.session.fresh_seed();
        Ok(crate::gpui_roll::part_recipe::accompany(
            &mut self.session,
            clip,
            seed,
            crate::gpui_roll::ui_language(),
        )?)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn roll_clip(&self) -> Option<ClipId> {
        self.clip().map(|clip| clip.id)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn roll_bars(&self) -> Option<std::ops::RangeInclusive<u32>> {
        let clip = self.clip()?;
        if clip.start < Ticks::ZERO || clip.length <= Ticks::ZERO {
            return None;
        }
        let signatures = self.signatures();
        Some(signatures.bar_of(clip.start)..=signatures.bar_of(clip.end() - Ticks(1)))
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn signatures(&self) -> &SignatureMap {
        &self.session.project().signatures
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn harmony(&self) -> &auris_session::prelude::Harmony {
        self.session.harmony()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_harmony_key(&mut self, at: Ticks, text: &str) -> Result<()> {
        let key = auris_session::prelude::MusicalKey::parse(text)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorKeyExample))?;
        self.session.set_key(at, key);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_harmony_chord(&mut self, at: Ticks, text: &str) -> Result<()> {
        if self.session.set_chord_from_text(at, text) {
            Ok(())
        } else {
            Err(editor_text(EditorKey::MobileEditorChordExample).into())
        }
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn move_harmony_chord(&mut self, from: Ticks, to: Ticks) -> Result<()> {
        if from != to {
            self.session.move_chord(from, to);
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn stamp_harmony(&mut self, at: Ticks, text: &str) -> Result<()> {
        let chart = auris_session::prelude::Chart::parse(text)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorProgressionExample))?;
        let at = self.session.snap_harmony(at);
        let chart = chart.spelled_in(self.session.harmony().key_at(at));
        self.session
            .stamp_progression(&chart, at, chart.bar_count());
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn refresh_tuning_warnings(&mut self) -> usize {
        self.untuned.refresh(&mut self.session).len()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn choose_tuning(
        &mut self,
        preset: auris_session::prelude::TuningPreset,
    ) -> Result<()> {
        self.session.set_tuning_preset(preset)?;
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn tune_reference(&mut self, hz: f64) -> Result<()> {
        self.session
            .set_tuning_reference(self.session.tuning().reference_key(), hz)?;
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn import_tuning(&mut self, path: &Path, keyboard: bool) -> Result<()> {
        if keyboard {
            self.session.apply_keyboard_map(path)?;
        } else {
            self.session.import_scala(path, None)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn apply_progression(
        &mut self,
        name: Option<&str>,
        from: Ticks,
        bars: usize,
        to: Ticks,
    ) -> Result<()> {
        if let Some(name) = name {
            self.session.stamp_named_progression(name, from, bars)?;
        } else {
            self.session.clear_harmony(from, to);
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_harmony_key(&mut self, at: Ticks) -> Result<()> {
        self.session.remove_key(at);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_harmony_chord(&mut self, at: Ticks) -> Result<()> {
        self.session.remove_chord(at);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn tempo_map(&self) -> &TempoMap {
        &self.session.project().tempo_map
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn loop_region(&self) -> Option<(Ticks, Ticks)> {
        self.session.project().loop_region
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clear_single_beat(&mut self, at: Ticks) -> bool {
        let Some((start, end)) = self.loop_region() else {
            return false;
        };
        if !self.session.project().loop_enabled || !(start..end).contains(&at) {
            return false;
        }
        let map = self.signatures();
        let beat = map.signature_at(start).ticks_per_beat();
        if (start - map.bar_floor(start)).raw() % beat.raw() != 0
            || end != (start + beat).min(self.timeline_end())
        {
            return false;
        }
        self.session.set_loop_enabled(false);
        self.session.set_loop_region(Ticks::ZERO, Ticks::ZERO);
        true
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_roll_loop(&mut self, start: Ticks, end: Ticks) -> Result<()> {
        if start < Ticks::ZERO || end > self.timeline_end() || end <= start {
            return Err(editor_text(EditorKey::MobileEditorLoopBounds).into());
        }
        if self.loop_region() != Some((start, end)) {
            self.session.set_loop_region(start, end);
        }
        self.session.set_loop_enabled(true);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn edit_punch(&mut self, edit: impl FnOnce(&mut Session)) -> Result<()> {
        if self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorPunchRecording).into());
        }
        edit(&mut self.session);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_section(&mut self, at: Ticks, label: Option<String>) -> Result<()> {
        self.session.set_section(at, label);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn remove_section(&mut self, at: Ticks) -> Result<()> {
        self.session.remove_section(at);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn move_section(&mut self, from: Ticks, to: Ticks) -> Result<()> {
        self.session.move_section(from, to);
        Ok(())
    }

    pub(super) fn toggle(&mut self, step: i32, pitch: i32) -> Result<()> {
        let pitch = u8::try_from(pitch)
            .ok()
            .filter(|pitch| self.rows().iter().any(|row| row.pitch == *pitch))
            .ok_or_else(|| editor_text(EditorKey::MobileEditorNoteBounds))?;
        self.toggle_pitch(
            Ticks(i64::from(step) * STEP_TICKS),
            Ticks(STEP_TICKS),
            pitch,
        )
        .map(|_| ())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_roll_note(
        &mut self,
        start: Ticks,
        duration: Ticks,
        pitch: u8,
    ) -> Result<bool> {
        if pitch > 127
            || (self.is_drum() && !self.drum_roll_rows().iter().any(|row| row.pitch == pitch))
        {
            return Err(editor_text(EditorKey::MobileEditorNoteBounds).into());
        }
        self.toggle_pitch(start, duration, pitch)
    }

    fn toggle_pitch(&mut self, start: Ticks, duration: Ticks, pitch: u8) -> Result<bool> {
        let length = self.length();
        if start < Ticks::ZERO || start >= length || duration <= Ticks::ZERO {
            return Err(editor_text(EditorKey::MobileEditorNoteBounds).into());
        }
        let clip = self
            .clip()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorMidiRequired))?;
        let existing = clip
            .notes
            .iter()
            .position(|note| note.start == start && note.pitch == pitch);
        let clip = clip.id;
        if let Some(index) = existing {
            self.session.remove_notes(clip, &[index])?;
            Ok(false)
        } else {
            self.session
                .add_note(clip, Note::new(pitch, start, duration.min(length - start)))?;
            Ok(true)
        }
    }

    pub(super) fn length(&self) -> Ticks {
        self.clip().map_or(Ticks::ZERO, |clip| clip.length)
    }

    pub(super) fn clip_start(&self) -> Ticks {
        self.clip().map_or(Ticks::ZERO, |clip| clip.start)
    }

    pub(super) fn timeline_end(&self) -> Ticks {
        let end = self.session.project().end_tick();
        if end > Ticks::ZERO {
            end
        } else {
            self.session.signature_at(Ticks::ZERO).ticks_per_bar()
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clip_rows(&self, track: TrackId) -> impl DoubleEndedIterator<Item = ClipRow<'_>> {
        let selected = self
            .selected_clip
            .filter(|&id| self.session.project().track_of_clip(id).is_some())
            .or_else(|| self.clip().map(|clip| clip.id));
        let kind = self.session.project().track(track).map(|track| &track.kind);
        let notes = kind
            .and_then(|kind| kind.note_clips())
            .into_iter()
            .flatten();
        let audio = kind
            .and_then(|kind| kind.as_audio())
            .into_iter()
            .flat_map(|track| &track.clips);
        notes
            .map(move |clip| ClipRow {
                selected: selected == Some(clip.id),
                id: clip.id,
                name: &clip.name,
                start: clip.start,
                length: clip.sounding_length(),
                content_length: clip.length,
                muted: clip.muted,
                notes: &clip.notes,
                #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
                glissandi: &clip.glissandi,
                audio: None,
            })
            .chain(audio.map(move |clip| ClipRow {
                selected: selected == Some(clip.id),
                id: clip.id,
                name: &clip.name,
                start: clip.start,
                length: self.session.project().audio_clip_sounding_ticks(clip),
                content_length: self.session.audio_clip_length_ticks(clip),
                muted: clip.muted,
                notes: &[],
                #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
                glissandi: &[],
                audio: Some(AudioPreview {
                    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
                    source: clip.source,
                    peaks: self.session.waveform(clip.source),
                    offset_frames: clip.offset_frames,
                    length_frames: clip.length_frames,
                    fades: (clip.fade_in_frames, clip.fade_out_frames),
                    curves: (clip.fade_in_curve, clip.fade_out_curve),
                    gain_db: clip.gain_db,
                }),
            }))
    }

    /// Validate a diagnostic before changing the selection. Note indices belong to one revision.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn select_failed_lyric(
        &mut self,
        revision: u64,
        track: TrackId,
        clip: ClipId,
        index: usize,
    ) -> Option<Ticks> {
        if self.session.revision() != revision {
            return None;
        }
        let project = self.session.project();
        let (owner, source) = project.midi_clip(clip)?;
        if owner != track || !project.track(track)?.kind.is_singer() {
            return None;
        }
        let start = source.start + source.notes.get(index)?.start;
        self.select_clip(clip).ok()?;
        Some(start)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn select_clip(&mut self, id: ClipId) -> Result<()> {
        #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
        {
            self.clip_draft = None;
        }
        self.selected = self
            .session
            .project()
            .track_of_clip(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?;
        self.selected_clip = Some(id);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clip_fits_track(&self, id: ClipId, track: TrackId) -> bool {
        self.session.clip_fits_track(id, track)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn add_clip(&mut self, track: TrackId, start: Ticks, end: Ticks) -> Result<()> {
        if start < Ticks::ZERO || end <= start {
            return Err(editor_text(EditorKey::MobileEditorClipLength).into());
        }
        let name = self
            .session
            .project()
            .track(track)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorTrackMissing))?
            .name
            .clone();
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::AddClip);
        match self.session.add_midi_clip(track, name, start, end - start) {
            Ok(id) => {
                self.finish_timeline_edit(follow);
                self.select_clip(id)
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn move_clip(
        &mut self,
        id: ClipId,
        origin: Ticks,
        track: TrackId,
        start: Ticks,
    ) -> Result<usize> {
        let source = self
            .session
            .project()
            .track_of_clip(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?;
        let old_start = self
            .session
            .clip_start(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?;
        if old_start != origin {
            return Err(editor_text(EditorKey::MobileEditorClipMoved).into());
        }
        let length = self
            .session
            .clip_sounding_length(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?;
        if start < Ticks::ZERO || start.raw().checked_add(length.raw()).is_none() {
            return Err(editor_text(EditorKey::MobileEditorClipPosition).into());
        }
        if !self.clip_fits_track(id, track) {
            return Err(editor_text(EditorKey::MobileEditorDropTrack).into());
        }
        if start == origin && track == source {
            return Ok(0);
        }
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::MoveClip);
        let result = self
            .session
            .move_clips_to_track(&[(id, track)])
            .and_then(|()| {
                if start == origin {
                    Ok(())
                } else {
                    self.session.move_clip(id, start)
                }
            });
        if let Err(error) = result {
            self.session.revert_transaction();
            return Err(error.into());
        }
        let joins = self.session.crossfade_landings(&[id]);
        self.finish_timeline_edit(follow);
        self.select_clip(id)?;
        Ok(joins)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_audio_clip(&mut self, id: ClipId, edit: AudioClipEdit) -> Result<()> {
        let project = self.session.project();
        let clip = project
            .audio_clip(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorAudioMissing))?;
        let content = project.audio_clip_length_ticks(clip);
        let sounding = project.audio_clip_sounding_ticks(clip);
        match edit {
            AudioClipEdit::FadeIn(at) | AudioClipEdit::FadeOut(at) => {
                let fade_in = matches!(edit, AudioClipEdit::FadeIn(_));
                let distance = if fade_in {
                    at - clip.start
                } else {
                    clip.start + sounding - at
                };
                let fraction =
                    (distance.raw() as f64 / content.raw().max(1) as f64).clamp(0.0, 1.0);
                let frames = (fraction * clip.length_frames as f64).round() as u64;
                let (input, output) = if fade_in {
                    (
                        frames.min(clip.length_frames.saturating_sub(clip.fade_out_frames)),
                        clip.fade_out_frames,
                    )
                } else {
                    (
                        clip.fade_in_frames,
                        frames.min(clip.length_frames.saturating_sub(clip.fade_in_frames)),
                    )
                };
                self.session.set_clip_fades(id, input, output)?;
            }
            AudioClipEdit::TrimStart(at) | AudioClipEdit::TrimEnd(at) => {
                let follow = self.follow_timeline_loop();
                self.session.begin_transaction(Edit::ResizeClip);
                let result = if matches!(edit, AudioClipEdit::TrimStart(_)) {
                    self.session.trim_clip_start(id, at)
                } else {
                    self.session.resize_clip(id, at)
                };
                if let Err(error) = result {
                    self.session.revert_transaction();
                    return Err(error.into());
                }
                self.finish_timeline_edit(follow);
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn split_clip(&mut self, id: ClipId, at: Ticks) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::SplitClip);
        match self.session.split_clip(id, at) {
            Ok(right) => {
                self.finish_timeline_edit(follow);
                self.select_clip(right)
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn copy_clip(&mut self, id: ClipId) -> Result<()> {
        self.edit_clips(&[id], ClipAction::Copy)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn cut_clip(&mut self, id: ClipId) -> Result<()> {
        self.edit_clips(&[id], ClipAction::Cut)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn edit_clips(&mut self, ids: &[ClipId], action: ClipAction) -> Result<()> {
        let edit = match action {
            ClipAction::Copy => {
                self.session.copy_clips(ids);
                return Ok(());
            }
            ClipAction::Cut => Edit::CutClips,
            ClipAction::Delete => Edit::DeleteClip,
        };
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(edit);
        let result = if matches!(action, ClipAction::Cut) {
            self.session.cut_clips(ids).map(|_| ())
        } else {
            self.session.remove_clips(ids)
        };
        if let Err(error) = result {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.finish_timeline_edit(follow);
        if self.selected_clip.is_some_and(|id| ids.contains(&id)) {
            self.selected_clip = None;
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn paste_clip(&mut self, at: Ticks) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::PasteClips);
        match self.session.paste_clips(self.track(), at) {
            Ok(ids) => {
                self.finish_timeline_edit(follow);
                if let Some(&id) = ids.first() {
                    self.select_clip(id)?;
                }
                Ok(())
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn duplicate_clip(&mut self, id: ClipId) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::DuplicateClip);
        match self.session.duplicate_clip(id) {
            Ok(copy) => {
                self.finish_timeline_edit(follow);
                self.select_clip(copy)
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_clip(&mut self, id: ClipId) -> Result<()> {
        self.edit_clips(&[id], ClipAction::Delete)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn begin_clip_selection(&mut self, id: ClipId) -> Result<()> {
        self.clip_draft = Some(ClipDraft {
            revision: self.session.revision(),
            ids: vec![id],
            joining: false,
        });
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn joining_clips(&self) -> bool {
        self.clip_draft.as_ref().is_some_and(|draft| draft.joining)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn select_all_clips(&mut self, id: ClipId) -> Result<()> {
        if self.clip_selection(id).is_some() && !self.joining_clips() {
            let ids = std::iter::once(id)
                .chain(self.session.all_clip_ids().filter(|&other| other != id))
                .collect();
            self.clip_draft = Some(ClipDraft {
                revision: self.session.revision(),
                ids,
                joining: false,
            });
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn drag_selection(&self) -> &[ClipId] {
        self.clip_draft
            .as_ref()
            .filter(|draft| {
                !draft.joining && draft.ids.len() > 1 && draft.revision == self.session.revision()
            })
            .map_or(&[], |draft| draft.ids.as_slice())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn group_drop(
        &self,
        grab: ClipId,
        track: TrackId,
        target: Ticks,
    ) -> Option<Vec<(ClipId, TrackId, Ticks)>> {
        let ids = self.drag_selection();
        if !ids.contains(&grab) {
            return None;
        }
        let project = self.session.project();
        let source = project.track_of_clip(grab)?;
        let mut lanes = Vec::with_capacity(ids.len());
        let mut starts = Vec::with_capacity(ids.len());
        for &id in ids {
            lanes.push((id, project.track_of_clip(id)?));
            starts.push(self.session.clip_start(id)?);
        }
        let earliest = *starts.iter().min()?;
        let delta = (target - self.session.clip_start(grab)?).max(Ticks::ZERO - earliest);
        let moves = self.session.clip_lane_moves(&lanes, source, track);
        if !moves.is_empty() {
            lanes = moves;
        }
        lanes
            .into_iter()
            .zip(starts)
            .map(|((id, lane), start)| {
                let at = start.raw().checked_add(delta.raw())?;
                at.checked_add(self.session.clip_sounding_length(id)?.raw())?;
                Some((id, lane, Ticks(at)))
            })
            .collect()
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn drop_selection(
        &mut self,
        grab: ClipId,
        track: TrackId,
        target: Ticks,
        revision: u64,
    ) -> Result<usize> {
        if self.session.revision() != revision {
            return Ok(0);
        }
        let Some(plan) = self.group_drop(grab, track, target) else {
            return Ok(0);
        };
        let mut lanes = Vec::new();
        let mut origins = Vec::new();
        for &(id, lane, _) in &plan {
            lanes.push((id, lane));
            origins.push((
                id,
                self.session
                    .clip_start(id)
                    .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?,
            ));
        }
        let delta = plan[0].2 - origins[0].1;
        if delta == Ticks::ZERO
            && lanes
                .iter()
                .all(|&(id, lane)| self.session.project().track_of_clip(id) == Some(lane))
        {
            return Ok(0);
        }
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::MoveClip);
        if let Err(error) = self
            .session
            .move_clips(&origins, delta)
            .and_then(|()| self.session.move_clips_to_track(&lanes))
        {
            self.session.revert_transaction();
            return Err(error.into());
        }
        let ids: Vec<_> = origins.iter().map(|&(id, _)| id).collect();
        let joins = self.session.crossfade_landings(&ids);
        self.finish_timeline_edit(follow);
        self.select_clip(ids[0])?;
        self.clip_draft = Some(ClipDraft {
            revision: self.session.revision(),
            ids,
            joining: false,
        });
        Ok(joins)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn nudge_selected_clips(&mut self, id: ClipId, right: bool) -> Result<()> {
        let step = self.session.grid_step();
        self.shift_selected_clips(id, |_| if right { step } else { Ticks::ZERO - step })
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn align_selected_clips(&mut self, id: ClipId, at: Ticks) -> Result<()> {
        self.shift_selected_clips(id, |first| at.max_zero() - first)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn shift_selected_clips(
        &mut self,
        id: ClipId,
        delta: impl FnOnce(Ticks) -> Ticks,
    ) -> Result<()> {
        let Some(ids) = self.clip_selection(id) else {
            return Ok(());
        };
        let origins: Vec<_> = ids
            .iter()
            .filter_map(|&clip| self.session.clip_start(clip).map(|start| (clip, start)))
            .collect();
        let Some(first) = origins.iter().map(|&(_, at)| at).min() else {
            return Ok(());
        };
        let shift = delta(first);
        if shift == Ticks::ZERO || (first == Ticks::ZERO && shift < Ticks::ZERO) {
            return Ok(());
        }
        for &(clip, start) in &origins {
            let length = self
                .session
                .clip_sounding_length(clip)
                .ok_or_else(|| editor_text(EditorKey::MobileEditorClipMissing))?;
            if start
                .raw()
                .checked_add(shift.raw())
                .and_then(|at| at.checked_add(length.raw()))
                .is_none()
            {
                return Err(editor_text(EditorKey::MobileEditorClipPosition).into());
            }
        }
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::MoveClip);
        if let Err(error) = self.session.move_clips(&origins, shift) {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.finish_timeline_edit(follow);
        if let Some(draft) = &mut self.clip_draft {
            draft.revision = self.session.revision();
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn duplicate_selected_clips(&mut self, id: ClipId) -> Result<()> {
        let Some(ids) = self.clip_selection(id).map(<[_]>::to_vec) else {
            return Ok(());
        };
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::DuplicateClip);
        let result = self.session.duplicate_clips(&ids);
        self.finish_timeline_edit(follow);
        let copies = result?;
        if let Some(&primary) = copies.first() {
            self.select_clip(primary)?;
            self.clip_draft = Some(ClipDraft {
                revision: self.session.revision(),
                ids: copies,
                joining: false,
            });
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_selected_clips(&mut self, id: ClipId, action: BatchClipEdit) -> Result<()> {
        let Some(ids) = self.clip_selection(id).map(<[_]>::to_vec) else {
            return Ok(());
        };
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(match action {
            BatchClipEdit::Mute(_) => Edit::MuteClip,
            BatchClipEdit::Loop => Edit::LoopClip,
            BatchClipEdit::Split(_) => Edit::SplitClip,
        });
        let result = match action {
            BatchClipEdit::Mute(muted) => self.session.set_clips_muted(&ids, muted).map(|_| ids),
            BatchClipEdit::Loop => self.session.toggle_clip_loops(&ids).map(|_| ids),
            BatchClipEdit::Split(at) => self.session.split_clips(&ids, at),
        };
        let ids = match result {
            Ok(ids) => ids,
            Err(error) => {
                self.session.revert_transaction();
                return Err(error.into());
            }
        };
        self.finish_timeline_edit(follow);
        self.select_clip(ids[0])?;
        self.clip_draft = Some(ClipDraft {
            revision: self.session.revision(),
            ids,
            joining: false,
        });
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn apply_clip_selection(&mut self, id: ClipId, action: ClipAction) -> Result<()> {
        let Some(ids) = self.clip_selection(id).map(<[_]>::to_vec) else {
            return Ok(());
        };
        self.edit_clips(&ids, action)?;
        self.cancel_clip_selection()
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn begin_join(&mut self, id: ClipId) -> Result<()> {
        let partner = self
            .session
            .join_partner(id)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorNoNeighbour))?;
        self.clip_draft = Some(ClipDraft {
            revision: self.session.revision(),
            ids: vec![id, partner],
            joining: true,
        });
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clip_selection(&self, id: ClipId) -> Option<&[ClipId]> {
        let draft = self.clip_draft.as_ref()?;
        (draft.revision == self.session.revision() && draft.ids.first() == Some(&id))
            .then_some(draft.ids.as_slice())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_clip_target(&mut self, id: ClipId, target: ClipId) -> Result<()> {
        if id != target
            && self.clip_selection(id).is_some()
            && let Some(ClipDraft { ids, .. }) = &mut self.clip_draft
        {
            if ids.contains(&target) {
                ids.retain(|&other| other != target);
            } else {
                ids.push(target);
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn cancel_clip_selection(&mut self) -> Result<()> {
        self.clip_draft = None;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn join_selected(&mut self, id: ClipId) -> Result<Option<usize>> {
        let Some(ids) = self.clip_selection(id).map(<[_]>::to_vec) else {
            return Ok(None);
        };
        let joined = self.session.join_clips(&ids)?;
        self.select_clip(joined)?;
        Ok(Some(ids.len()))
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn cycle_over_clip(&mut self, id: ClipId) -> Result<()> {
        self.session.cycle_over_clip(id);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn next_recorded_take(&mut self, id: ClipId) -> Result<()> {
        let next = self.session.next_take(id)?;
        self.select_clip(next)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_clip_loop(&mut self, id: ClipId) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::LoopClip);
        if let Err(error) = self.session.toggle_clip_loop(id) {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.finish_timeline_edit(follow);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_clip_muted(&mut self, id: ClipId, muted: bool) -> Result<()> {
        self.session.set_clip_muted(id, muted)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn rename_clip(&mut self, id: ClipId, name: &str) -> Result<()> {
        self.session.rename_clip(id, name)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn set_audio_clip_gain(&mut self, id: ClipId, gain_db: f32) -> Result<()> {
        self.session.set_clip_gain(id, gain_db)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn crossfade_clip(&mut self, id: ClipId) -> Result<f64> {
        Ok(self.session.crossfade_neighbour(id)?.0)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn set_audio_clip_option(
        &mut self,
        id: ClipId,
        option: AudioClipOption,
    ) -> Result<()> {
        match option {
            AudioClipOption::FadeIn(curve) => self.session.set_fade_in_curve(id, curve)?,
            AudioClipOption::FadeOut(curve) => self.session.set_fade_out_curve(id, curve)?,
            AudioClipOption::ClearFades => self.session.set_clip_fades(id, 0, 0)?,
            AudioClipOption::FollowTempo(on) => {
                self.edit_clip_tempo(|session| session.set_clip_follows_tempo(id, on))?;
            }
            AudioClipOption::SourceTempo(bpm) => {
                self.edit_clip_tempo(|session| session.set_clip_source_bpm(id, bpm))?;
            }
        }
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    fn edit_clip_tempo(
        &mut self,
        edit: impl FnOnce(&mut Session) -> std::result::Result<(), auris_session::SessionError>,
    ) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::SetClipTempo);
        if let Err(error) = edit(&mut self.session) {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.finish_timeline_edit(follow);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn extend_clip(&mut self) -> Result<()> {
        let clip = self
            .clip()
            .ok_or_else(|| editor_text(EditorKey::MobileEditorMidiRequired))?;
        let signatures = self.signatures();
        let end = signatures.bar_start(signatures.bar_of(clip.end()).saturating_add(1));
        let id = clip.id;
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::ResizeClip);
        if let Err(error) = self.session.resize_clip(id, end) {
            self.session.revert_transaction();
            return Err(error.into());
        }
        self.finish_timeline_edit(follow);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn follow_timeline_loop(&self) -> bool {
        self.loop_region() == Some((Ticks::ZERO, self.timeline_end()))
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn finish_timeline_edit(&mut self, follow: bool) {
        if follow && !self.follow_timeline_loop() {
            self.session
                .set_loop_region(Ticks::ZERO, self.timeline_end());
        }
        self.session.end_transaction();
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn project(&self) -> &Project {
        self.session.project()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn opens_in_arrangement(&self) -> bool {
        self.session
            .project()
            .tracks
            .iter()
            .any(|track| track.kind.as_audio().is_some())
            || self.clip().is_none()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn accepts_notes(&self, track: TrackId) -> bool {
        self.session
            .project()
            .track(track)
            .is_some_and(|track| track.kind.note_clips().is_some())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn accepts_generated_part(&self, track: TrackId) -> bool {
        self.session
            .project()
            .track(track)
            .is_some_and(|track| track.kind.as_instrument().is_some())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn selected_part(&self) -> Option<(&MidiClip, &ClipRecipe)> {
        let clip = self.clip()?;
        Some((clip, self.session.clip_recipe(clip.id)?))
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn part_hand_edited(&self, clip: ClipId) -> bool {
        self.session.clip_hand_edited(clip)
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn write_part(
        &mut self,
        track: TrackId,
        at: Ticks,
        preset: ClipPreset,
        seed: u64,
    ) -> Result<()> {
        let follow = self.follow_timeline_loop();
        self.session.begin_transaction(Edit::GenerateClip);
        match self
            .session
            .generate_clip_here(track, at, ClipRecipe::new(preset, seed))
        {
            Ok(id) => {
                self.finish_timeline_edit(follow);
                self.select_clip(id)
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error.into())
            }
        }
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_part(
        &mut self,
        clip: ClipId,
        change: impl FnOnce(&ClipRecipe) -> ClipRecipe,
    ) -> Result<()> {
        let current = self
            .session
            .clip_recipe(clip)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorNoRecipe))?;
        let next = change(current);
        if next != *current {
            self.session.set_clip_recipe(clip, next)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn rewrite_part(&mut self, clip: ClipId) -> Result<()> {
        self.session.regenerate_clip(clip)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn next_part_take(&mut self, clip: ClipId) -> Result<()> {
        self.session.reroll_clip(clip)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn keep_part(&mut self, clip: ClipId) -> Result<()> {
        self.session.freeze_clip(clip)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn change_rhythm_cell(
        &mut self,
        clip: ClipId,
        voice: &str,
        step: Option<usize>,
    ) -> Result<()> {
        if self.roll_clip() != Some(clip) {
            return Err(editor_text(EditorKey::MobileEditorClipChanged).into());
        }
        match step {
            Some(index) => self.session.toggle_clip_rhythm_step(clip, voice, index)?,
            None => self.session.reset_clip_rhythm_row(clip, voice)?,
        };
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_part_rhythm(&mut self, clip: ClipId, text: &str) -> Result<()> {
        self.session.set_clip_rhythm(clip, text)?;
        Ok(())
    }

    // Legacy grid: its one clip per track still grows all tracks together.
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn add_bar(&mut self) -> Result<()> {
        let length = self.length();
        let timeline_end = self.timeline_end();
        if timeline_end + BAR > BAR * LEGACY_MAX_BARS {
            return Err(editor_text(EditorKey::MobileEditorBarLimit).into());
        }
        let end = length + BAR;
        let clips: Vec<_> = self
            .session
            .project()
            .tracks
            .iter()
            .filter_map(|track| track.kind.as_instrument())
            .flat_map(|instrument| &instrument.clips)
            .map(|clip| (clip.id, clip.start + end))
            .collect();
        self.session.begin_transaction(Edit::ResizeClip);
        for (clip, end) in clips {
            if let Err(error) = self.session.resize_clip(clip, end) {
                self.session.revert_transaction();
                return Err(error.into());
            }
        }
        if self.session.project().loop_region == Some((Ticks::ZERO, timeline_end)) {
            self.session
                .set_loop_region(Ticks::ZERO, self.timeline_end());
        }
        self.session.end_transaction();
        Ok(())
    }

    /// Appends a melodic or drum track as long as the others and selects it.
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn add_track(&mut self, drum: bool) -> Result<()> {
        let count = self.session.project().tracks.len();
        let name = if drum {
            "Drums".to_string()
        } else {
            format!("Track {}", count + 1)
        };
        self.add_named_track(drum, &name)
    }

    pub(super) fn add_named_track(&mut self, drum: bool, name: &str) -> Result<()> {
        if drum {
            self.add_note_track(name, Edit::AddDrumTrack, |session, name| {
                session.add_default_drum_track(name)
            })
        } else {
            self.add_note_track(name, Edit::AddInstrumentTrack, |session, name| {
                session.add_default_instrument_track(name)
            })
        }
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn add_bus_track(&mut self, name: String) {
        self.selected = self.session.add_bus_track(name);
        self.selected_clip = None;
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn change_routing(&mut self, track: TrackId, change: RoutingChange) -> Result<()> {
        match change {
            RoutingChange::Destination(to) => self.session.toggle_track_output(track, to)?,
            RoutingChange::SwitchTap(to, tap) => self.session.toggle_output_tap(track, to, tap)?,
            RoutingChange::Remove(to, tap) => self.session.remove_track_output(track, to, tap)?,
        }
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn supports_sidechain(
        &mut self,
        track: Option<TrackId>,
        slot: EffectSlotId,
    ) -> bool {
        self.session.effect_wants_sidechain(track, slot)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn set_sidechain(
        &mut self,
        track: Option<TrackId>,
        slot: EffectSlotId,
        source: Option<TrackId>,
    ) -> Result<()> {
        self.insert(track, slot)?;
        self.session.set_effect_sidechain(track, slot, source)?;
        Ok(())
    }

    #[cfg(any(all(target_os = "android", feature = "gpui-experiment"), test))]
    pub(super) fn add_singer_track(&mut self, name: &str) -> Result<()> {
        self.add_note_track(name, Edit::AddSingerTrack, |session, name| {
            Ok(session.add_singer_track(name))
        })
    }

    fn add_note_track(
        &mut self,
        name: &str,
        edit: Edit,
        add: impl FnOnce(
            &mut Session,
            &str,
        ) -> std::result::Result<TrackId, auris_session::SessionError>,
    ) -> Result<()> {
        let length = self
            .length()
            .max(self.session.signature_at(Ticks::ZERO).ticks_per_bar());
        self.session.begin_transaction(edit);
        let added = add(&mut self.session, name)
            .map_err(Box::<dyn Error>::from)
            .and_then(|track| {
                self.session
                    .add_midi_clip(track, name, Ticks::ZERO, length)?;
                Ok(track)
            });
        match added {
            Ok(track) => {
                self.session.end_transaction();
                self.selected = track;
                self.selected_clip = None;
                Ok(())
            }
            Err(error) => {
                self.session.revert_transaction();
                Err(error)
            }
        }
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_layer_shape(
        &mut self,
        track: TrackId,
        shape: auris_session::prelude::LayerShape,
    ) -> Result<()> {
        self.session.set_layer_shape(track, shape)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_track(
        &mut self,
        id: TrackId,
        edit: crate::gpui_roll::track_edits::TrackEdit,
    ) -> Result<()> {
        use crate::gpui_roll::{track_edits::TrackEdit, ui_language};
        let selected = match edit {
            TrackEdit::Duplicate => self.session.duplicate_track(id)?,
            TrackEdit::AddLayer => {
                let track = self
                    .session
                    .project()
                    .track(id)
                    .ok_or_else(|| editor_text(EditorKey::MobileEditorSourceMissing))?;
                let name = auris_i18n::messages::layer_track_name(ui_language(), &track.name);
                self.session.add_default_layer_track(id, name)?
            }
            TrackEdit::DetachLayer => {
                self.session.detach_layer(id)?;
                id
            }
            TrackEdit::Delete => {
                self.session.remove_track(id)?;
                self.select_first_remaining_track();
                return Ok(());
            }
        };
        self.selected = selected;
        self.selected_clip = None;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn select_first_remaining_track(&mut self) {
        self.selected = self
            .session
            .project()
            .tracks
            .first()
            .map_or(TrackId(0), |track| track.id);
        self.selected_clip = None;
    }

    // The original Java sketch always displays one active instrument.
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn remove_track(&mut self) -> Result<()> {
        let tracks = &self.session.project().tracks;
        if tracks.len() <= 1 {
            return Err(editor_text(EditorKey::MobileEditorTrackRequired).into());
        }
        let track = self.track();
        let index = tracks.iter().position(|t| t.id == track).unwrap_or(0);
        let neighbour = tracks[if index == 0 { 1 } else { index - 1 }].id;
        self.session.remove_track(track)?;
        self.selected = neighbour;
        self.selected_clip = None;
        Ok(())
    }

    pub(super) fn select(&mut self, index: i32) -> Result<()> {
        #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
        {
            self.clip_draft = None;
        }
        let track = usize::try_from(index)
            .ok()
            .and_then(|index| self.session.project().tracks.get(index))
            .ok_or_else(|| editor_text(EditorKey::MobileEditorTrackMissing))?;
        if track.id != self.track() {
            self.selected_clip = None;
        }
        self.selected = track.id;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn track_rows(&self) -> impl ExactSizeIterator<Item = TrackRow<'_>> {
        let selected = self.track();
        self.session
            .project()
            .tracks
            .iter()
            .map(move |track| TrackRow {
                id: track.id,
                name: &track.name,
                untuned: self.untuned.contains(self.session.revision(), track.id),
                color: track.color.0,
                selected: track.id == selected,
            })
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn move_track(&mut self, track: TrackId, index: usize) -> Result<()> {
        let revision = self.session.revision();
        self.session.move_track(track, index)?;
        self.retain_clip_selection(revision);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_track_color(
        &mut self,
        track: TrackId,
        color: auris_session::prelude::Color,
    ) -> Result<()> {
        self.session.set_track_color(track, color)?;
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn register_clap_library(
        &mut self,
        file: &Path,
        commit: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<usize> {
        Ok(self.session.register_clap_library(file, commit)?)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn rename_track(&mut self, track: TrackId, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(editor_text(EditorKey::MobileEditorTrackName).into());
        }
        if self
            .session
            .project()
            .track(track)
            .is_some_and(|track| track.name == name)
        {
            return Ok(());
        }
        self.session.rename_track(track, name)?;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn current_instrument(&self) -> Option<&str> {
        self.session
            .project()
            .track(self.track())?
            .kind
            .as_instrument()
            .map(|track| track.instrument_id.as_str())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn prism_session(&mut self, track: TrackId, revision: u64) -> Result<&mut Session> {
        if self.track() != track
            || self.session.revision() != revision
            || self.current_instrument() != Some(auris_session::prism::PRISM_ID)
        {
            return Err(editor_text(EditorKey::BackgroundCommandChanged).into());
        }
        Ok(&mut self.session)
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn monitor_prism(&mut self, visible: bool) {
        let watch = visible && self.current_instrument() == Some(auris_session::prism::PRISM_ID);
        self.session
            .watch_synth_telemetry(watch.then(|| self.track()));
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn edit_prism_matrix(
        &mut self,
        track: TrackId,
        revision: u64,
        edit: auris_session::prism::MatrixEdit,
    ) -> Result<()> {
        if self.track() == track {
            self.session.edit_prism_matrix(track, revision, edit)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn move_prism_fx(
        &mut self,
        track: TrackId,
        revision: u64,
        from: usize,
        to: usize,
    ) -> Result<()> {
        if self.track() == track && self.session.revision() == revision {
            self.session.move_prism_fx(track, from, to)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn design_sfx(
        &mut self,
        track: TrackId,
        design: &auris_session::SfxDesign,
    ) -> Result<()> {
        self.session.design_sfx(track, design)?;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn instrument_parameters(&mut self) -> Vec<(ParamDescriptor, f32)> {
        let track = self.track();
        let descriptors = self.session.instrument_controls(track);
        self.parameter_values(&descriptors, |param| ParamTarget::Instrument {
            track,
            param,
        })
    }

    #[cfg(test)]
    fn set_instrument_parameter(&mut self, param: ParamId, value: f32) -> Result<()> {
        self.set_parameter(
            ParamTarget::Instrument {
                track: self.track(),
                param,
            },
            value,
        )
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn parameter_values(
        &self,
        descriptors: &[ParamDescriptor],
        target: impl Fn(ParamId) -> ParamTarget,
    ) -> Vec<(ParamDescriptor, f32)> {
        descriptors
            .iter()
            .map(|descriptor| {
                (
                    descriptor.clone(),
                    self.session.param_value(target(descriptor.id), descriptor),
                )
            })
            .collect()
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_parameter(&mut self, target: ParamTarget, value: f32) -> Result<()> {
        self.set_parameters(&[(target, value)])
    }

    /// Validate every axis of a handle before changing either of them.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_parameters(&mut self, changes: &[(ParamTarget, f32)]) -> Result<()> {
        let mut pending = Vec::new();
        for &(target, value) in changes {
            if !value.is_finite() {
                return Err(editor_text(EditorKey::MobileEditorFiniteValue).into());
            }
            if let ParamTarget::Effect { track, slot, .. } = target {
                self.insert(track, slot)?;
            }
            if let ParamTarget::TrackGain(track) | ParamTarget::TrackPan(track) = target
                && self.strip(Some(track)).is_none()
            {
                return Err(editor_text(EditorKey::MobileEditorTrackMissing).into());
            }
            let descriptor = match target {
                ParamTarget::Output { .. } => self.session.automatable(target),
                _ => self.session.descriptor_for(target),
            }
            .filter(|descriptor| !descriptor.read_only)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorParameterMissing))?;
            if self.session.is_automated(target) {
                return Err(editor_text(EditorKey::MobileEditorAutomated).into());
            }
            let value = descriptor.clamp(value);
            if self.session.param_value(target, &descriptor) != value {
                pending.push((target, value));
            }
        }
        if let Some(&(first, _)) = pending.first() {
            self.session.begin_transaction(Edit::AdjustParameter(first));
            for (target, value) in pending {
                self.session.set_param(target, value);
            }
            self.session.end_transaction();
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn automation_choices(
        &mut self,
        track: TrackId,
        language: auris_i18n::Language,
    ) -> Vec<(ParamTarget, String)> {
        let Some(strip) = self.strip(Some(track)) else {
            return Vec::new();
        };
        let inserts: Vec<_> = strip
            .effects
            .iter()
            .map(|effect| (effect.id, self.insert_name(effect, language)))
            .collect();
        let mut choices: Vec<_> = [ParamTarget::TrackGain(track), ParamTarget::TrackPan(track)]
            .into_iter()
            .filter_map(|target| {
                let descriptor = Session::mixer_descriptor(target)?;
                Some((
                    target,
                    auris_i18n::audio::parameter(&descriptor.name, language).to_owned(),
                ))
            })
            .collect();
        let instrument = self.session.instrument_descriptors(track);
        choices.extend(instrument.iter().filter(|p| !p.read_only).map(|param| {
            (
                ParamTarget::Instrument {
                    track,
                    param: param.id,
                },
                format!(
                    "{} · {}",
                    auris_i18n::Key::Instrument.get(language),
                    auris_i18n::audio::parameter(&param.name, language)
                ),
            )
        }));
        for (slot, name) in inserts {
            let descriptors = self.session.effect_descriptors(slot);
            choices.extend(descriptors.iter().filter(|p| !p.read_only).map(|param| {
                (
                    ParamTarget::Effect {
                        track: Some(track),
                        slot,
                        param: param.id,
                    },
                    format!(
                        "{} · {}",
                        name,
                        auris_i18n::audio::parameter(&param.name, language)
                    ),
                )
            }));
        }
        choices
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn automation_parameter(
        &mut self,
        target: ParamTarget,
    ) -> Option<(ParamDescriptor, f32)> {
        let descriptor = self.session.automatable(target)?;
        let resting = self.session.param_value(target, &descriptor);
        Some((descriptor, resting))
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn write_automation(
        &mut self,
        target: ParamTarget,
        from: Option<Ticks>,
        to: Ticks,
        value: f32,
    ) -> Result<()> {
        if let Some(from) = from {
            self.session
                .move_automation_point(target, from, to, value)
                .ok_or_else(|| editor_text(EditorKey::MobileEditorAutomationPoint))?;
        } else {
            self.session.set_automation_point(target, to, value);
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_automation_point(&mut self, target: ParamTarget, at: Ticks) -> Result<()> {
        self.session.remove_automation_point(target, at);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn change_automation_curve(
        &mut self,
        target: ParamTarget,
        curve: auris_session::prelude::AutomationCurve,
    ) -> Result<()> {
        self.session.set_automation_curve(target, curve);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clear_automation(&mut self, target: ParamTarget) -> Result<()> {
        self.session.clear_automation(target);
        Ok(())
    }

    /// The built-in and packaged instruments the selected track may switch to, as id and name.
    ///
    /// File-based instruments have their own picker, where a sound can be chosen with its source.
    pub(super) fn instruments(&self) -> Vec<(String, String)> {
        let wanted = if self.is_drum() {
            PluginCategory::Drum
        } else {
            PluginCategory::Synth
        };
        self.session
            .registry()
            .instruments()
            // The drum sampler files itself under Drum, so the category alone does not keep it out.
            .filter(|descriptor| {
                descriptor.category == wanted && !descriptor.id.starts_with("auris.sampler.")
            })
            .map(|descriptor| (descriptor.id.to_string(), descriptor.name.to_string()))
            .chain(
                self.session
                    .bundled_clap_plugins()
                    .filter(|info| {
                        info.kind == PluginKind::Instrument
                            && (info.category == PluginCategory::Drum) == self.is_drum()
                    })
                    .map(|info| (info.auris_id(), info.name.clone())),
            )
            .chain(
                self.session
                    .bundled_vst3_plugins()
                    .filter(|info| {
                        info.kind == PluginKind::Instrument
                            && (info.category == PluginCategory::Drum) == self.is_drum()
                    })
                    .map(|info| (info.auris_id(), info.name.clone())),
            )
            .collect()
    }

    pub(super) fn set_instrument(&mut self, id: &str) -> Result<()> {
        if !self.instruments().iter().any(|(known, _)| known == id) {
            return Err(editor_text(EditorKey::MobileEditorWrongInstrument).into());
        }
        if id.starts_with("clap:") {
            self.session.set_bundled_clap_instrument(self.track(), id)?;
        } else if id.starts_with("vst3:") {
            self.session.set_bundled_vst3_instrument(self.track(), id)?;
        } else {
            self.session.set_track_instrument(self.track(), id)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn soundfonts(&self) -> impl Iterator<Item = &auris_session::prelude::SoundFontRef> {
        self.session.soundfonts()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn soundfont_presets(
        &self,
        font: auris_session::prelude::SoundFontId,
    ) -> Vec<auris_session::prelude::SoundFontPreset> {
        self.session.soundfont_presets(font)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn selected_preset(&self) -> Option<auris_session::prelude::PresetRef> {
        self.session.track_preset(self.track())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn selected_preset_name(&self) -> Option<String> {
        self.session.track_preset_name(self.track())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_soundfont(
        &mut self,
        font: auris_session::prelude::SoundFontId,
    ) -> Result<usize> {
        Ok(self.session.remove_soundfont(font)?)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_soundfont_preset(
        &mut self,
        preset: auris_session::prelude::PresetRef,
    ) -> Result<()> {
        if self.selected_preset() != Some(preset) {
            self.session.set_track_preset(self.track(), preset)?;
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn soundfont_shelf(&self) -> Option<PathBuf> {
        self.session.soundfont_shelf()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn install_soundfont(
        &mut self,
        path: &Path,
        font: auris_session::LoadedFont,
    ) -> Result<auris_session::prelude::SoundFontId> {
        Ok(self.session.install_soundfont(path, font)?)
    }

    /// Sets the selected track's fader, in whole decibels.
    pub(super) fn set_volume(&mut self, db: i32) -> Result<()> {
        self.set_mixer(ParamTarget::TrackGain(self.track()), db as f32)
    }

    /// Sets the selected track's pan, from -100 (left) to 100 (right).
    pub(super) fn set_pan(&mut self, percent: i32) -> Result<()> {
        self.set_mixer(ParamTarget::TrackPan(self.track()), percent as f32 / 100.0)
    }

    pub(super) fn strip(&self, owner: Option<TrackId>) -> Option<&MixerStrip> {
        let project = self.session.project();
        match owner {
            Some(track) => project.track(track).map(|track| &track.mixer),
            None => Some(&project.master),
        }
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn mixer_meter(&self, owner: Option<TrackId>) -> ([f32; 2], bool, bool) {
        let meters = self.session.meters();
        match owner {
            Some(track) => {
                self.session
                    .project()
                    .track_index(track)
                    .map_or(([0.; 2], false, false), |index| {
                        (
                            meters.track_channel_peaks(index),
                            meters.track_stereo(index),
                            meters.track_clipped(index) || self.clipped_strips.contains(&owner),
                        )
                    })
            }
            None => (
                [meters.master_channel_peak(0), meters.master_channel_peak(1)],
                meters.master_stereo(),
                self.master_clipped(),
            ),
        }
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn master_clipped(&self) -> bool {
        self.session.meters().master_clipped() || self.clipped_strips.contains(&None)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clipped_tracks(&self) -> impl Iterator<Item = (usize, &str)> {
        let meters = self.session.meters();
        self.session
            .project()
            .tracks
            .iter()
            .enumerate()
            .filter_map(move |(index, track)| {
                (meters.track_clipped(index) || self.clipped_strips.contains(&Some(track.id)))
                    .then_some((index + 1, track.name.as_str()))
            })
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn output_clipped(&self) -> bool {
        self.master_clipped() || self.clipped_tracks().next().is_some()
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn clear_meter_clips(&mut self) {
        self.clipped_strips.clear();
        self.session.meters().clear_clipped();
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn remember_meter_clips(&mut self) {
        let meters = self.session.meters();
        if meters.master_clipped() {
            self.clipped_strips.insert(None);
        }
        for (index, track) in self.session.project().tracks.iter().enumerate() {
            if meters.track_clipped(index) {
                self.clipped_strips.insert(Some(track.id));
            }
        }
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn attach_input(
        &mut self,
        document: &auris_session::session::AgentDocument,
        input: auris_session::source_material::PreparedInput,
    ) -> Result<u64> {
        if !document.matches(&self.session) {
            return Err(editor_text(EditorKey::MobileEditorReferenceChanged).into());
        }
        Ok(self.session.attach_input_project(input)?)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn detach_input(&mut self, id: u64) {
        self.session.detach_input_project(id);
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn begin_agent_request(&mut self, text: &str) {
        self.session.begin_agent_request(text);
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn end_agent_request(&mut self) {
        self.session.end_agent_request();
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn begin_agent_job(
        &mut self,
        command: auris_session::live_agent::Command,
    ) -> std::result::Result<auris_session::live_agent::AgentJob, String> {
        if !matches!(
            command,
            auris_session::live_agent::Command::LintProject { audio: true, .. }
                | auris_session::live_agent::Command::Checkpoints { .. }
                | auris_session::live_agent::Command::ImportAudio { .. }
                | auris_session::live_agent::Command::ImportMidi { .. }
                | auris_session::live_agent::Command::LoadSample { .. }
                | auris_session::live_agent::Command::Preview { .. }
                | auris_session::live_agent::Command::Render { .. }
                | auris_session::live_agent::Command::ExportMidi { .. }
                | auris_session::live_agent::Command::ExportTimeline { .. }
                | auris_session::live_agent::Command::VerifyRender { .. }
                | auris_session::live_agent::Command::AudioAssets { .. }
                | auris_session::live_agent::Command::SoundDesign { .. }
                | auris_session::live_agent::Command::NormalizeMix { .. }
                | auris_session::live_agent::Command::Accompaniment { .. }
                | auris_session::live_agent::Command::MixBalance { .. }
                | auris_session::live_agent::Command::ModulationSpectrum { .. }
        ) {
            return Err(editor_text(EditorKey::MobileEditorUnsupportedJob).into());
        }
        if !crate::agent_modes::workspace_allowed(&command) {
            return Err(crate::agent_modes::WORKSPACE_ONLY.into());
        }
        if self.session.is_recording() && command.is_mutating() {
            return Err(editor_text(EditorKey::MobileEditorEditRecording).into());
        }
        if matches!(
            &command,
            auris_session::live_agent::Command::Checkpoints { .. }
        ) && command.is_mutating()
        {
            self.prepare_history_restore()?;
        }
        if let auris_session::live_agent::Command::AudioAssets {
            operation: operation @ auris_session::session::audio_assets::Operation::Search { .. },
        } = command
        {
            return self
                .session
                .begin_workspace_audio_search(operation)
                .map(|job| auris_session::live_agent::AgentJob::AudioAssets(Box::new(job)));
        }
        self.session
            .begin_agent_job(command, auris_session::Settings::default())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn finish_agent_job(
        &mut self,
        result: auris_session::live_agent::AgentResult,
        lock: Option<&auris_session::phase::Lock>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> std::result::Result<String, String> {
        let history = matches!(&result, auris_session::live_agent::AgentResult::History(_));
        let file = matches!(
            &result,
            auris_session::live_agent::AgentResult::File(_)
                | auris_session::live_agent::AgentResult::AudioAssets(_)
        );
        if (file || history) && self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorFileRecording).into());
        }
        let before = self.session.revision();
        let measurement = matches!(
            &result,
            auris_session::live_agent::AgentResult::Modulation(_)
                | auris_session::live_agent::AgentResult::MixBalance(_)
                | auris_session::live_agent::AgentResult::SoundDesign(_)
        );
        let measured_revision = match &result {
            auris_session::live_agent::AgentResult::Modulation(report) => Some(report.revision),
            auris_session::live_agent::AgentResult::MixBalance(report) => Some(report.revision),
            _ => None,
        };
        if measured_revision.is_some_and(|revision| revision != self.session.revision()) {
            return Err(editor_text(EditorKey::MobileEditorAnalysisChanged).into());
        }
        let auris_session::live_agent::AgentStep::Done(reply) = self
            .session
            .continue_agent_job_locked(result, lock, cancel)?
        else {
            return Err(editor_text(EditorKey::MobileEditorUnexpectedStage).into());
        };
        if history && self.session.revision() != before {
            self.selected_clip = None;
            self.selected = self.track();
            // Only a successful restore changes the score. The response is
            // produced by the local session, never supplied by the model.
            if let Ok(mut report) = serde_json::from_str::<serde_json::Value>(&reply)
                && let Ok(missing) = serde_json::from_value(report["missing_assets"].take())
            {
                self.missing_assets = missing;
            }
        }
        if !measurement && (!(history || file) || self.session.revision() != before) {
            self.problems = None;
        }
        Ok(reply)
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    fn prepare_history_restore(&mut self) -> std::result::Result<(), String> {
        if self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorRestoreRecording).into());
        }
        #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
        self.end_version_audition();
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn agent_command(
        &mut self,
        command: auris_session::live_agent::Command,
        lock: Option<&auris_session::phase::Lock>,
    ) -> std::result::Result<String, String> {
        if let auris_session::live_agent::Command::SetupTracks { tracks } = &command {
            for sound in tracks.iter().filter_map(|track| track.sound_id.as_deref()) {
                if !self.session.registry().has_instrument(sound) {
                    self.session.portable_sound_label(sound)?;
                }
            }
        }
        if let auris_session::live_agent::Command::SetInstrument { instrument, .. } = &command
            && !self.session.registry().has_instrument(instrument)
        {
            self.session.portable_sound_label(instrument)?;
        }
        if let auris_session::live_agent::Command::ImportTranscription {
            draft,
            preview: false,
            ..
        } = &command
            && let auris_session::TranscriptionDraft::Multitrack { transcription } = draft.as_ref()
        {
            // Apply the same portable library boundary as an explicit instrument change.
            for sound in transcription
                .tracks
                .iter()
                .filter_map(|part| part.sound_id.as_deref())
            {
                if !self.session.registry().has_instrument(sound) {
                    self.session.portable_sound_label(sound)?;
                }
            }
        }
        let reversing = matches!(&command, auris_session::live_agent::Command::History { .. })
            && command.is_mutating();
        if reversing {
            self.prepare_history_restore()?;
        }
        let removing_selection = matches!(&command,auris_session::live_agent::Command::RemoveTrack{track} if TrackId(*track)==self.track());
        let reply = self.session.agent_command_locked(command, lock, &[])?;
        if reversing {
            self.selected = self.track();
            self.selected_clip = None;
        }
        if removing_selection {
            self.select_first_remaining_track();
        }
        Ok(reply)
    }

    fn set_mixer(&mut self, target: ParamTarget, value: f32) -> Result<()> {
        let descriptor = Session::mixer_descriptor(target)
            .ok_or_else(|| editor_text(EditorKey::MobileEditorMixerControl))?;
        if !(descriptor.min..=descriptor.max).contains(&value) {
            return Err(auris_i18n::messages::mobile_editor_out_of_range(
                editor_language(),
                &descriptor.name,
            )
            .into());
        }
        self.session.set_param(target, value);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn select_header(&mut self, track: TrackId) -> Result<()> {
        if self.track() != track {
            let index = self
                .session
                .project()
                .track_index(track)
                .ok_or(auris_session::SessionError::UnknownTrack(track.0))?;
            self.select(index as i32)?;
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_track_switch(
        &mut self,
        track: TrackId,
        switch: TrackSwitch,
    ) -> Result<()> {
        let revision = self.session.revision();
        let strip = self
            .strip(Some(track))
            .ok_or(auris_session::SessionError::UnknownTrack(track.0))?;
        match switch {
            TrackSwitch::Mute => self.session.set_track_mute(track, !strip.mute)?,
            TrackSwitch::Solo => self.session.set_track_solo(track, !strip.solo)?,
        }
        self.select_header(track)?;
        self.retain_clip_selection(revision);
        Ok(())
    }

    // Only for edits that leave all clips untouched. Never revive stale selections.
    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    fn retain_clip_selection(&mut self, revision: u64) {
        if let Some(draft) = &mut self.clip_draft
            && draft.revision == revision
        {
            draft.revision = self.session.revision();
        }
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn set_mute(&mut self, mute: bool) -> Result<()> {
        Ok(self.session.set_track_mute(self.track(), mute)?)
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn set_solo(&mut self, solo: bool) -> Result<()> {
        Ok(self.session.set_track_solo(self.track(), solo)?)
    }

    /// The built-in and packaged effects a track may add, as id and name.
    pub(super) fn effects(&self, language: auris_i18n::Language) -> Vec<(String, String)> {
        self.session
            .registry()
            .effects()
            .map(|descriptor| {
                (
                    descriptor.id.to_string(),
                    auris_i18n::audio::plugin_name(&descriptor.name, language).to_owned(),
                )
            })
            .chain(
                self.session
                    .bundled_clap_plugins()
                    .filter(|info| info.kind == PluginKind::Effect)
                    .map(|info| (info.auris_id(), info.name.clone())),
            )
            .chain(
                self.session
                    .bundled_vst3_plugins()
                    .filter(|info| info.kind == PluginKind::Effect)
                    .map(|info| (info.auris_id(), info.name.clone())),
            )
            .collect()
    }

    /// The selected track's effect chain used by the native sketch.
    fn chain(&self) -> &[EffectSlot] {
        self.strip(Some(self.track()))
            .map_or(&[], |strip| &strip.effects)
    }

    pub(super) fn add_effect(&mut self, id: &str) -> Result<()> {
        if self.chain().len() >= MAX_EFFECTS {
            return Err(auris_i18n::messages::mobile_editor_effect_limit(
                editor_language(),
                MAX_EFFECTS,
            )
            .into());
        }
        self.add_insert(Some(self.track()), id)
    }

    pub(super) fn add_insert(&mut self, owner: Option<TrackId>, id: &str) -> Result<()> {
        if id.starts_with("clap:") {
            self.session.add_bundled_clap_effect(owner, id)?;
        } else if id.starts_with("vst3:") {
            self.session.add_bundled_vst3_effect(owner, id)?;
        } else {
            self.session.add_effect(owner, id)?;
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn monitor_effect(&mut self, insert: Option<(Option<TrackId>, EffectSlotId)>) {
        let effect = insert.and_then(|(owner, slot)| {
            let effect = self.insert(owner, slot).ok()?;
            let id = effect.effect_id.as_str();
            crate::effect_picture::EffectPicture::of(id)
                .is_some()
                .then_some((slot, effect.enabled))
        });
        self.effect_monitor.poll(&mut self.session, effect, false);
    }

    pub(super) fn insert(&self, owner: Option<TrackId>, slot: EffectSlotId) -> Result<&EffectSlot> {
        self.strip(owner)
            .and_then(|strip| strip.effects.iter().find(|effect| effect.id == slot))
            .ok_or_else(|| editor_text(EditorKey::MobileEditorEffectMissing).into())
    }

    pub(super) fn remove_insert(
        &mut self,
        owner: Option<TrackId>,
        slot: EffectSlotId,
    ) -> Result<()> {
        self.insert(owner, slot)?;
        self.session.remove_effect(slot);
        Ok(())
    }

    pub(super) fn remove_effect(&mut self, slot: &str) -> Result<()> {
        self.remove_insert(Some(self.track()), EffectSlotId(slot.parse()?))
    }

    pub(super) fn enable_insert(
        &mut self,
        owner: Option<TrackId>,
        slot: EffectSlotId,
        enabled: bool,
    ) -> Result<()> {
        if self.insert(owner, slot)?.enabled != enabled {
            self.session.set_effect_enabled(owner, slot, enabled);
        }
        Ok(())
    }

    pub(super) fn set_effect_enabled(&mut self, slot: &str, enabled: bool) -> Result<()> {
        self.enable_insert(Some(self.track()), EffectSlotId(slot.parse()?), enabled)
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn reorder_insert(
        &mut self,
        owner: Option<TrackId>,
        slot: EffectSlotId,
        delta: isize,
    ) -> Result<()> {
        self.insert(owner, slot)?;
        self.session.move_effect(owner, slot, delta);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn insert_name(
        &self,
        effect: &EffectSlot,
        language: auris_i18n::Language,
    ) -> String {
        if let Some(name) = self.session.hosted_name(effect.id) {
            return name.to_owned();
        }
        self.session
            .registry()
            .descriptor(&effect.effect_id)
            .map_or_else(
                || effect.effect_id.to_string(),
                |entry| auris_i18n::audio::plugin_name(&entry.name, language).to_owned(),
            )
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn insert_parameters(
        &mut self,
        owner: Option<TrackId>,
        slot: EffectSlotId,
        language: auris_i18n::Language,
    ) -> Result<(String, Vec<(ParamDescriptor, f32)>)> {
        let name = self.insert_name(self.insert(owner, slot)?, language);
        let descriptors = self.session.effect_descriptors(slot);
        let parameters = self.parameter_values(&descriptors, |param| ParamTarget::Effect {
            track: owner,
            slot,
            param,
        });
        Ok((name, parameters))
    }

    pub(super) fn set_tempo(&mut self, bpm: i32) -> Result<()> {
        let bpm = f64::from(bpm);
        Self::validate_tempo(bpm)?;
        self.session
            .begin_transaction(Edit::ChangeTempo(Ticks::ZERO));
        self.session.set_tempo_at(Ticks::ZERO, bpm);
        self.session.end_transaction();
        Ok(())
    }

    fn validate_tempo(bpm: f64) -> Result<()> {
        if !(TempoMap::MIN_BPM..=TempoMap::MAX_BPM).contains(&bpm) {
            return Err(auris_i18n::messages::mobile_editor_tempo_range(
                editor_language(),
                TempoMap::MIN_BPM,
                TempoMap::MAX_BPM,
            )
            .into());
        }
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_tempo_point(&mut self, at: Ticks, bpm: f64, existing: bool) -> Result<()> {
        Self::validate_tempo(bpm)?;
        if existing {
            self.session.begin_transaction(Edit::ChangeTempo(at));
            self.session.set_tempo_at(at, bpm);
            self.session.end_transaction();
        } else {
            self.session.set_tempo_point(at, bpm);
        }
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_tempo_point(&mut self, at: Ticks) -> Result<()> {
        self.session.remove_tempo_point(at);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_tempo_ramp(&mut self, at: Ticks, ramp: bool) -> Result<()> {
        self.session.set_tempo_ramp(at, ramp);
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_signature_point(
        &mut self,
        at: Ticks,
        signature: TimeSignature,
    ) -> Result<()> {
        self.session.set_signature_point(at, signature);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn remove_signature_point(&mut self, at: Ticks) -> Result<()> {
        self.session.remove_signature_point(at);
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn end_version_audition(&mut self) {
        self.session.end_audition();
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn listen_to_version(&mut self, reference: &str) -> Result<usize> {
        if self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorAuditionRecording).into());
        }
        Ok(self.session.audition_version(reference)?)
    }

    /// Restore inside this session so the previous document stays on the undo stack.
    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn restore_history(&mut self, target: HistoryTarget<'_>) -> Result<usize> {
        if self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorRestoreRecording).into());
        }
        self.end_version_audition();
        match target {
            HistoryTarget::Version(reference) => {
                self.missing_assets = self.session.restore_version(reference)?
            }
            HistoryTarget::Branch(id) => {
                if !self.session.restore_undo_branch(id) {
                    return Err(editor_text(EditorKey::MobileEditorBranchUnavailable).into());
                }
                self.missing_assets.clear();
            }
        }
        self.selected_clip = None;
        self.selected = self.track();
        Ok(self.missing_assets.len())
    }

    #[cfg(target_os = "android")]
    pub(super) fn from_workshop(
        options: SessionOptions,
        draft: auris_session::WorkshopDraft,
        proposed_name: &str,
    ) -> Result<Self> {
        let session = Session::new(options)?;
        let mut editor = Self::with_document(session, PathBuf::from(proposed_name), TrackId(0));
        editor.adopt_workshop(draft)?;
        Ok(editor)
    }

    #[cfg(target_os = "android")]
    pub(super) fn adopt_workshop(&mut self, draft: auris_session::WorkshopDraft) -> Result<()> {
        self.session.adopt_workshop_draft(draft)?;
        self.selected_clip = None;
        self.selected = self.track();
        self.missing_assets.clear();
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn change_ignore(
        &mut self,
        revision: u64,
        rule: &auris_session::lint::LintSuppression,
        ignore: bool,
    ) -> Result<()> {
        if revision != self.session.revision() {
            return Err(auris_session::SessionError::LintStale.into());
        }
        if ignore {
            self.session.suppress_lint(rule.clone());
        } else {
            self.session.unsuppress_lint(rule);
        }
        self.audio_check.carry(revision, self.session.revision());
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn change_ignore_reason(
        &mut self,
        revision: u64,
        rule: &auris_session::lint::LintSuppression,
        reason: &str,
    ) -> Result<()> {
        if revision != self.session.revision()
            || !self.session.set_lint_suppression_reason(rule, reason)
        {
            return Err(auris_session::SessionError::LintStale.into());
        }
        self.audio_check.carry(revision, self.session.revision());
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn score_problems(
        &mut self,
    ) -> (
        &auris_session::prelude::Project,
        &auris_session::lint::LintReport,
    ) {
        if self
            .problems
            .as_ref()
            .is_none_or(|report| report.revision != self.session.revision())
        {
            self.problems = Some(self.session.current_lint());
        }
        (self.session.project(), self.problems.as_ref().unwrap())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn fix_score(&mut self, revision: u64, id: Option<&str>) -> Result<usize> {
        let report = self
            .problems
            .as_ref()
            .filter(|r| r.revision == revision && revision == self.session.revision())
            .ok_or(auris_session::SessionError::LintStale)?;
        if let Some(id) = id {
            let diagnostic = report
                .find(id)
                .ok_or(auris_session::SessionError::LintStale)?;
            self.session.apply_lint_fix(diagnostic, revision)?;
            return Ok(1);
        }
        // Like desktop, only an explicit single fix can render and normalize the mix.
        let fixes: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.fix.as_ref().is_some_and(|fix| !fix.renders()))
            .collect();
        if fixes.is_empty() {
            return Err(auris_session::SessionError::LintStale.into());
        }
        Ok(self.session.apply_lint_fixes(&fixes, revision)?)
    }

    pub(super) fn undo(&mut self) {
        self.session.undo();
    }

    pub(super) fn redo(&mut self) {
        self.session.redo();
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn finish_asset_collection(
        &mut self,
        output: auris_session::CollectAssetsResult,
    ) -> Result<Option<usize>> {
        let Some(result) = self.session.continue_collect_assets(output) else {
            return Ok(None);
        };
        // A partial failure may still have moved some references into the project.
        if !matches!(result, Ok(0)) {
            self.save()?;
        }
        Ok(Some(result?))
    }

    pub(super) fn save(&mut self) -> Result<()> {
        // A recovered score has a proposed name but no save path until the user chooses one.
        if self.session.path().is_some() && self.session.is_dirty() {
            self.session.save(&self.document)?;
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn keep_performance(
        &mut self,
        clip: ClipId,
        name: &str,
        family: auris_session::prelude::PresetFamily,
    ) -> Result<()> {
        self.session
            .keep_clip_performance(clip, name, family, "", false)?;
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn forget_performance(&mut self, name: &str) -> Result<()> {
        self.session.forget_performance_preset(name)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn performance_session(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn update_performance(
        &mut self,
        clip: ClipId,
        stack: Vec<auris_session::prelude::NoteTransform>,
    ) -> Result<()> {
        // A touch drag previews locally and commits once on release.
        self.session
            .begin_transaction(auris_session::Edit::SetClipTransforms(clip));
        let result = self.session.edit_active_transforms(clip, stack);
        self.session.end_transaction();
        result?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn freeze_performance(&mut self, clip: ClipId) -> Result<()> {
        self.session.freeze_clip_transforms(clip)?;
        Ok(())
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn reload_performance_presets(&mut self) {
        self.session.reload_performance_presets();
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn apply_preset(&mut self, clip: ClipId, name: &str) -> Result<()> {
        self.session.apply_performance_preset(clip, name)?;
        Ok(())
    }

    #[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn session(&self) -> &Session {
        &self.session
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn mixer_session(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn singer_prompt_matches(
        &self,
        document: &Path,
        revision: u64,
        notes: &[RollNote],
    ) -> bool {
        if self.document() != document || self.session.revision() != revision || notes.is_empty() {
            return false;
        }
        let Some(clip) = self.clip() else {
            return false;
        };
        notes.iter().all(|note| {
            note.clip == clip.id
                && clip.notes.get(note.index).is_some_and(|current| {
                    (
                        current.start,
                        current.length,
                        current.pitch,
                        current.velocity,
                    ) == (note.start, note.length, note.pitch, note.velocity)
                })
        })
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn reset_singer_timing(
        &mut self,
        document: &Path,
        revision: u64,
        note: RollNote,
        lang: auris_i18n::Language,
    ) -> Result<()> {
        if !self.singer_prompt_matches(document, revision, &[note]) {
            return Err(auris_i18n::Key::SingerClipChanged.get(lang).into());
        }
        self.session.clear_phoneme_timing(note.clip, note.index)?;
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn write_singer_reading(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        written: &str,
        reading: &str,
    ) -> Result<usize> {
        let (filled, _) =
            self.session
                .write_captioned_lyrics(clip, indices, written, Some(reading))?;
        Ok(filled)
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn singer_session(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn is_singer(&self) -> bool {
        self.project()
            .track(self.track())
            .is_some_and(|track| track.kind.is_singer())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn selected_audio_clip(&self) -> Option<(ClipId, &str)> {
        let id = self.selected_clip?;
        let clip = self.project().audio_clip(id)?;
        Some((id, &clip.name))
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn apply_chord_draft(
        &mut self,
        report: &auris_session::ChordAnalysisReport,
        choice: Option<(usize, usize)>,
    ) -> Result<()> {
        if let Some((segment, candidate)) = choice {
            self.session
                .apply_chord_candidate(report, segment, candidate)?;
        } else {
            self.session.apply_chord_analysis(report)?;
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn import_hum_notes(
        &mut self,
        report: &auris_session::ClipHumTranscription,
        name: &str,
    ) -> Result<()> {
        let (_, clip) = self.session.import_hum_transcription(report, name)?;
        self.select_clip(clip)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn close_for_recovery(
        self,
    ) -> std::result::Result<bool, auris_session::SessionError> {
        self.session.close_for_recovery()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn autosave_job(
        &mut self,
    ) -> std::result::Result<Option<auris_session::AutosaveJob>, auris_session::SessionError> {
        self.session.begin_autosave_job()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn finish_autosave(
        &mut self,
        result: auris_session::AutosaveResult,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> std::result::Result<bool, auris_session::SessionError> {
        self.session.try_continue_autosave(result, cancelled)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn needs_save_as(&self) -> bool {
        self.session.path().is_none()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_midi_listening(&mut self, enabled: bool) {
        self.session.set_midi_target(Some(self.track()));
        self.session.set_midi_input(enabled);
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn apply_midi_preferences(&mut self, preferences: &auris_session::MidiPreferences) {
        self.session.apply_midi_preferences(preferences);
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn prepare_midi_audio(&mut self) -> Result<()> {
        self.start_audio()?;
        self.session.poll();
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn take_midi_error(&mut self) -> Option<String> {
        // The MIDI panel reads the live port list instead of announcing each connection.
        let _ = self.session.take_opened_midi_inputs();
        self.session.take_midi_error()
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn can_record_notes(&self) -> bool {
        !self.session.is_recording()
            && self.session.armed_tracks().is_empty()
            && self
                .session
                .project()
                .track(self.track())
                .is_some_and(|track| track.kind.holds_notes())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn start_keyboard_recording(&mut self, cue: Option<Ticks>) -> Result<()> {
        if !self.can_record_notes() {
            return Err(auris_i18n::Key::MusicalTypingNeedsInstrument
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        self.begin_take(cue, false)?;
        self.session.set_musical_typing(true);
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn start_voice_recording(&mut self, cue: Option<Ticks>) -> Result<()> {
        if !self.can_record_notes() {
            return Err(auris_i18n::Key::VoiceInputNote
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        self.begin_take(cue, true)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn can_record_midi(&self) -> bool {
        self.session.midi_input_enabled()
            && !self.session.midi_inputs().is_empty()
            && self.session.armed_tracks().is_empty()
            && self
                .session
                .project()
                .track(self.track())
                .is_some_and(|track| {
                    track.kind.holds_notes() && track.kind.as_instrument().is_some()
                })
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn start_midi_recording(&mut self, cue: Option<Ticks>) -> Result<()> {
        if !self.can_record_midi() {
            return Err(editor_text(EditorKey::MobileEditorMidiInput).into());
        }
        self.begin_take(cue, false)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn input_channels(&mut self) -> usize {
        self.session.input_channel_count()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn recording_session(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_record_device(&mut self, device: Option<String>) -> Result<()> {
        let mut preferences = self.session.audio_preferences().clone();
        preferences.input_device = device;
        self.session.set_audio_preferences(preferences)?;
        if let Some(error) = self.session.take_monitor_configuration_error() {
            return Err(error.into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_record_monitor(&mut self, track: TrackId, enabled: bool) -> Result<()> {
        let was_suspended = self.session.audio_suspended();
        if enabled {
            self.start_audio()?;
        }
        match self.session.set_track_monitoring(track, enabled) {
            Ok(()) => Ok(()),
            Err(error) => {
                if enabled && was_suspended {
                    self.stop()?;
                }
                Err(error.into())
            }
        }
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn stop_record_monitors(&mut self) {
        self.session.stop_monitoring();
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn set_record_input(
        &mut self,
        track: TrackId,
        input: Option<auris_session::InputChannels>,
    ) -> Result<()> {
        if let Some(input) = input {
            self.session.arm_track(track, Some(input))?;
        } else {
            self.session.disarm_track(track);
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn add_record_track(&mut self, name: &str) {
        self.selected = self.session.add_audio_track(name);
        self.selected_clip = None;
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn start_recording(&mut self, cue: Option<Ticks>) -> Result<()> {
        let selected = Some(self.track());
        let targets = self.session.record_targets(selected);
        if targets.is_empty() {
            return Err(editor_text(EditorKey::MobileEditorAudioTrack).into());
        }
        let channels = self.input_channels();
        if targets.iter().any(|arm| arm.input.end() > channels) {
            return Err(editor_text(EditorKey::MobileEditorInputChannels).into());
        }
        self.begin_take(cue, false)
    }

    // Android asks for microphone access per take. The session latches the
    // voice follower at startup, so restore the preference even on failure.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    fn start_session_take(
        &mut self,
        cue: Option<Ticks>,
        voice: bool,
    ) -> std::result::Result<(), auris_session::SessionError> {
        let selected = Some(self.track());
        let previous = self.session.voice_input();
        self.session.set_voice_input(voice);
        let started = match cue {
            Some(cue) => self.session.start_recording_from(selected, cue),
            None => self.session.start_recording(selected),
        };
        self.session.set_voice_input(previous);
        started
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    fn begin_take(&mut self, cue: Option<Ticks>, voice: bool) -> Result<()> {
        let was_suspended = self.session.audio_suspended();
        if let Some(cue) = cue {
            self.session.seek(cue);
        }
        self.start_audio()?;
        let started = self.start_session_take(cue, voice);
        if let Err(error) = started {
            if was_suspended {
                self.stop()?;
            }
            return Err(error.into());
        }
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn stop_recording(&mut self) -> Result<Option<auris_session::RecordingReport>> {
        if !self.session.is_recording() {
            return Ok(None);
        }
        if self.session.musical_typing() {
            self.session.set_musical_typing(false);
        }
        let report = self.session.stop_recording()?;
        self.save_recording(report).map(Some)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn poll_recording(&mut self) -> Result<Option<auris_session::RecordingReport>> {
        let report = self.session.finish_punch();
        if self.session.musical_typing() && !self.session.recording_notes() {
            self.session.set_musical_typing(false);
        }
        report
            .map(|report| self.save_recording(report?))
            .transpose()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    fn save_recording(
        &mut self,
        report: auris_session::RecordingReport,
    ) -> Result<auris_session::RecordingReport> {
        if let Some(clip) = report.takes.iter().find_map(|take| take.clip) {
            self.select_clip(clip)?;
            self.save()?;
        }
        Ok(report)
    }

    pub(super) fn export_project(&mut self, destination: &Path) -> Result<()> {
        self.save()?;
        std::fs::copy(&self.document, destination)?;
        Ok(())
    }

    pub(super) fn export_wave(&mut self, destination: &Path) -> Result<()> {
        let (mut job, options) = self.prepare_wave_export();
        job.render_to_wav(
            destination,
            &Default::default(),
            &options,
            &mut Default::default(),
        )?;
        Ok(())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn prepare_video(
        &mut self,
        style: auris_session::NoteRollStyle,
    ) -> auris_session::VideoJob {
        self.session.video_job(style)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn prepare_audio_export(&mut self, rate: Option<u32>) -> auris_session::RenderJob {
        self.session.render_job_at(rate.map(f64::from))
    }

    pub(super) fn prepare_wave_export(&mut self) -> (auris_session::RenderJob, OfflineOptions) {
        let project = self.session.project();
        let end = project
            .tempo_map
            .ticks_to_samples(self.timeline_end(), project.sample_rate)
            .raw();
        (
            self.session.render_job(),
            OfflineOptions::default().with_range(0, end),
        )
    }

    #[cfg(target_os = "android")]
    pub(super) fn play(&mut self) -> Result<()> {
        self.start_audio()?;
        self.session.seek(self.initial_cue());
        self.session.play();
        Ok(())
    }

    #[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
    pub(super) fn initial_cue(&self) -> Ticks {
        let project = self.session.project();
        project
            .loop_region
            .filter(|_| project.loop_enabled)
            .map_or(Ticks::ZERO, |(start, _)| start)
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn play_from(&mut self, at: Ticks) -> Result<()> {
        self.start_audio()?;
        self.session.play_from_with_count_in(at);
        Ok(())
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn audition_chord(
        &mut self,
        track: TrackId,
        pitches: &[u8],
        velocity: f32,
    ) -> Result<()> {
        self.start_audio()?;
        self.session.notes_on(track, pitches, velocity);
        Ok(())
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn release_chord(&mut self, track: TrackId, pitches: &[u8]) {
        self.session.notes_off(track, pitches);
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn audition_selection(&mut self, notes: &[RollNote]) -> Result<std::time::Duration> {
        self.roll_selection_clip(notes)?;
        self.start_audio()?;
        // The output may have reopened at a different device rate.
        let preview = self.roll_preview(notes)?;
        let duration = std::time::Duration::from_secs_f64(
            preview.duration_frames() as f64 / self.session.sample_rate(),
        );
        self.session.play_note_selection_preview(&preview);
        Ok(duration)
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn release_selection(&mut self) {
        self.session.stop_note_selection_preview();
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn audition_note(&mut self, pitch: u8, velocity: f32) -> Result<TrackId> {
        let track = self.track();
        self.start_audio()?;
        self.session.note_on(track, pitch, velocity);
        Ok(track)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn audition_reference(
        &mut self,
        audio: std::sync::Arc<auris_session::prelude::AudioBuffer>,
        options: auris_session::OutputPreviewOptions,
    ) -> Result<auris_session::OutputPreviewStatus> {
        if self.session.is_recording() {
            return Err(editor_text(EditorKey::MobileEditorAttachmentRecording).into());
        }
        let opened_output = !self.session.audio_status().running;
        self.start_audio()?;
        let preview = self.session.play_output_preview_with(audio, options);
        if preview.is_err()
            && opened_output
            && let Err(error) = self.session.set_audio_suspended(true)
        {
            log::debug!("could not release output after an attachment preview failed: {error}");
        }
        Ok(preview?)
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn release_note(&mut self, track: TrackId, pitch: u8) {
        self.session.note_off(track, pitch);
        if self
            .session
            .project()
            .track(track)
            .is_some_and(|row| row.kind.is_singer())
        {
            self.session.stop_singer_preview(track);
        }
    }

    #[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
    pub(super) fn start_audio(&mut self) -> Result<()> {
        self.session.set_audio_suspended(false)?;
        if !self.session.audio_status().running {
            self.session.set_audio_suspended(true)?;
            #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
            let message = auris_i18n::Key::NoAudioOutput.get(crate::gpui_roll::ui_language());
            #[cfg(not(any(feature = "gpui-experiment", feature = "gpui-desktop-probe")))]
            let message = "Audio output is unavailable";
            return Err(message.into());
        }
        Ok(())
    }

    #[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
    pub(super) fn stop(&mut self) -> Result<()> {
        // Suspending releases the device and replaces its meter bank.
        #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
        self.remember_meter_clips();
        #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
        self.session.release_midi_notes();
        self.session.set_audio_suspended(true)?;
        Ok(())
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn halt_transport(&mut self) {
        self.session.stop();
    }

    #[cfg(target_os = "android")]
    pub(super) fn suspend(&mut self) -> Result<()> {
        let stopped = self.stop();
        self.save()?;
        stopped
    }

    #[cfg(any(target_os = "android", test))]
    fn playhead_step(&self) -> Option<i64> {
        self.session
            .is_playing()
            .then(|| self.session.playhead().raw() / STEP_TICKS)
    }

    #[cfg(any(
        feature = "gpui-desktop-probe",
        all(target_os = "android", feature = "gpui-experiment")
    ))]
    pub(super) fn poll_transport(&mut self) -> Result<(Ticks, u32)> {
        self.remember_meter_clips();
        self.session.poll();
        if self.session.take_output_changed() {
            return Err(auris_i18n::Key::MobileOutputInterrupted
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        Ok((self.playhead(), self.session.count_in_beats_left()))
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn playhead(&self) -> Ticks {
        self.session.playhead()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn seek(&mut self, at: Ticks) {
        self.session.seek(at);
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn cycle_enabled(&self) -> bool {
        self.session.project().loop_enabled
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_cycle(&mut self) {
        self.session.set_loop_enabled(!self.cycle_enabled());
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn click_enabled(&self) -> bool {
        self.session.metronome()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn toggle_click(&mut self) {
        self.session.toggle_metronome();
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn count_in_bars(&self) -> u32 {
        self.session.count_in_bars()
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    pub(super) fn set_count_in_bars(&mut self, bars: u32) {
        self.session.set_count_in_bars(bars);
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn snapshot(&mut self) -> serde_json::Value {
        self.session.poll();
        let step = self
            .playhead_step()
            .map(|step| step - self.clip_start().raw() / STEP_TICKS);
        let selected = self.track();
        let project = self.session.project();
        let registry = self.session.registry();
        let tracks: Vec<_> = project
            .tracks
            .iter()
            .map(|track| {
                let instrument = track
                    .kind
                    .as_instrument()
                    .map(|inner| inner.instrument_id.as_str())
                    .unwrap_or_default();
                serde_json::json!({
                    "name": track.name,
                    "drum": track.kind.is_drum(),
                    "instrument": registry
                        .descriptor(instrument)
                        .map_or(instrument, |descriptor| descriptor.name.as_ref()),
                    "volume": track.mixer.gain_db.round() as i32,
                    "pan": (track.mixer.pan * 100.0).round() as i32,
                    "mute": track.mixer.mute,
                    "solo": track.mixer.solo,
                })
            })
            .collect();
        let rows: Vec<_> = self
            .rows()
            .into_iter()
            .take(12)
            .map(|row| serde_json::json!([row.pitch, row.label, row.dark]))
            .collect();
        serde_json::json!({
            "tracks": tracks,
            "track": project.tracks.iter().position(|track| track.id == selected),
            "add_track": true,
            "rows": rows,
            "effects": self
                .chain()
                .iter()
                .map(|effect| {
                    let name = registry
                        .descriptor(&effect.effect_id)
                        .map_or(effect.effect_id.as_str(), |descriptor| &descriptor.name);
                    // The slot id travels as text: a JSON number would round it in Java's double.
                    serde_json::json!([effect.id.0.to_string(), name, effect.enabled])
                })
                .collect::<Vec<_>>(),
            "add_effect": self.chain().len() < MAX_EFFECTS,
            "notes": self.notes().collect::<Vec<_>>(),
            "bars": self.length().raw() / BAR.raw(),
            "add_bar": self.timeline_end() + BAR <= BAR * LEGACY_MAX_BARS,
            "bpm": project.tempo_map.initial_bpm(),
            "undo": self.session.can_undo(),
            "redo": self.session.can_redo(),
            "dirty": self.session.is_dirty(),
            "step": step,
        })
    }
}

fn role_name(role: DrumRole) -> &'static str {
    match role {
        DrumRole::Kick => "Kick",
        DrumRole::Snare => "Snare",
        DrumRole::ClosedHat => "Closed Hat",
        DrumRole::OpenHat => "Open Hat",
        DrumRole::Crash => "Crash",
        DrumRole::Tom => "Tom",
    }
}

#[cfg(test)]
#[path = "../../auris-session/src/session/test_soundfont.rs"]
mod test_soundfont;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
pub(super) fn sample_paths(batch: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    use std::io::{Error, ErrorKind};
    let invalid = || Error::new(ErrorKind::InvalidData, "Incomplete sample selection");
    let count = std::fs::read_dir(batch)?.count();
    if !(1..=auris_session::prelude::MAX_SAMPLE_ZONES).contains(&count) {
        return Err(invalid());
    }
    (0..count)
        .map(|index| {
            let mut files = std::fs::read_dir(batch.join(index.to_string()))?;
            let entry = files.next().ok_or_else(invalid)??;
            if !entry.file_type()?.is_file() || files.next().is_some() {
                return Err(invalid());
            }
            Ok(entry.path())
        })
        .collect()
}

#[test]
fn sample_paths_preserve_order_and_duplicate_names() {
    let root = tempfile::tempdir().unwrap();
    let mut expected = Vec::new();
    for i in 0..12 {
        let folder = root.path().join(i.to_string());
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("Tone_C4.wav");
        std::fs::write(&file, []).unwrap();
        expected.push(file);
    }
    assert_eq!(sample_paths(root.path()).unwrap(), expected);
    std::fs::create_dir(root.path().join("12")).unwrap();
    assert!(sample_paths(root.path()).is_err());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_tracks_preserves_only_live_clip_selections() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.track();
        let a = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let second = editor.track();
        let b = editor.clip().unwrap().id;
        editor.begin_clip_selection(b).unwrap();
        editor.toggle_clip_target(b, a).unwrap();
        editor.move_track(first, 1).unwrap();
        assert_eq!(editor.session().project().tracks[0].id, second);
        assert_eq!(editor.track(), second);
        assert_eq!(editor.clip().unwrap().id, b);
        assert_eq!(editor.drag_selection(), &[b, a]);
        editor.undo();
        assert_eq!(editor.session().project().tracks[0].id, first);
        editor.move_track(second, 0).unwrap();
        assert!(editor.drag_selection().is_empty());
    }

    #[test]
    fn track_switches_preserve_current_selection_and_follow_ids_after_reorder() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.track();
        let a = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let other = editor.track();
        let b = editor.clip().unwrap().id;
        editor.add_clip(other, BAR, BAR + BAR).unwrap();
        let c = editor.clip().unwrap().id;
        editor.begin_clip_selection(c).unwrap();
        editor.toggle_clip_target(c, a).unwrap();
        editor.select_header(other).unwrap();
        for switch in [TrackSwitch::Solo, TrackSwitch::Mute, TrackSwitch::Mute] {
            editor.toggle_track_switch(other, switch).unwrap();
            assert_eq!(editor.clip().unwrap().id, c);
            assert_eq!(editor.drag_selection(), &[c, a]);
        }
        assert!(editor.strip(Some(other)).unwrap().solo);
        assert!(!editor.strip(Some(other)).unwrap().mute);
        editor.undo();
        assert!(editor.strip(Some(other)).unwrap().mute);
        editor
            .toggle_track_switch(other, TrackSwitch::Mute)
            .unwrap();
        assert!(
            editor.drag_selection().is_empty(),
            "do not revive a stale selection"
        );
        editor.move_track(first, 1).unwrap();
        editor
            .toggle_track_switch(first, TrackSwitch::Mute)
            .unwrap();
        assert_eq!(editor.track(), first);
        assert_eq!(editor.clip().unwrap().id, a);
        assert!(editor.strip(Some(first)).unwrap().mute);
        assert!(!editor.strip(Some(other)).unwrap().mute);
        editor.remove_track().unwrap();
        assert!(
            editor
                .toggle_track_switch(first, TrackSwitch::Solo)
                .is_err()
        );
        assert_eq!(editor.track(), other);
        assert_eq!(editor.clip().unwrap().id, b);
        assert!(editor.strip(Some(other)).unwrap().solo);
    }

    #[test]
    fn moving_between_tracks_keeps_the_selected_clip_and_undoes_the_entire_drop() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let source = editor.track();
        let moved = editor.clip().unwrap().id;
        editor.toggle(0, 65).unwrap();
        editor.add_track(false).unwrap();
        let destination = editor.track();
        let existing = editor.clip().unwrap().id;
        editor.add_track(true).unwrap();
        let drums = editor.track();
        let at = BAR + Ticks::QUARTER;
        assert!(editor.move_clip(moved, Ticks::ZERO, drums, at).is_err());
        editor
            .move_clip(moved, Ticks::ZERO, destination, at)
            .unwrap();
        assert_eq!(editor.track(), destination);
        assert_eq!(editor.clip().unwrap().id, moved);
        assert!(editor.notes().eq([(0, 65)]));
        assert_eq!(editor.clip_rows(source).count(), 0);
        assert_eq!(editor.clip_rows(destination).count(), 2);
        editor.undo();
        assert_eq!(editor.track(), source);
        assert_eq!(editor.clip().unwrap().id, moved);
        assert_eq!(editor.clip_start(), Ticks::ZERO);
        editor.redo();
        assert_eq!(editor.clip_start(), at);
        assert_eq!(editor.track(), destination);
        editor.select_clip(existing).unwrap();
        assert_eq!(editor.notes().count(), 0);
        editor.save().unwrap();
        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(reopened.clip().is_none());
        assert!(reopened.toggle(0, 60).is_err());
        reopened.select_clip(moved).unwrap();
        assert!(reopened.notes().eq([(0, 65)]));
        assert_eq!(reopened.clip_start(), at);
    }

    #[test]
    fn group_drop_matches_preview_and_refuses_partial_lane_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        let top = editor.track();
        let first = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let mid = editor.track();
        editor.add_clip(mid, BAR, BAR + BAR).unwrap();
        let second = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let bottom = editor.track();
        editor.add_track(true).unwrap();
        let drums = editor.track();
        editor.select_clip(first).unwrap();
        editor.begin_clip_selection(first).unwrap();
        editor.toggle_clip_target(first, second).unwrap();
        assert_eq!(
            editor.group_drop(second, drums, BAR + BAR).unwrap(),
            vec![(first, top, BAR), (second, mid, BAR + BAR)]
        );
        assert_eq!(
            editor.group_drop(second, mid, Ticks::ZERO).unwrap(),
            vec![(first, top, Ticks::ZERO), (second, mid, BAR)]
        );
        let revision = editor.session.revision();
        let plan = editor.group_drop(second, bottom, BAR + BAR).unwrap();
        assert_eq!(plan, vec![(first, mid, BAR), (second, bottom, BAR + BAR)]);
        editor
            .drop_selection(second, bottom, BAR + BAR, revision)
            .unwrap();
        assert_eq!(editor.drag_selection(), &[first, second]);
        editor
            .drop_selection(first, top, Ticks::ZERO, revision)
            .unwrap();
        for (id, lane, at) in plan {
            assert_eq!(editor.session.project().track_of_clip(id), Some(lane));
            assert_eq!(editor.session.clip_start(id), Some(at));
        }
        editor.undo();
        assert_eq!(editor.session.project().track_of_clip(first), Some(top));
        assert_eq!(editor.session.project().track_of_clip(second), Some(mid));
        assert_eq!(editor.session.clip_start(second), Some(BAR));
    }

    #[test]
    fn shifting_a_clip_selection_preserves_spacing_and_clamps_the_group_at_zero() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let track = editor.track();
        editor.add_clip(track, BAR, BAR + BAR).unwrap();
        let second = editor.clip().unwrap().id;
        editor.set_project_grid(Ticks(1));
        assert_eq!(editor.session.grid_step(), Ticks(TICKS_PER_QUARTER));
        let step = Ticks(TICKS_PER_QUARTER / 2);
        editor.set_project_grid(step);
        editor.begin_clip_selection(second).unwrap();
        editor.toggle_clip_target(second, first).unwrap();
        let starts = |editor: &Editor| {
            (
                editor.session.clip_start(first).unwrap(),
                editor.session.clip_start(second).unwrap(),
            )
        };
        editor.nudge_selected_clips(second, true).unwrap();
        assert_eq!(starts(&editor), (step, BAR + step));
        editor.align_selected_clips(second, Ticks(3)).unwrap();
        assert_eq!(starts(&editor), (Ticks(3), BAR + Ticks(3)));
        editor.nudge_selected_clips(second, false).unwrap();
        assert_eq!(starts(&editor), (Ticks::ZERO, BAR));
        editor.nudge_selected_clips(second, false).unwrap();
        assert_eq!(editor.clip_selection(second).unwrap(), &[second, first]);
        editor.undo();
        assert_eq!(starts(&editor), (Ticks(3), BAR + Ticks(3)));
    }

    #[test]
    fn select_all_keeps_primary_and_one_undo_removes_all_duplicates() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let primary = editor.clip().unwrap().id;
        let originals: Vec<_> = editor.session.all_clip_ids().collect();
        assert!(originals.len() > 1);
        editor.begin_clip_selection(primary).unwrap();
        editor.select_all_clips(primary).unwrap();
        let sources = editor.clip_selection(primary).unwrap().to_vec();
        assert_eq!(sources[0], primary);
        assert_eq!(sources.len(), originals.len());
        editor.duplicate_selected_clips(primary).unwrap();
        let copies = editor
            .clip_selection(editor.selected_clip.unwrap())
            .unwrap();
        assert_eq!(copies.len(), sources.len());
        for (&source, &copy) in sources.iter().zip(copies) {
            assert!(!originals.contains(&copy));
            assert_eq!(
                editor.session.project().track_of_clip(source),
                editor.session.project().track_of_clip(copy)
            );
            assert_eq!(
                editor.session.clip_start(copy).unwrap(),
                editor.session.clip_start(source).unwrap()
                    + editor.session.clip_sounding_length(source).unwrap()
            );
        }
        editor.undo();
        assert!(editor.session.all_clip_ids().eq(originals));
    }

    #[test]
    fn mixed_clip_batch_preserves_audio_frames_selection_and_undo() {
        let (_temp, mut editor, audio) = open_editor_with_audio_clip();
        editor.add_track(false).unwrap();
        let midi = editor.clip().unwrap().id;
        editor.select_clip(audio).unwrap();
        let select = |editor: &mut Editor| {
            editor.begin_clip_selection(audio).unwrap();
            editor.toggle_clip_target(audio, midi).unwrap();
        };
        let before = editor.session.project().clone();
        select(&mut editor);
        editor
            .edit_selected_clips(audio, BatchClipEdit::Mute(true))
            .unwrap();
        assert!(editor.session.project().audio_clip(audio).unwrap().muted);
        assert!(editor.session.project().midi_clip(midi).unwrap().1.muted);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.toggle_clip_loop(audio).unwrap();
        let looped = editor.session.project().clone();
        select(&mut editor);
        editor
            .edit_selected_clips(audio, BatchClipEdit::Loop)
            .unwrap();
        assert!(!editor.session.clip_is_looped(audio));
        assert!(editor.session.clip_is_looped(midi));
        editor.undo();
        assert_eq!(editor.session.project(), &looped);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        select(&mut editor);
        editor
            .edit_selected_clips(audio, BatchClipEdit::Split(Ticks::QUARTER))
            .unwrap();
        let rights = editor
            .clip_selection(editor.selected_clip.unwrap())
            .unwrap();
        assert_eq!(rights.len(), 2);
        let project = editor.session.project();
        let left = project.audio_clip(audio).unwrap();
        let right = project.audio_clip(rights[0]).unwrap();
        assert_eq!(right.offset_frames, left.offset_frames + left.length_frames);
        assert_eq!(left.length_frames + right.length_frames, 96_000);
        assert_eq!(right.start, Ticks::QUARTER);
        assert_eq!(project.midi_clip(rights[1]).unwrap().1.start, right.start);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn mixed_clip_batch_failure_restores_earlier_changes() {
        let (_temp, mut editor, audio) = open_editor_with_audio_clip();
        let before = editor.session.project().clone();
        let missing = ClipId(999999);
        let ids = [audio, missing];
        assert!(editor.session.set_clips_muted(&ids, true).is_err());
        assert_eq!(editor.session.project(), &before);
        assert!(editor.session.toggle_clip_loops(&ids).is_err());
        assert_eq!(editor.session.project(), &before);
        assert!(editor.session.split_clips(&ids, Ticks::QUARTER).is_err());
        assert_eq!(editor.session.project(), &before);
        editor.begin_clip_selection(audio).unwrap();
        editor.toggle_clip_target(audio, missing).unwrap();
        assert!(
            editor
                .edit_selected_clips(audio, BatchClipEdit::Split(Ticks::QUARTER))
                .is_err()
        );
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn batch_clip_mute_loop_and_split_keep_selection_and_undo_once() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let second = editor.clip().unwrap().id;
        editor.duplicate_clip(second).unwrap();
        let later = editor.clip().unwrap().id;
        editor.select_clip(first).unwrap();
        let select = |editor: &mut Editor| {
            editor.begin_clip_selection(first).unwrap();
            editor.toggle_clip_target(first, second).unwrap();
        };
        let before = editor.session.project().clone();
        select(&mut editor);
        editor
            .edit_selected_clips(first, BatchClipEdit::Mute(true))
            .unwrap();
        for id in [first, second] {
            assert!(editor.session.project().midi_clip(id).unwrap().1.muted);
        }
        assert_eq!(editor.clip_selection(first).unwrap(), &[first, second]);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        select(&mut editor);
        editor
            .edit_selected_clips(first, BatchClipEdit::Loop)
            .unwrap();
        assert!(editor.session.clip_is_looped(first));
        assert!(editor.session.clip_is_looped(second));
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        select(&mut editor);
        editor.toggle_clip_target(first, later).unwrap();
        assert!(
            editor
                .edit_selected_clips(first, BatchClipEdit::Split(Ticks::ZERO))
                .is_err()
        );
        editor
            .edit_selected_clips(first, BatchClipEdit::Split(Ticks(240)))
            .unwrap();
        let rights = editor
            .clip_selection(editor.selected_clip.unwrap())
            .unwrap();
        assert_eq!(rights.len(), 2);
        assert!(
            rights
                .iter()
                .all(|&id| editor.session.clip_start(id) == Some(Ticks(240)))
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn batch_clip_edits_keep_track_and_time_offsets_and_undo_together() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let top = editor.track();
        let first = editor.clip().unwrap().id;
        editor.add_track(false).unwrap();
        let bottom = editor.track();
        editor.add_clip(bottom, BAR, BAR + BAR).unwrap();
        let second = editor.clip().unwrap().id;
        let counts = |editor: &Editor| {
            (
                editor.clip_rows(top).count(),
                editor.clip_rows(bottom).count(),
            )
        };
        let before = counts(&editor);
        let select = |editor: &mut Editor| {
            editor.begin_clip_selection(second).unwrap();
            editor.toggle_clip_target(second, first).unwrap();
        };
        select(&mut editor);
        editor
            .apply_clip_selection(second, ClipAction::Copy)
            .unwrap();
        assert_eq!(counts(&editor), before);
        editor.select_clip(first).unwrap();
        let at = BAR + BAR;
        editor.paste_clip(at).unwrap();
        assert!(editor.clip_rows(top).any(|row| row.start == at));
        assert!(editor.clip_rows(bottom).any(|row| row.start == at + BAR));
        editor.undo();
        assert_eq!(counts(&editor), before);
        for action in [ClipAction::Cut, ClipAction::Delete] {
            select(&mut editor);
            editor.apply_clip_selection(second, action).unwrap();
            assert_eq!(counts(&editor), (before.0 - 1, before.1 - 1));
            editor.undo();
            assert_eq!(counts(&editor), before);
        }
        select(&mut editor);
        editor.set_clip_muted(first, true).unwrap();
        editor
            .apply_clip_selection(second, ClipAction::Delete)
            .unwrap();
        assert_eq!(counts(&editor), before);
    }

    #[test]
    fn join_uses_the_existing_multiselection_without_substituting_neighbours() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.clip().unwrap().id;
        editor.duplicate_clip(first).unwrap();
        let middle = editor.clip().unwrap().id;
        editor.duplicate_clip(middle).unwrap();
        let last = editor.clip().unwrap().id;
        let before = editor.session.project().clone();
        editor.begin_clip_selection(last).unwrap();
        editor.toggle_clip_target(last, first).unwrap();
        assert!(!editor.joining_clips());
        assert_eq!(editor.join_selected(last).unwrap(), Some(2));
        assert_eq!(editor.selected_clip, Some(first));
        assert!(editor.session.project().midi_clip(middle).is_some());
        assert!(editor.session.project().midi_clip(last).is_none());
        assert!(editor.clip_selection(last).is_none());
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.begin_clip_selection(first).unwrap();
        editor.toggle_clip_target(first, middle).unwrap();
        editor.set_clip_muted(middle, true).unwrap();
        assert_eq!(editor.join_selected(first).unwrap(), None);
        assert!(editor.session.project().midi_clip(middle).is_some());
    }

    #[test]
    fn join_defaults_to_the_previous_neighbour_at_the_end_and_undo_restores_all() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let first = editor.clip().unwrap().id;
        editor.duplicate_clip(first).unwrap();
        let second = editor.clip().unwrap().id;
        editor.duplicate_clip(second).unwrap();
        let third = editor.clip().unwrap().id;
        editor.begin_join(third).unwrap();
        assert_eq!(
            editor.clip_selection(third),
            Some([third, second].as_slice())
        );
        editor.toggle_clip_target(third, second).unwrap();
        editor.toggle_clip_target(third, first).unwrap();
        editor.toggle_clip_target(third, second).unwrap();
        editor.join_selected(third).unwrap();
        assert_eq!(editor.selected_clip, Some(first));
        assert_eq!(editor.clip_rows(track).count(), 1);
        editor.undo();
        assert_eq!(editor.clip_rows(track).count(), 3);
        editor.begin_join(first).unwrap();
        editor.cancel_clip_selection().unwrap();
        assert!(editor.clip_selection(first).is_none());
        editor.begin_join(first).unwrap();
        editor.set_clip_muted(second, true).unwrap();
        assert!(editor.clip_selection(first).is_none());
        editor.begin_join(first).unwrap();
        assert!(editor.join_selected(first).is_err());
        assert_eq!(editor.clip_rows(track).count(), 3);
        editor.undo();
        assert!(!editor.session.project().midi_clip(second).unwrap().1.muted);
    }

    #[test]
    fn cycle_uses_the_entire_repeated_clip_and_next_take_selects_the_audible_clip() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.clip().unwrap().id;
        editor.duplicate_clip(first).unwrap();
        let second = editor.clip().unwrap().id;
        let start = editor.session.clip_start(second).unwrap();
        assert!(start > Ticks::ZERO);
        let original = editor.session.clip_sounding_length(second).unwrap();
        editor.toggle_clip_loop(second).unwrap();
        let length = editor.session.clip_sounding_length(second).unwrap();
        assert!(length > original);
        editor.session.set_loop_enabled(false);
        editor.cycle_over_clip(second).unwrap();
        assert_eq!(editor.loop_region(), Some((start, start + length)));
        assert!(editor.session.project().loop_enabled);

        editor.copy_clip(first).unwrap();
        editor.paste_clip(Ticks::ZERO).unwrap();
        let other = editor.clip().unwrap().id;
        editor.session.choose_take(first).unwrap();
        editor.next_recorded_take(first).unwrap();
        assert_eq!(editor.selected_clip, Some(other));
        assert!(editor.session.project().midi_clip(first).unwrap().1.muted);
        assert!(!editor.session.project().midi_clip(other).unwrap().1.muted);
        editor.next_recorded_take(other).unwrap();
        assert_eq!(editor.selected_clip, Some(first));
    }

    #[test]
    fn clip_clipboard_follows_track_kind_and_survives_empty_tracks() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let id = editor.clip().unwrap().id;
        editor.cut_clip(id).unwrap();
        assert_eq!(editor.clip_rows(track).count(), 0);
        assert!(editor.session.can_paste_clips(track));
        editor.paste_clip(Ticks::ZERO).unwrap();
        let restored = editor.clip().unwrap().id;
        assert_ne!(id, restored);
        editor.copy_clip(restored).unwrap();
        editor.add_track(true).unwrap();
        assert!(!editor.session.can_paste_clips(editor.track()));
        editor.add_track(false).unwrap();
        let target = editor.track();
        assert_ne!(target, track);
        let at = BAR + Ticks(1);
        let expected = BAR;
        let count = editor.clip_rows(target).count();
        editor.paste_clip(at).unwrap();
        let row = editor.clip_rows(target).find(|c| c.selected).unwrap();
        assert_ne!(row.id, restored);
        assert_eq!(row.start, expected);
        editor.undo();
        assert_eq!(editor.clip_rows(target).count(), count);
        editor.redo();
        assert_eq!(editor.clip_rows(target).count(), count + 1);
    }

    #[test]
    fn clip_actions_edit_one_clip_at_a_time_and_restore_the_selection_after_undo() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let clip = editor.clip().unwrap().id;
        let selected = |editor: &Editor| {
            editor
                .clip_rows(track)
                .find(|row| row.selected)
                .map(|row| row.id)
        };

        editor.duplicate_clip(clip).unwrap();
        let copy = selected(&editor).unwrap();
        assert_ne!(copy, clip);
        editor.undo();
        assert_eq!(selected(&editor), Some(clip));
        editor.redo();
        assert_eq!(selected(&editor), Some(copy));

        editor.rename_clip(copy, "Second phrase").unwrap();
        editor.set_clip_muted(copy, true).unwrap();
        editor.toggle_clip_loop(copy).unwrap();
        let row = editor.clip_rows(track).find(|row| row.id == copy).unwrap();
        assert_eq!(row.name, "Second phrase");
        assert!(row.muted);
        assert!(row.length > row.content_length);
        assert!(
            !editor
                .clip_rows(track)
                .find(|row| row.id == clip)
                .unwrap()
                .muted
        );

        let cut = row.start + Ticks(row.content_length.raw() / 2);
        editor.split_clip(copy, cut).unwrap();
        let right = selected(&editor).unwrap();
        assert!(
            editor
                .clip_rows(track)
                .any(|row| row.id == right && row.start == cut)
        );
        editor.remove_clip(right).unwrap();
        assert!(!editor.clip_rows(track).any(|row| row.id == right));
        editor.undo();
        assert!(editor.clip_rows(track).any(|row| row.id == right));
    }

    #[test]
    fn drawing_a_short_clip_selects_only_that_clip_for_note_edits() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let original = editor.clip().unwrap().id;
        let start = BAR + BAR;
        let length = Ticks::QUARTER + Ticks(1);
        editor.add_clip(track, start, start + length).unwrap();
        let drawn = editor.clip().unwrap().id;
        assert_ne!(original, drawn);
        assert_eq!(editor.roll_bars(), Some(3..=3));
        assert!(editor.toggle(5, 60).is_err());
        editor.toggle(4, 60).unwrap();
        assert_eq!(
            (editor.length(), editor.roll_notes().next().unwrap().length),
            (length, Ticks(1))
        );
        editor.select_clip(original).unwrap();
        assert_eq!(editor.notes().count(), 0);
        editor.select_clip(drawn).unwrap();
        assert!(editor.notes().eq([(4, 60)]));
    }

    #[test]
    fn agent_clip_snapshot_keeps_the_selected_take_and_song_position() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(editor.agent_clip().is_none());
        editor.toggle(0, 60).unwrap();
        editor.add_clip(editor.track(), BAR, BAR + BAR).unwrap();
        assert!(editor.agent_clip().is_none());
        editor.toggle(0, 67).unwrap();
        let path = editor.save_agent_clip(temp.path()).unwrap();
        editor.toggle(0, 67).unwrap();
        let score = auris_session::midi_reference::MidiReference::read(&path).unwrap();
        assert_eq!(score.source_origin_ticks, BAR.0);
        assert_eq!(score.tracks[0].notes.len(), 1);
        assert_eq!(score.tracks[0].notes[0].pitch, 67);
    }

    #[test]
    fn moving_a_clip_preserves_local_notes_and_exports_its_timeline_position() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track();
        let first = editor.clip_rows(track).next().unwrap();
        let id = first.id;
        assert_eq!(
            (first.name, first.start, first.length, first.muted),
            ("Piano", Ticks::ZERO, BAR, false)
        );
        assert!(first.selected);
        assert_eq!(first.content_length, BAR);
        assert_eq!(first.notes.len(), 1);
        editor.extend_clip().unwrap();
        editor.undo();
        editor.add_track(false).unwrap();
        assert!(editor.move_clip(id, Ticks::ZERO, track, Ticks(-1)).is_err());
        editor.move_clip(id, Ticks::ZERO, track, BAR).unwrap();
        assert_eq!(editor.timeline_end(), BAR + BAR);
        assert_eq!(editor.loop_region(), Some((Ticks::ZERO, BAR + BAR)));
        assert!(editor.move_clip(id, Ticks::ZERO, track, BAR + BAR).is_err());
        editor.undo();
        assert_eq!(editor.clip_rows(track).next().unwrap().start, Ticks::ZERO);
        assert_eq!(editor.loop_region(), Some((Ticks::ZERO, BAR)));
        editor.redo();
        editor
            .set_roll_loop(BAR - Ticks(4 * STEP_TICKS), BAR + Ticks(4 * STEP_TICKS))
            .unwrap();
        editor.save().unwrap();
        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.clip_start(), BAR);
        assert_eq!(reopened.loop_region(), editor.loop_region());
        assert!(reopened.notes().eq([(0, 60)]));
        let wav = temp.path().join("Moved.wav");
        reopened.export_wave(&wav).unwrap();
        let project = reopened.session.project();
        let silence = project
            .tempo_map
            .ticks_to_samples(BAR, project.sample_rate)
            .raw() as usize;
        let mut output = hound::WavReader::open(wav).unwrap();
        let channels = output.spec().channels as usize;
        let samples = output
            .samples::<i32>()
            .map(|sample| sample.unwrap())
            .collect::<Vec<_>>();
        assert_eq!(samples.len(), silence * channels * 2);
        assert!(
            samples[..silence * channels]
                .iter()
                .all(|sample| *sample == 0)
        );
        assert!(
            samples[silence * channels..]
                .iter()
                .any(|sample| *sample != 0)
        );
    }

    #[test]
    fn glissando_gestures_are_individual_edits_and_reject_stale_previews() {
        use auris_session::prelude::{Glissando, GlissandoId, PitchClasses};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.clip().unwrap().id;
        let line = Glissando::new(
            GlissandoId::default(),
            (Ticks(0), 60.),
            (Ticks(480), 67.),
            PitchClasses::WHITE,
        );
        editor.commit_run(clip, None, Some(line)).unwrap();
        let original = editor.session.glissandi(clip)[0].clone();
        let mut moved = original.clone();
        moved.path[1].value = 69.;
        editor
            .commit_run(clip, Some(&original), Some(moved.clone()))
            .unwrap();
        assert!(editor.commit_run(clip, Some(&original), None).is_err());
        editor.commit_run(clip, Some(&moved), None).unwrap();
        assert!(editor.session.glissandi(clip).is_empty());
        editor.undo();
        assert_eq!(editor.session.glissandi(clip), &[moved]);
        editor.undo();
        assert_eq!(editor.session.glissandi(clip), &[original]);
        editor.undo();
        assert!(editor.session.glissandi(clip).is_empty());
        assert_eq!(editor.roll_notes().count(), 1);
    }

    #[test]
    fn tapping_only_the_active_single_beat_clears_the_cycle() {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let beat = e.signatures().signature_at(Ticks::ZERO).ticks_per_beat();
        e.set_roll_loop(Ticks::ZERO, beat + beat).unwrap();
        assert!(!e.clear_single_beat(beat));
        e.set_roll_loop(beat, beat + beat).unwrap();
        assert!(!e.clear_single_beat(beat + beat));
        assert!(e.clear_single_beat(beat + Ticks(1)));
        assert_eq!(e.loop_region(), None);
        assert!(!e.session.project().loop_enabled);
    }

    #[test]
    fn roll_edits_use_undo_and_keep_the_sketch_and_authored_loop_intact() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.add_bar().unwrap();
        let first = editor.roll_notes().next().unwrap();
        editor
            .edit_roll_note(
                first,
                RollEdit::Move {
                    delta: BAR,
                    pitch: 64,
                },
            )
            .unwrap();
        let moved = editor.roll_notes().next().unwrap();
        assert_eq!((moved.start, moved.pitch), (BAR, 64));
        assert!(editor.remove_roll_notes(&[first]).is_err());
        editor
            .edit_roll_note(moved, RollEdit::Resize(BAR + BAR + BAR))
            .unwrap();
        let resized = editor.roll_notes().next().unwrap();
        assert_eq!(resized.length, BAR);
        assert_eq!(editor.length(), BAR + BAR);
        editor
            .edit_roll_note(resized, RollEdit::Velocity(41))
            .unwrap();
        assert_eq!(editor.roll_notes().next().unwrap().velocity, 41.0 / 127.0);
        editor.undo();
        assert_eq!(editor.roll_notes().next(), Some(resized));
        editor.undo();
        assert_eq!(editor.roll_notes().next(), Some(moved));
        editor.undo();
        assert_eq!(editor.roll_notes().next(), Some(first));
        editor.redo();
        assert_eq!(editor.roll_notes().next(), Some(moved));

        let region = (BAR, BAR + Ticks(4 * STEP_TICKS));
        editor.set_roll_loop(region.0, region.1).unwrap();
        editor.add_bar().unwrap();
        assert_eq!(editor.loop_region(), Some(region));
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.roll_notes().next(), Some(moved));
        assert_eq!(reopened.loop_region(), Some(region));
        assert_eq!(reopened.roll_bars(), Some(1..=3));
    }

    #[test]
    fn clipping_summary_follows_tracks_across_meter_replacement_and_reordering() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = editor.track();
        editor.rename_track(first, "Signal").unwrap();
        editor.add_track(true).unwrap();
        let meters = editor.session.meters();
        meters.report_track(0, [1.2, 0.], true, 32, 48_000.);
        assert!(editor.output_clipped());
        assert!(!editor.master_clipped());
        editor.remember_meter_clips();
        editor.session.meters().clear_clipped();
        editor.move_track(first, 1).unwrap();
        assert_eq!(editor.clipped_tracks().collect::<Vec<_>>(), [(2, "Signal")]);
        editor.session.meters().report_master(0, 1.2, 32, 48_000.);
        assert!(editor.master_clipped());
        editor.clear_meter_clips();
        assert!(!editor.output_clipped());
        assert!(editor.clipped_tracks().next().is_none());
    }

    #[test]
    fn built_in_tracks_have_no_tuning_warning_in_31_edo() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        editor
            .session
            .set_tuning_preset(auris_session::prelude::TuningPreset::Edo(31))
            .unwrap();
        assert_eq!(editor.refresh_tuning_warnings(), 0);
        assert!(editor.track_rows().len() >= 2);
        assert!(editor.track_rows().all(|row| !row.untuned));
    }

    #[test]
    fn track_order_and_names_round_trip_without_changing_selection() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let piano = editor.track();
        editor.add_track(true).unwrap();
        let drums = editor.track();
        let drum_color = editor.track_rows().last().unwrap().color;
        assert_ne!(drum_color, editor.track_rows().next().unwrap().color);
        assert!(editor.rename_track(drums, "   ").is_err());
        editor.rename_track(drums, "  Kit  ").unwrap();
        editor.move_track(drums, 0).unwrap();
        assert_eq!(editor.track(), drums);
        assert!(editor.track_rows().map(|row| row.id).eq([drums, piano]));
        editor.undo();
        assert!(editor.track_rows().map(|row| row.id).eq([piano, drums]));
        editor.redo();
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let first = reopened.track_rows().next().unwrap();
        assert_eq!(
            (first.id, first.name, first.color),
            (drums, "Kit", drum_color)
        );
        assert!(first.selected);
    }

    #[test]
    fn learned_lane_maps_round_trip_between_projects_without_copying_hits() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("maps.json");
        let mut a = Editor::open(&temp.path().join("a"), SessionOptions::headless()).unwrap();
        a.add_track(true).unwrap();
        let track = a.track();
        let lane = a.session.learn_drum_lane(track, None, 90).unwrap();
        a.rename_drum_lane(track, lane, "Clap").unwrap();
        a.assign_lane_role(track, lane, DrumRole::Snare, true)
            .unwrap();
        a.toggle(0, 90).unwrap();
        a.remember_drum_map(track, &path).unwrap();
        let mut b = Editor::open(&temp.path().join("b"), SessionOptions::headless()).unwrap();
        b.add_track(true).unwrap();
        let other = b.track();
        let source = b.session.drum_map_source(other).unwrap();
        let book = auris_session::DrumMapBook::load_at(&path);
        let saved = book.map_for(&source).unwrap();
        let previous = b.session.drum_assignments(other);
        b.session.set_drum_map(other, saved.map.clone()).unwrap();
        assert_eq!(
            b.session.drum_assignments(other),
            a.session.drum_assignments(track)
        );
        assert!(b.notes().next().is_none());
        b.undo();
        assert_eq!(b.session.drum_assignments(other), previous);

        // Exercise the same automatic recall path used by the track picker.
        b.edit_drum_source(Some(&path), |e| e.add_track(true))
            .unwrap();
        let added = b.track();
        assert_ne!(added, other);
        assert_eq!(b.session.drum_assignments(added), Some(saved.map.clone()));
        b.undo();
        assert!(b.session.project().track(added).is_none());
        b.redo();
        assert_eq!(b.session.drum_assignments(added), Some(saved.map.clone()));
        // An edit that leaves the source unchanged cannot overwrite project overrides.
        assert_eq!(b.track(), added);
        b.edit_drum_source(Some(&path), |e| e.rename_drum_lane(added, lane, "Local"))
            .unwrap();
        assert!(
            b.session
                .drum_lanes(added)
                .unwrap()
                .iter()
                .any(|l| l.id == lane && l.name == "Local")
        );
    }

    #[test]
    fn drum_roll_modes_keep_unmapped_hits_visible_across_clips() {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        e.add_track(true).unwrap();
        let track = e.track();
        e.drum_mode = DrumRowsMode::Used;
        assert!(e.octave_rows(4).is_empty());
        e.drum_mode = DrumRowsMode::All;
        let pitches = |e: &Editor| {
            e.octave_rows(4)
                .into_iter()
                .map(|row| row.pitch)
                .collect::<Vec<_>>()
        };
        assert_eq!(pitches(&e), (0..=127).collect::<Vec<u8>>());
        e.toggle_roll_note(Ticks::ZERO, Ticks(120), 127).unwrap();
        e.add_clip(track, BAR * 8, BAR * 9).unwrap();
        e.add_drum_hits(
            e.roll_clip().unwrap(),
            &std::collections::BTreeSet::from([(0, Ticks::ZERO)]),
            Ticks(120),
        )
        .unwrap();
        e.drum_mode = DrumRowsMode::Used;
        assert_eq!(pitches(&e), [0, 127]);
        e.drum_mode = DrumRowsMode::Map;
        assert!(pitches(&e).ends_with(&[0, 127]));
        assert!(!e.rows().iter().any(|row| row.pitch == 127));
        e.undo();
        assert_eq!(pitches(&e).last(), Some(&127));
    }

    #[test]
    fn expanded_drum_lane_follows_edits_across_list_and_roll_pages() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let track = editor.track();
        editor
            .session
            .set_drum_map(track, auris_session::prelude::DrumMap::general_midi())
            .unwrap();
        editor.add_drum_lane(track, 90).unwrap();
        let lane = editor.add_drum_lane(track, 91).unwrap();
        let pages = |e: &Editor| Editor::lane_index(&e.rows(), lane).map(|i| (i / 6, i / 12));
        assert_eq!(pages(&editor), Some((8, 4)));
        editor.move_lane(track, lane, -1).unwrap();
        assert_eq!(pages(&editor), Some((7, 3)));
        editor.undo();
        assert_eq!(pages(&editor), Some((8, 4)));
        editor.undo();
        assert_eq!(pages(&editor), None);
        editor.redo();
        assert_eq!(pages(&editor), Some((8, 4)));
    }

    #[test]
    fn lane_controls_preserve_identity_and_undo_hit_and_role_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let track = editor.track();
        editor
            .session
            .set_drum_map(track, auris_session::prelude::DrumMap::general_midi())
            .unwrap();
        editor.add_drum_lane(track, 90).unwrap();
        let lane = editor.rows().last().unwrap().lane.as_ref().unwrap().0;
        editor.toggle(0, 90).unwrap();
        assert!(editor.remap_lane(track, lane, 36, true).is_err());
        editor.remap_lane(track, lane, 91, false).unwrap();
        assert!(editor.notes().any(|note| note == (0, 90)));
        editor.undo();
        editor.remap_lane(track, lane, 91, true).unwrap();
        assert!(editor.notes().any(|note| note == (0, 91)));
        editor.undo();
        assert!(editor.notes().any(|note| note == (0, 90)));
        editor.move_lane(track, lane, -1).unwrap();
        assert_eq!(editor.rows().iter().rev().nth(1).unwrap().pitch, 90);
        let kick = |editor: &Editor| {
            editor
                .session
                .drum_lanes(track)
                .unwrap()
                .into_iter()
                .filter(|l| l.roles.contains(&DrumRole::Kick))
                .map(|l| l.id)
                .collect::<Vec<_>>()
        };
        let old = kick(&editor);
        editor
            .assign_lane_role(track, lane, DrumRole::Kick, true)
            .unwrap();
        assert_eq!(kick(&editor), [lane]);
        editor.undo();
        assert_eq!(kick(&editor), old);
        editor.undo();
        assert_eq!(editor.rows().last().unwrap().pitch, 90);
    }

    #[test]
    fn drum_lanes_beyond_a_dozen_accept_hits_and_preserve_them_on_removal() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let track = editor.track();
        use auris_session::prelude::DrumMap;
        editor
            .session
            .set_drum_map(track, DrumMap::general_midi())
            .unwrap();
        assert_eq!(editor.rows().len(), 47);
        assert!(editor.add_drum_lane(track, 128).is_err());
        let pitch = 90;
        editor.add_drum_lane(track, 90).unwrap();
        let tail = editor.rows().into_iter().last().unwrap();
        assert_eq!(tail.pitch, pitch);
        let (lane, _) = tail.lane.unwrap();
        editor.rename_drum_lane(track, lane, "Tambourine").unwrap();
        assert_eq!(editor.rows().last().unwrap().label, "Tambourine");
        editor.toggle(0, i32::from(pitch)).unwrap();
        editor.remove_drum_lane(track, lane).unwrap();
        assert!(editor.rows().iter().all(|row| row.pitch != pitch));
        assert!(editor.notes().any(|note| note == (0, pitch)));
        editor.undo();
        assert_eq!(editor.rows().last().unwrap().label, "Tambourine");
    }

    #[test]
    #[cfg(feature = "gpui-desktop-probe")]
    fn opening_notices_distinguish_current_older_and_unstamped_projects() {
        use auris_i18n::messages;
        let lang = crate::gpui_roll::ui_language();
        let root = tempfile::tempdir().unwrap();
        let path =
            Editor::new_document(&root.path().join("Song.auris"), SessionOptions::headless())
                .unwrap()
                .document;
        let open = || {
            Editor::open_document(&path, SessionOptions::headless())
                .unwrap()
                .opening_notice()
        };
        assert!(open().is_none());
        let text = std::fs::read_to_string(&path).unwrap();
        let older = text.replace(env!("CARGO_PKG_VERSION"), "0.1.0");
        std::fs::write(&path, older).unwrap();
        assert_eq!(
            open(),
            Some(messages::opened_from_build(lang, "Song.auris", "0.1.0"))
        );
        let unsigned = text
            .lines()
            .filter(|line| !line.contains("saved_by"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, unsigned).unwrap();
        assert_eq!(
            open(),
            Some(messages::opened_from_older_build(lang, "Song.auris"))
        );
    }

    #[test]
    fn mixed_meter_uses_song_bars_for_clips_and_preserves_tempo_on_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let three_four = TimeSignature::new(3, 4);
        editor.set_signature_point(BAR, three_four).unwrap();
        editor.extend_clip().unwrap();
        let third_bar = BAR + three_four.ticks_per_bar();
        assert_eq!(editor.length(), third_bar);
        assert_eq!(editor.roll_bars(), Some(1..=2));

        let tempo_at = BAR + Ticks::QUARTER;
        editor.set_tempo_point(tempo_at, 72.5, false).unwrap();
        assert_eq!(
            editor.session.project().tempo_map.change_at(tempo_at),
            tempo_at
        );
        editor.undo();
        assert_eq!(
            editor.session.project().tempo_map.change_at(tempo_at),
            Ticks::ZERO
        );
        editor.redo();

        let track = editor.track();
        let eighth = TimeSignature::new(7, 8).ticks_per_beat();
        editor
            .set_signature_point(third_bar, TimeSignature::new(7, 8))
            .unwrap();
        let start = third_bar + eighth;
        editor.add_clip(track, start, start + eighth).unwrap();
        assert_eq!(editor.roll_bars(), Some(3..=3));
        editor
            .set_roll_loop(BAR + Ticks::QUARTER * 2, start + eighth)
            .unwrap();
        editor.save().unwrap();

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.signatures().bar_start(3), third_bar);
        assert_eq!(
            reopened.signatures().signature_at(start),
            TimeSignature::new(7, 8)
        );
        assert_eq!(reopened.session.project().tempo_map.bpm_at(tempo_at), 72.5);
        assert_eq!(
            reopened.loop_region(),
            Some((BAR + Ticks::QUARTER * 2, start + eighth))
        );
        let wave = temp.path().join("Mixed tempo.wav");
        reopened.export_wave(&wave).unwrap();
        let wav = hound::WavReader::open(wave).unwrap();
        let seconds = 5.0 * 60.0 / 120.0 + 3.0 * 60.0 / 72.5;
        let expected = (seconds * f64::from(wav.spec().sample_rate)).round() as u32;
        assert!(wav.duration().abs_diff(expected) <= 1, "{}", wav.duration());
    }

    #[test]
    fn changing_meter_preserves_clips_beyond_the_old_arrangement_limit() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let start = BAR * LEGACY_MAX_BARS;
        editor
            .add_clip(editor.track(), start, start + Ticks::QUARTER)
            .unwrap();
        assert_eq!(editor.roll_bars(), Some(33..=33));
        editor
            .set_signature_point(Ticks::ZERO, TimeSignature::new(3, 4))
            .unwrap();
        assert_eq!(editor.clip_start(), start);
        assert_eq!(editor.roll_bars(), Some(43..=43));
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.timeline_end(), start + Ticks::QUARTER);
    }

    #[test]
    fn tuning_changes_key_faces_without_remapping_note_edits() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let normal = editor.octave_rows(4);
        assert!(normal[10].dark);
        editor
            .session
            .set_tuning_preset(auris_session::prelude::TuningPreset::Edo(31))
            .unwrap();
        let rows = editor.octave_rows(4);
        assert_eq!(rows[10].pitch, 61);
        assert_eq!(rows[10].label, "C4 +39¢");
        assert!(!rows[10].dark);
        assert!(rows[11].period_start);
        assert!(!editor.octave_rows(5)[11].period_start);
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks(STEP_TICKS), rows[10].pitch)
            .unwrap();
        assert!(editor.notes().eq([(0, 61)]));
        editor.undo();
        editor.undo();
        assert_eq!(editor.octave_rows(4)[10].label, normal[10].label);
    }

    #[test]
    fn gpui_roll_edits_the_full_midi_range() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let low = editor.octave_rows(-1);
        let high = editor.octave_rows(9);
        assert_eq!(low.len(), 12);
        assert_eq!(low.last().unwrap().label, "C-1");
        assert_eq!(high.len(), 8);
        assert_eq!(high[0].label, "G9");

        let step = Ticks(STEP_TICKS);
        editor.toggle_roll_note(Ticks::ZERO, step, 0).unwrap();
        editor.toggle_roll_note(step, step, 127).unwrap();
        assert!(editor.toggle_roll_note(step * 2, step, 128).is_err());
        editor.undo();
        assert!(editor.notes().eq([(0, 0)]));
        editor.redo();
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(reopened.notes().eq([(0, 0), (1, 127)]));
    }

    #[test]
    fn selected_note_commands_preserve_intervals_clipboard_and_undo() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let cell = Ticks(160);
        for pitch in [116, 124, 60] {
            editor.toggle_roll_note(cell, cell, pitch).unwrap();
        }
        let selected = |editor: &Editor| {
            editor
                .roll_notes()
                .filter(|n| n.pitch > 100)
                .collect::<Vec<_>>()
        };
        let before = selected(&editor);
        editor
            .command_roll_notes(&before, NoteCommand::Pitch(12))
            .unwrap();
        let shifted = selected(&editor);
        assert_eq!(
            shifted.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            [119, 127]
        );
        assert!(
            editor
                .command_roll_notes(&before, NoteCommand::Cut)
                .is_err()
        );
        editor
            .command_roll_notes(&shifted, NoteCommand::Nudge(cell))
            .unwrap();
        assert!(selected(&editor).iter().all(|n| n.start == cell * 2));
        editor
            .command_roll_notes(&selected(&editor), NoteCommand::Dynamics(24))
            .unwrap();
        let soft = selected(&editor);
        assert!(
            soft.iter()
                .all(|n| (n.velocity - 24.0 / 127.0).abs() < 1e-6)
        );
        editor.command_roll_notes(&soft, NoteCommand::Cut).unwrap();
        assert_eq!(
            editor.roll_notes().map(|n| n.pitch).collect::<Vec<_>>(),
            [60]
        );
        editor.undo();
        assert_eq!(selected(&editor), soft);
        let pasted = editor.paste_roll_notes(cell * 4).unwrap();
        assert_eq!(pasted.len(), 2);
        assert!(pasted.iter().all(|n| n.start == cell * 4));
    }

    #[test]
    fn selected_drum_hits_move_by_lane_as_one_undo_step() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let rows = editor.drum_rows();
        for (index, row) in rows.iter().take(3).enumerate() {
            editor
                .toggle_roll_note(Ticks(240 * index as i64), Ticks(120), row.pitch)
                .unwrap();
        }
        let notes = editor.roll_notes().collect::<Vec<_>>();
        editor
            .command_roll_notes(&notes, NoteCommand::Pitch(1))
            .unwrap();
        assert_eq!(
            editor.roll_notes().map(|n| n.pitch).collect::<Vec<_>>(),
            [rows[0].pitch, rows[0].pitch, rows[1].pitch]
        );
        editor.undo();
        assert_eq!(editor.roll_notes().collect::<Vec<_>>(), notes);
    }

    #[test]
    fn note_clipboard_and_bar_edits_use_the_session_in_mixed_meter() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let three_four = TimeSignature::new(3, 4);
        let seven_eight = TimeSignature::new(7, 8);
        editor.set_signature_point(BAR, three_four).unwrap();
        let third_bar = BAR + three_four.ticks_per_bar();
        editor.set_signature_point(third_bar, seven_eight).unwrap();
        editor.extend_clip().unwrap();
        let cell = Ticks(240);
        editor
            .toggle_roll_note(BAR + Ticks::QUARTER, cell, 67)
            .unwrap();
        let notes: Vec<_> = editor.roll_notes().collect();
        editor.copy_roll_notes(&notes).unwrap();
        let pasted = editor.paste_roll_notes(cell).unwrap();
        assert_eq!((pasted[0].start, pasted[0].pitch), (cell, 67));
        let duplicates = editor.duplicate_roll_notes(&pasted).unwrap();
        assert_eq!(duplicates[0].start, cell * 2);

        editor.edit_bar(2, BarEdit::Copy).unwrap();
        editor.edit_bar(2, BarEdit::Duplicate).unwrap();
        let end = third_bar + seven_eight.ticks_per_bar();
        assert_eq!(editor.length(), end);
        assert_eq!(
            editor.roll_notes().last().unwrap().start,
            third_bar + Ticks(1120)
        );
        editor.edit_bar(3, BarEdit::Paste).unwrap();
        assert_eq!(editor.length(), end + seven_eight.ticks_per_bar());
        editor.edit_bar(3, BarEdit::Delete).unwrap();
        assert_eq!(editor.length(), end);
        editor.edit_bar(2, BarEdit::Insert).unwrap();
        assert_eq!(editor.length(), end + three_four.ticks_per_bar());
        editor.undo();
        assert_eq!(editor.length(), end);
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(
            reopened.roll_notes().last().unwrap().start,
            third_bar + Ticks(1120)
        );
    }

    #[test]
    fn a_range_move_keeps_its_spacing_at_the_clip_edge() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let cell = Ticks(STEP_TICKS);
        editor.toggle_roll_note(cell, cell, 60).unwrap();
        editor.toggle_roll_note(cell * 3, cell, 64).unwrap();
        let notes: Vec<_> = editor.roll_notes().collect();
        editor
            .move_roll_notes(&notes, Ticks::ZERO - BAR, 70)
            .unwrap();
        assert!(editor.notes().eq([(0, 123), (2, 127)]));
        assert!(editor.roll_preview(&notes).is_err());
        let moved: Vec<_> = editor.roll_notes().collect();
        let before = editor.session.revision();
        let preview = editor.roll_preview(&moved).unwrap();
        assert_eq!(preview.notes[0].pitch, 123);
        assert_eq!(preview.notes[1].pitch, 127);
        assert_eq!(preview.notes[1].start, cell * 2);
        assert_eq!(editor.session.revision(), before);
        editor.undo();
        assert!(editor.roll_notes().eq(notes));
    }

    #[test]
    fn quantizing_the_roll_uses_the_project_grid_as_one_edit() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let straight = Ticks(TICKS_PER_QUARTER / 4);
        let triplet = Ticks(TICKS_PER_QUARTER / 3);
        let offset = BAR + Ticks(70);
        editor
            .add_clip(editor.track(), offset, offset + BAR)
            .unwrap();
        editor.toggle_roll_note(straight, straight, 60).unwrap();
        let original = editor.roll_notes().next().unwrap();
        editor.set_project_grid(triplet);
        assert_eq!(
            editor
                .quantize_roll_notes(&[original], Quantize::Both)
                .unwrap(),
            1
        );
        let aligned = editor.roll_notes().next().unwrap();
        assert_eq!((aligned.start, aligned.length), (triplet, triplet));
        assert_eq!(editor.clip_start(), offset);
        assert_eq!(
            editor
                .quantize_roll_notes(&[aligned], Quantize::Both)
                .unwrap(),
            0
        );
        assert!(
            editor
                .quantize_roll_notes(&[original], Quantize::Both)
                .is_err()
        );
        editor.undo();
        assert_eq!(editor.roll_notes().next(), Some(original));
        assert_eq!(editor.session.project().grid, triplet);
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.session.project().grid, triplet);
    }

    #[test]
    fn sketch_edits_round_trip_and_render_the_whole_bar() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(!editor.session.can_undo());
        assert!(editor.toggle(16, 60).is_err());
        assert!(editor.toggle(0, 72).is_err());
        editor.toggle(0, 60).unwrap();
        editor.toggle(15, 71).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.undo();
        assert_eq!(editor.notes().count(), 2);
        editor.redo();
        assert!(editor.notes().eq([(15, 71)]));
        editor.undo();
        editor.save().unwrap();
        let copy = temp.path().join("Copy.auris");
        editor.export_project(&copy).unwrap();
        let mut exported = Session::new(SessionOptions::headless()).unwrap();
        exported.open(&copy).unwrap();
        assert_eq!(
            exported
                .midi_clip(editor.clip().unwrap().id)
                .unwrap()
                .notes
                .len(),
            2
        );

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(reopened.notes().eq([(0, 60), (15, 71)]));
        let output = temp.path().join("Sketch.wav");
        reopened.export_wave(&output).unwrap();
        let mut wav = hound::WavReader::open(output).unwrap();
        assert_eq!(wav.duration(), 96_000);
        assert_eq!(wav.spec().channels, 2);
        assert!(wav.samples::<i32>().any(|sample| sample.unwrap() != 0));
    }

    #[test]
    fn adding_a_bar_and_changing_tempo_fit_existing_sketches() {
        let temp = tempfile::tempdir().unwrap();
        let mut legacy = Session::new(SessionOptions::headless()).unwrap();
        let track = legacy.add_default_instrument_track("Piano").unwrap();
        let clip = legacy
            .add_midi_clip(track, "Piano", Ticks::ZERO, BAR)
            .unwrap();
        legacy
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(STEP_TICKS)))
            .unwrap();
        legacy.set_loop_region(Ticks::ZERO, BAR);
        legacy.set_loop_enabled(true);
        legacy.save_as(&temp.path().join("Sketch.auris")).unwrap();

        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(editor.notes().eq([(0, 60)]));
        assert!(editor.set_tempo(0).is_err());
        editor.add_bar().unwrap();
        assert_eq!(
            editor.session.project().loop_region,
            Some((Ticks::ZERO, BAR + BAR))
        );
        editor.undo();
        assert_eq!(editor.length(), BAR);
        assert_eq!(
            editor.session.project().loop_region,
            Some((Ticks::ZERO, BAR))
        );
        editor.redo();
        editor.toggle(16, 65).unwrap();
        editor.set_tempo(90).unwrap();
        editor.undo();
        assert_eq!(editor.session.project().tempo_map.initial_bpm(), 120.0);
        editor.redo();
        editor.save().unwrap();

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.length(), BAR + BAR);
        assert_eq!(reopened.session.project().tempo_map.initial_bpm(), 90.0);
        assert!(reopened.notes().eq([(0, 60), (16, 65)]));
        let output = temp.path().join("Sketch.wav");
        reopened.export_wave(&output).unwrap();
        let mut wav = hound::WavReader::open(output).unwrap();
        assert_eq!(wav.duration(), 256_000);
        assert!(
            wav.samples::<i32>()
                .skip(256_000)
                .any(|sample| sample.unwrap() != 0)
        );
    }

    fn open_editor_with_audio_clip() -> (tempfile::TempDir, Editor, ClipId) {
        open_editor_with_samples(vec![0; 96_000])
    }

    fn open_editor_with_samples(samples: Vec<i16>) -> (tempfile::TempDir, Editor, ClipId) {
        use auris_session::prelude::AudioBuffer;
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Tone.wav");
        let mut wav = hound::WavWriter::create(
            &source,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        let mut buffer = AudioBuffer::new(1, samples.len(), 48_000.0);
        for (sample, slot) in samples.into_iter().zip(buffer.channel_mut(0)) {
            wav.write_sample(sample).unwrap();
            *slot = f32::from(sample) / 32768.0;
        }
        wav.finalize().unwrap();

        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor
            .place_imported_audio(&source, buffer, Ticks::ZERO)
            .unwrap();
        let id = editor.selected_clip.unwrap();
        (temp, editor, id)
    }

    #[test]
    fn agent_workspace_round_trips_audio_midi_and_samples_inside_the_project() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.set_instrument("auris.synth.lead").unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track();
        let flag = AtomicBool::new(false);
        let command = |name: &str, args: &Value| {
            assert!(crate::agent_modes::available(name, false, false));
            auris_toolbox::live_agent::command(name, args)
                .unwrap()
                .unwrap()
        };
        let run =
            |editor: &mut Editor, name: &str, args: Value| -> std::result::Result<Value, String> {
                let cmd = command(name, &args);
                let reply = if cmd.needs_worker() {
                    let result = editor.begin_agent_job(cmd)?.run(&flag)?;
                    editor.finish_agent_job(result, None, &flag)?
                } else {
                    editor.agent_command(cmd, None)?
                };
                Ok(serde_json::from_str(&reply).unwrap())
            };
        let before = editor.session.agent_document_revision().unwrap();
        let render = json!({"destination":{"kind":"mix","path":"renders/mix.wav"}});
        let mix = run(&mut editor, "render", render.clone()).unwrap();
        assert_eq!(mix["files"][0]["workspace_path"], "renders/mix.wav");
        assert!(run(&mut editor, "render", render).is_err());
        let checked = run(
            &mut editor,
            "verify_render",
            json!({"path":"renders/mix.wav"}),
        )
        .unwrap();
        assert!(checked.is_object());
        let timeline = run(
            &mut editor,
            "export_timeline",
            json!({"output":"bars.json","fps":30}),
        )
        .unwrap();
        assert_eq!(timeline["workspace_path"], "bars.json");
        let midi = run(&mut editor, "export_midi", json!({"output":"idea.mid"})).unwrap();
        assert_eq!(midi["workspace_path"], "idea.mid");
        let listing = run(&mut editor, "workspace", json!({"folder":"renders"})).unwrap();
        assert_eq!(listing["files"][0]["path"], "renders/mix.wav");
        assert_eq!(editor.session.agent_document_revision().unwrap(), before);
        for (name, args) in [
            (
                "import_audio",
                json!({"path":"renders/mix.wav","at_tick":120}),
            ),
            ("import_midi", json!({"path":"idea.mid","at_tick":0})),
            (
                "load_sample",
                json!({"track":track.0,"samples":[{"path":"renders/mix.wav","root_note":60}]}),
            ),
        ] {
            run(&mut editor, name, args).unwrap();
            if name == "load_sample" {
                assert_eq!(editor.session.track_sample_zones(track).len(), 1);
            } else {
                assert!(editor.session.project().tracks.len() > 1);
            }
            editor.undo();
            assert_eq!(
                editor.session.agent_document_revision().unwrap(),
                before,
                "{name}"
            );
        }
        for (name, args) in [
            ("import_audio", json!({"path":"/other.wav","at_tick":0})),
            ("export_midi", json!({"output":"../other.mid"})),
            (
                "export_timeline",
                json!({"output":"ok.json","audio":"/outside.wav"}),
            ),
            (
                "load_sample",
                json!({"track":track.0,"samples":[{"path":"renders/mix.wav"},{"path":"../other.wav"}]}),
            ),
        ] {
            assert!(
                editor
                    .begin_agent_job(command(name, &args))
                    .err()
                    .is_some_and(|message| message == crate::agent_modes::WORKSPACE_ONLY)
            );
        }
        let cancelled = editor
            .begin_agent_job(command("export_midi", &json!({"output":"cancelled.mid"})))
            .unwrap()
            .run(&flag)
            .unwrap();
        assert!(
            editor
                .finish_agent_job(cancelled, None, &AtomicBool::new(true))
                .is_err()
        );
        assert!(
            !editor
                .session
                .workspace_folder()
                .join("cancelled.mid")
                .exists()
        );
    }

    #[test]
    fn remote_audio_preview_hash_guards_import_and_undo() {
        use serde_json::{Value, json};
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            sync::atomic::AtomicBool,
        };
        let (root, mut editor, _) = open_editor_with_samples(vec![1234; 48000]);
        let wav = std::fs::read(root.path().join("Tone.wav")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/tone.wav", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for attempt in 0..3 {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut headers = BufReader::new(&socket).lines();
                assert!(
                    headers
                        .next()
                        .unwrap()
                        .unwrap()
                        .starts_with("GET /tone.wav ")
                );
                for line in headers {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let mut bytes = wav.clone();
                if attempt == 1 {
                    *bytes.last_mut().unwrap() ^= 1;
                }
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
                socket.write_all(&bytes).unwrap();
            }
        });
        let cancel = AtomicBool::new(false);
        let run = |editor: &mut Editor, op: Value| -> std::result::Result<Value, String> {
            let cmd = auris_toolbox::live_agent::command("audio_assets", &json!({"operation":op}))
                .unwrap()
                .unwrap();
            let job = editor.begin_agent_job(cmd)?.run(&cancel)?;
            let result = editor.finish_agent_job(job, None, &cancel)?;
            Ok(serde_json::from_str(&result).unwrap())
        };
        let count = editor.session.project().tracks.len();
        let preview = run(&mut editor, json!({"kind":"preview_url","url":url})).unwrap();
        assert_eq!(preview["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(editor.session.project().tracks.len(), count);
        let import = json!({"kind":"import_url","url":url,"at_tick":960,"name":"Test tone",
            "license":"Test fixture","attribution":"QA","expected_sha256":preview["sha256"]});
        assert!(run(&mut editor, import.clone()).is_err());
        assert_eq!(editor.session.project().tracks.len(), count);
        let result = run(&mut editor, import).unwrap();
        server.join().unwrap();
        assert_eq!(editor.session.project().tracks.len(), count + 1);
        let clip = ClipId(result["clip"].as_u64().unwrap());
        assert_eq!(
            editor.session.project().audio_clip(clip).unwrap().start,
            Ticks(960)
        );
        editor.save().unwrap();
        let reopened = Editor::open_document(&editor.document, SessionOptions::headless()).unwrap();
        assert!(reopened.missing_assets.is_empty());
        let project = reopened.session.project();
        let source = project.audio_clip(clip).unwrap().source;
        let metadata = &project.audio_sources[&source].provenance;
        assert_eq!(metadata["source_url"], url);
        assert_eq!(metadata["license"], "Test fixture");
        assert_eq!(metadata["attribution"], "QA");
        assert_eq!(metadata["sha256"], preview["sha256"].as_str().unwrap());
        editor.undo();
        assert_eq!(editor.session.project().tracks.len(), count);
        assert!(editor.session.project().audio_clip(clip).is_none());
    }

    #[test]
    fn agent_audio_assets_processes_only_project_clips_and_undo_restores_source() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let (root, mut editor, clip) =
            open_editor_with_samples((0..96_000).map(|i| (i % 30_000 - 15_000) as i16).collect());
        let samples = |editor: &Editor| {
            let id = editor.session.project().audio_clip(clip).unwrap().source;
            editor.session.bank().get(id).unwrap().channel(0).to_vec()
        };
        let original = samples(&editor);
        assert!(crate::agent_modes::available("audio_assets", false, false));
        let command = |op: Value| {
            auris_toolbox::live_agent::command("audio_assets", &json!({"operation":op}))
                .unwrap()
                .unwrap()
        };
        for op in [
            json!({"kind":"search","root":"../private","query":""}),
            json!({"kind":"search","root":"/sdcard","query":""}),
        ] {
            assert!(
                matches!(editor.begin_agent_job(command(op)),Err(reason) if reason == crate::agent_modes::WORKSPACE_ONLY)
            );
        }
        // Cancel before any network I/O. All four requests use the shared session worker.
        let stopped = AtomicBool::new(true);
        for op in [
            json!({"kind":"search_online","query":"rain"}),
            json!({"kind":"inspect_page","url":"https://example.invalid/page"}),
            json!({"kind":"preview_url","url":"https://example.invalid/a.wav"}),
            json!({"kind":"import_url","url":"https://example.invalid/a.wav","at_tick":0,"name":"a"}),
        ] {
            assert!(
                editor
                    .begin_agent_job(command(op))
                    .unwrap()
                    .run(&stopped)
                    .is_err()
            );
        }
        assert_eq!(samples(&editor), original);
        for url in ["file:///a.wav", "https://user@example.invalid/a.wav"] {
            assert!(
                editor
                    .begin_agent_job(command(json!({"kind":"preview_url","url":url})))
                    .is_err()
            );
        }
        let cancel = AtomicBool::new(false);
        let run = |editor: &mut Editor, op| {
            let prepared = editor
                .begin_agent_job(command(op))
                .unwrap()
                .run(&cancel)
                .unwrap();
            let reply = editor.finish_agent_job(prepared, None, &cancel).unwrap();
            serde_json::from_str::<Value>(&reply).unwrap()
        };
        let path = editor
            .session
            .resolve_workspace_path("Drums/Kick.WAV")
            .unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(root.path().join("Tone.wav"), &path).unwrap();
        std::fs::write(path.with_extension("txt"), "ignored").unwrap();
        let found = run(
            &mut editor,
            json!({"kind":"search","query":"KICK","recursive":true}),
        );
        assert_eq!(found["matches_in_scan"], 1);
        assert_eq!(found["files"][0]["path"], "Drums/Kick.WAV");
        assert!(!found.to_string().contains("Workspace"));
        assert_eq!(
            run(&mut editor, json!({"kind":"search","query":""}))["matches_in_scan"],
            0
        );
        assert_eq!(
            run(
                &mut editor,
                json!({"kind":"search","root":"Drums","query":""})
            )["files"],
            found["files"]
        );
        let inspect = json!({"kind":"inspect","clip":clip.0});
        let before = run(&mut editor, inspect.clone());
        let edit = json!({"kind":"process","clip":clip.0,"expected_revision":before["revision"],"start_seconds":0.125,"end_seconds":0.625,"reverse":true});
        assert!(command(edit.clone()).is_mutating());
        let prepared = editor
            .begin_agent_job(command(edit.clone()))
            .unwrap()
            .run(&cancel)
            .unwrap();
        assert!(
            editor
                .finish_agent_job(prepared, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(
            run(&mut editor, inspect.clone())["revision"],
            before["revision"]
        );
        assert_eq!(
            run(&mut editor, edit.clone())["original_source_preserved"],
            true
        );
        assert!(editor.begin_agent_job(command(edit)).is_err());
        let after = run(&mut editor, inspect.clone());
        assert_eq!(after["length_frames"], 24000);
        assert_ne!(before["source"], after["source"]);
        assert!(
            samples(&editor)
                .iter()
                .eq(original[6000..30000].iter().rev())
        );
        editor.undo();
        assert_eq!(samples(&editor), original);
        let restored = run(&mut editor, inspect);
        assert_eq!(before["source"], restored["source"]);
        assert_eq!(before["length_frames"], restored["length_frames"]);
    }

    #[test]
    fn agent_sound_design_measures_sources_and_trials_without_editing_the_song() {
        use auris_session::agent_policy::{Decision, Mode, Operation, Policy};
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let (root, mut editor, clip) = open_editor_with_audio_clip();
        assert!(crate::agent_modes::available("sound_design", false, false));
        let flag = AtomicBool::new(false);
        let prepare = |editor: &mut Editor, op: Value| {
            let command =
                auris_toolbox::live_agent::command("sound_design", &json!({"operation":op}))?
                    .unwrap();
            assert!(command.needs_worker() && !command.is_mutating());
            let operation = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            for mode in [Mode::ReadOnly, Mode::Plan] {
                let policy = Policy {
                    mode,
                    ..Default::default()
                };
                assert_eq!(
                    crate::agent_modes::decision(&policy, &operation, true),
                    Decision::Ask
                );
            }
            editor.begin_agent_job(command)?.run(&flag)
        };
        let run = |editor: &mut Editor, op| {
            let result = prepare(editor, op).unwrap();
            let text = editor.finish_agent_job(result, None, &flag).unwrap();
            serde_json::from_str::<Value>(&text).unwrap()
        };
        let path = editor
            .session
            .resolve_workspace_path("baseline.wav")
            .unwrap();
        std::fs::copy(root.path().join("Tone.wav"), path).unwrap();
        let source = json!({"kind":"clip","clip":clip.0,"start_seconds":0.25,"end_seconds":0.5});
        let before = editor.session.revision();
        let compare = json!({"kind":"analyze","source":source,"compare_to":{"kind":"file","path":"baseline.wav"},"profile":{"window_ms":25}});
        let report = run(&mut editor, compare.clone());
        assert_eq!(report["measured"]["duration_ms"].as_f64(), Some(250.0));
        assert_eq!(report["baseline"]["duration_ms"].as_f64(), Some(2000.0));
        assert!(report["profile"].is_object() && report["baseline_profile"].is_object());
        let join = run(
            &mut editor,
            json!({"kind":"inspect_join","outgoing":{"source":source},"incoming":{"source":source}}),
        );
        assert_eq!(join["measured"]["max_abs_step"].as_f64(), Some(0.0));
        assert!(
            prepare(
                &mut editor,
                json!({"kind":"analyze","source":{"kind":"file","path":"../Tone.wav"}})
            )
            .is_err()
        );
        let cancelled = prepare(&mut editor, compare.clone()).unwrap();
        assert!(
            editor
                .finish_agent_job(cancelled, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(before, editor.session.revision());
        let stale = prepare(&mut editor, compare).unwrap();
        editor.add_track(false).unwrap();
        assert!(editor.finish_agent_job(stale, None, &flag).is_err());
        editor.set_instrument("auris.synth.lead").unwrap();
        let track = editor.track();
        let (cutoff, default) = editor
            .instrument_parameters()
            .into_iter()
            .find(|(d, _)| d.key == "cutoff")
            .unwrap();
        let revision = editor.session.agent_document_revision().unwrap();
        let trial = run(
            &mut editor,
            json!({"kind":"preview_instrument","track":track.0,"pitch":60,"hold_ms":200,"tail_ms":100,"edits":[{"param":"cutoff","value":cutoff.min}]}),
        );
        assert_eq!(trial["measured"]["duration_ms"].as_f64(), Some(300.0));
        assert!(trial["baseline"].is_object() && trial["delta_from_baseline"].is_object());
        assert_eq!(trial["input"]["revision"], revision);
        assert_eq!(editor.session.agent_document_revision().unwrap(), revision);
        assert_eq!(
            editor
                .instrument_parameters()
                .into_iter()
                .find(|(d, _)| d.key == "cutoff")
                .unwrap()
                .1,
            default
        );
    }

    #[test]
    fn checkpoint_restore_reports_the_unavailable_recording_and_clears_clip_focus() {
        use auris_session::{CheckpointOperation, live_agent::Command};
        let (root, mut editor, id) = open_editor_with_audio_clip();
        let track = editor.track();
        editor.session.name_version("Take").unwrap();
        let folder = editor.document.parent().unwrap();
        let project = editor.session.project();
        let source = &project.audio_sources[&project.audio_clip(id).unwrap().source];
        let path = source.path.resolve(Some(folder)).unwrap();
        assert!(path.starts_with(root.path()));
        std::fs::rename(path, root.path().join("Unavailable.wav")).unwrap();
        editor.rename_track(track, "Changed").unwrap();
        let cmd = Command::Checkpoints {
            operation: CheckpointOperation::Restore {
                version: "Take".into(),
            },
            expected_revision: Some(editor.session.agent_document_revision().unwrap()),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let result = editor.begin_agent_job(cmd).unwrap().run(&cancel).unwrap();
        editor.finish_agent_job(result, None, &cancel).unwrap();
        assert_eq!(editor.selected_clip, None);
        assert_eq!(editor.missing_assets().len(), 1);
        assert_eq!(
            editor.missing_assets()[0].kind,
            auris_session::MissingAssetKind::Audio
        );
        assert_eq!(editor.missing_assets()[0].tracks, vec![track]);
    }

    #[test]
    fn audio_clip_edits_undo_individually_and_keep_the_imported_source() {
        let (_temp, mut editor, id) = open_editor_with_audio_clip();
        let original = editor.session.project().audio_clip(id).unwrap().clone();
        let quarter = Ticks::QUARTER;
        editor
            .edit_audio_clip(id, AudioClipEdit::TrimStart(quarter))
            .unwrap();
        editor
            .edit_audio_clip(id, AudioClipEdit::TrimEnd(quarter * 3))
            .unwrap();
        editor
            .edit_audio_clip(
                id,
                AudioClipEdit::FadeIn(quarter + Ticks(quarter.raw() / 2)),
            )
            .unwrap();
        editor
            .edit_audio_clip(
                id,
                AudioClipEdit::FadeOut(quarter * 2 + Ticks(quarter.raw() / 2)),
            )
            .unwrap();
        editor.set_audio_clip_gain(id, -6.0).unwrap();
        editor.split_clip(id, quarter * 2).unwrap();

        let right = editor.selected_clip.unwrap();
        assert_ne!(id, right);
        let project = editor.session.project();
        let left_clip = project.audio_clip(id).unwrap();
        let right_clip = project.audio_clip(right).unwrap();
        assert_eq!(left_clip.source, original.source);
        assert_eq!(right_clip.source, original.source);
        assert_eq!(left_clip.offset_frames, 24_000);
        assert_eq!(right_clip.offset_frames, 48_000);
        assert_eq!(left_clip.length_frames, 24_000);
        assert_eq!(right_clip.length_frames, 24_000);
        assert_eq!(left_clip.fade_in_frames, 12_000);
        assert_eq!(right_clip.fade_out_frames, 12_000);
        assert_eq!(right_clip.gain_db, -6.0);
        let preview = editor
            .clip_rows(editor.track())
            .find(|clip| clip.id == right)
            .and_then(|clip| clip.audio)
            .unwrap();
        assert_eq!(preview.fades, (0, 12_000));
        assert_eq!(preview.curves.1, right_clip.fade_out_curve);
        assert_eq!(preview.gain_db, -6.0);

        editor.undo();
        let clip = |editor: &Editor| editor.session.project().audio_clip(id).unwrap().clone();
        assert!(editor.session.project().audio_clip(right).is_none());
        assert_eq!(clip(&editor).length_frames, 48_000);
        editor.undo();
        assert_eq!(clip(&editor).gain_db, 0.0);
        editor.undo();
        assert_eq!(clip(&editor).fade_out_frames, 0);
        editor.undo();
        assert_eq!(clip(&editor).fade_in_frames, 0);
        editor.undo();
        assert_eq!(clip(&editor).length_frames, 72_000);
        editor.undo();
        assert_eq!(clip(&editor).offset_frames, original.offset_frames);
        assert_eq!(clip(&editor).length_frames, original.length_frames);
        editor.redo();
        assert_eq!(clip(&editor).offset_frames, 24_000);
    }

    #[test]
    fn group_drop_counts_only_new_joins_and_undo_restores_manual_fades() {
        let (_temp, mut editor, first) = open_editor_with_audio_clip();
        let beat = Ticks::QUARTER;
        let track = editor.track();
        editor.split_clip(first, beat).unwrap();
        let second = editor.selected_clip.unwrap();
        editor.split_clip(second, beat * 2).unwrap();
        let third = editor.selected_clip.unwrap();
        editor.split_clip(third, beat * 3).unwrap();
        let fourth = editor.selected_clip.unwrap();
        for manual in [false, true] {
            if manual {
                editor.session.set_clip_fades(first, 0, 1200).unwrap();
            }
            editor.select_clip(second).unwrap();
            editor.begin_clip_selection(second).unwrap();
            editor.toggle_clip_target(second, fourth).unwrap();
            let revision = editor.session.revision();
            let target = Ticks(beat.raw() / 2);
            let joins = editor
                .drop_selection(second, track, target, revision)
                .unwrap();
            assert_eq!(joins, if manual { 1 } else { 2 });
            assert_eq!(editor.drag_selection(), &[second, fourth]);
            let fade =
                |ed: &Editor, id| ed.session.project().audio_clip(id).unwrap().fade_out_frames;
            assert_eq!(fade(&editor, first), if manual { 1200 } else { 12000 });
            assert_eq!(fade(&editor, third), 12000);
            assert_eq!(
                editor
                    .drop_selection(second, track, target, revision)
                    .unwrap(),
                0
            );
            editor.undo();
            assert_eq!(editor.session.clip_start(second), Some(beat));
            assert_eq!(editor.session.clip_start(fourth), Some(beat * 3));
            assert_eq!(fade(&editor, first), if manual { 1200 } else { 0 });
            assert_eq!(fade(&editor, third), 0);
        }
    }

    #[test]
    fn a_dragged_audio_join_and_its_clip_options_use_session_history() {
        use auris_session::prelude::FadeCurve::{EqualPower, Linear};

        let (_temp, mut editor, left) = open_editor_with_audio_clip();
        let quarter = Ticks::QUARTER;
        let cut = quarter * 2;
        editor.split_clip(left, cut).unwrap();
        let right = editor.selected_clip.unwrap();
        let track = editor.track();
        assert!(editor.crossfade_clip(right).is_err());
        assert_eq!(editor.move_clip(right, cut, track, quarter).unwrap(), 1);
        assert_eq!(editor.move_clip(right, quarter, track, quarter).unwrap(), 0);
        let clip = |editor: &Editor, id| editor.session.project().audio_clip(id).unwrap().clone();
        assert_eq!(clip(&editor, left).fade_out_frames, 24_000);
        assert_eq!(clip(&editor, right).fade_in_curve, EqualPower);
        assert_eq!(clip(&editor, right).fade_in_frames, 24_000);
        editor.undo();
        assert_eq!(clip(&editor, right).start, cut);
        assert_eq!(clip(&editor, right).fade_in_frames, 0);
        assert_eq!(clip(&editor, left).fade_out_frames, 0);
        editor.redo();

        editor
            .set_audio_clip_option(left, AudioClipOption::FadeOut(Linear))
            .unwrap();
        editor
            .set_audio_clip_option(right, AudioClipOption::FadeIn(Linear))
            .unwrap();
        assert_eq!(clip(&editor, left).fade_out_curve, Linear);
        assert_eq!(clip(&editor, right).fade_in_curve, Linear);
        editor
            .set_audio_clip_option(right, AudioClipOption::ClearFades)
            .unwrap();
        assert_eq!(clip(&editor, right).fade_in_frames, 0);
        assert_eq!(clip(&editor, left).fade_out_frames, 24_000);
        assert_eq!(editor.crossfade_clip(right).unwrap(), 0.5);
        assert_eq!(clip(&editor, left).fade_out_curve, EqualPower);
        assert_eq!(clip(&editor, right).fade_in_curve, EqualPower);
        assert_eq!(clip(&editor, right).fade_in_frames, 24_000);

        editor
            .set_audio_clip_option(right, AudioClipOption::FollowTempo(true))
            .unwrap();
        assert_eq!(clip(&editor, right).source_bpm, Some(120.0));
        editor
            .set_audio_clip_option(right, AudioClipOption::SourceTempo(Some(60.0)))
            .unwrap();
        let audio = clip(&editor, right);
        assert_eq!(editor.session.audio_clip_length_ticks(&audio), quarter);
        editor
            .set_audio_clip_option(right, AudioClipOption::SourceTempo(None))
            .unwrap();
        assert!(!clip(&editor, right).follows_tempo);
        editor.undo();
        assert!(clip(&editor, right).follows_tempo);
        assert_eq!(clip(&editor, right).source_bpm, Some(60.0));
    }

    #[test]
    fn drum_and_synth_tracks_share_the_sketch_length() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.add_track(true).unwrap();
        assert!(editor.is_drum());
        assert_eq!(editor.notes().count(), 0);
        let rows = editor.rows();
        assert_eq!(rows[0].label, "Kick");
        let kick = rows[0].pitch;
        assert!(editor.toggle(0, 60).is_err());
        editor.toggle(4, i32::from(kick)).unwrap();
        assert!(
            editor
                .instruments()
                .iter()
                .all(|(id, _)| id != "auris.physical.piano" && id != "auris.sampler.drums")
        );
        editor.set_instrument("auris.synth.trap_kit").unwrap();
        assert!(editor.set_instrument("auris.synth.lead").is_err());

        editor.add_track(false).unwrap();
        editor.set_instrument("auris.synth.lead").unwrap();
        assert!(editor.set_instrument("auris.sampler.soundfont").is_err());
        editor.toggle(8, 67).unwrap();
        editor.add_bar().unwrap();
        assert_eq!(editor.session.project().tracks.len(), 3);

        // The bar, the note and the sound come off first; then the track goes in one step and
        // the selection falls back to the first track until redo brings it back.
        for _ in 0..4 {
            editor.undo();
        }
        assert_eq!(editor.session.project().tracks.len(), 2);
        assert!(editor.notes().eq([(0, 60)]));
        for _ in 0..4 {
            editor.redo();
        }
        assert!(editor.notes().eq([(8, 67)]));
        editor.select(1).unwrap();
        editor.remove_track().unwrap();
        assert!(!editor.is_drum());
        assert!(editor.notes().eq([(0, 60)]));
        editor.undo();
        editor.save().unwrap();

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.session.project().tracks.len(), 3);
        for index in 0..3 {
            reopened.select(index).unwrap();
            assert_eq!(reopened.length(), BAR + BAR);
        }
        assert!(reopened.notes().eq([(8, 67)]));
        reopened.select(1).unwrap();
        assert!(reopened.notes().eq([(4, kick)]));
        assert!(reopened.select(3).is_err());
        let snapshot = reopened.snapshot();
        assert_eq!(snapshot["track"], 1);
        assert_eq!(snapshot["tracks"][1]["drum"], true);
        assert_eq!(snapshot["tracks"][1]["instrument"], "Trap Kit");
        assert_eq!(snapshot["rows"][0][1], "Kick");
        assert_eq!(snapshot["bars"], 2);
        let output = temp.path().join("Sketch.wav");
        reopened.export_wave(&output).unwrap();
        assert_eq!(hound::WavReader::open(output).unwrap().duration(), 192_000);
    }

    #[test]
    fn sampler_envelope_is_source_aware_and_two_axes_undo_together() {
        use auris_session::prelude::SAMPLER_ID;
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let track = editor
            .session
            .add_instrument_track("Font", SAMPLER_ID)
            .unwrap();
        editor.selected = track;
        editor.selected_clip = None;
        let control = |editor: &mut Editor, key: &str| {
            editor
                .instrument_parameters()
                .into_iter()
                .find(|(d, _)| d.key == key)
                .map(|(d, value)| (ParamTarget::Instrument { track, param: d.id }, value))
        };
        assert!(control(&mut editor, "attack").is_none());
        let switch = control(&mut editor, "envelope").unwrap().0;
        editor.set_parameter(switch, 1.).unwrap();
        let (decay, d) = control(&mut editor, "decay").unwrap();
        let (sustain, s) = control(&mut editor, "sustain").unwrap();
        assert!(
            editor
                .set_parameters(&[(decay, 0.426), (sustain, f32::NAN)])
                .is_err()
        );
        assert_eq!(control(&mut editor, "decay").unwrap().1, d);
        editor
            .set_parameters(&[(decay, 0.426), (sustain, 0.37)])
            .unwrap();
        assert_ne!(control(&mut editor, "decay").unwrap().1, d);
        assert_ne!(control(&mut editor, "sustain").unwrap().1, s);
        editor.undo();
        assert_eq!(control(&mut editor, "decay").unwrap().1, d);
        assert_eq!(control(&mut editor, "sustain").unwrap().1, s);
    }

    fn sample_file(
        staging: &tempfile::TempDir,
        rate: f64,
        name: &str,
    ) -> (std::path::PathBuf, auris_session::prelude::AudioBuffer) {
        let path = staging.path().join(name);
        let mut wav = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..4800 {
            wav.write_sample((12000. * (i as f32 * 0.056).sin()) as i16)
                .unwrap();
        }
        wav.finalize().unwrap();
        let audio = auris_session::decode_audio(&path, rate).unwrap();
        (path, audio)
    }

    #[test]
    fn drum_pad_import_edit_layer_replace_and_reopen() {
        let root = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let track = editor.track();
        let rate = editor.session.project().sample_rate;
        let file = |name: &str| sample_file(&staging, rate, name);
        let initial = editor.current_instrument().unwrap().to_owned();
        editor
            .place_pads(track, vec![file("hit.wav"), file("bell.wav")], None)
            .unwrap();
        assert_eq!(editor.session.drum_pads(track).len(), 2);
        editor.undo();
        assert_eq!(editor.current_instrument(), Some(initial.as_str()));
        assert!(editor.session.drum_pads(track).is_empty());
        let note = editor.rows()[0].pitch;
        editor
            .place_pads(track, vec![file("kick.wav")], Some((note, false)))
            .unwrap();
        let revision = editor.session.revision();
        editor
            .pad_session(track, revision)
            .unwrap()
            .set_drum_pad(
                track,
                note,
                auris_session::DrumPadEdit {
                    gain_db: Some(-3.),
                    tune: Some(2.),
                    one_shot: Some(false),
                    choke: Some(Some(2)),
                },
            )
            .unwrap();
        assert!(editor.pad_session(track, revision).is_err());
        editor
            .place_pads(track, vec![file("layer.wav")], Some((note, true)))
            .unwrap();
        assert_eq!(editor.session.drum_pads(track)[0].names.len(), 2);
        editor
            .place_pads(track, vec![file("new.wav")], Some((note, false)))
            .unwrap();
        assert_eq!(editor.session.drum_pads(track)[0].names.len(), 1);
        editor.undo();
        editor.save().unwrap();
        drop(editor);
        drop(staging);
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let pad = &editor.session.drum_pads(track)[0];
        assert!(pad.loaded && !pad.one_shot);
        assert_eq!(pad.names.len(), 2);
        assert_eq!(pad.choke, Some(2));
        assert!((pad.gain_db + 3.).abs() < 0.01 && (pad.tune - 2.).abs() < 0.01);
        assert!(editor.session.remove_drum_pad(track, note).unwrap());
        assert!(editor.session.drum_pads(track).is_empty());
        editor.undo();
        assert_eq!(editor.session.drum_pads(track).len(), 1);
    }

    #[test]
    fn mobile_agent_sample_edits_are_atomic_undoable_and_saved_with_the_recordings() {
        use serde_json::{Value, json};
        let root = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let rate = editor.session.project().sample_rate;
        editor
            .place_recordings(
                track,
                vec![
                    sample_file(&staging, rate, "First_C3.wav"),
                    sample_file(&staging, rate, "Second_C5.wav"),
                ],
                false,
            )
            .unwrap();
        assert!(crate::agent_modes::available(
            "edit_sample_map",
            false,
            false
        ));
        assert!(
            auris_toolbox::live_agent::definitions()
                .iter()
                .any(|d| d.name == "edit_sample_map")
        );
        let invoke = |editor: &mut Editor, name: &str, args| {
            let command = auris_toolbox::live_agent::command(name, &args)?.unwrap();
            editor
                .agent_command(command, None)
                .map(|reply| serde_json::from_str::<Value>(&reply).unwrap())
        };
        let inspect = |editor: &mut Editor| {
            invoke(editor, "inspect_instrument", json!({"track":track.0})).unwrap()
        };
        assert_eq!(
            inspect(&mut editor)["sample_map"].as_array().unwrap().len(),
            2
        );
        let original = editor.session.track_sample_zones(track);
        for invalid in [
            json!({"zone":1,"low_velocity":1.2}),
            json!({"zone":2,"root_note":60}),
        ] {
            let args =
                json!({"track":track.0,"edits":[{"zone":0,"gain_db":-6},invalid],"remove":[0]});
            assert!(invoke(&mut editor, "edit_sample_map", args).is_err());
            assert_eq!(editor.session.track_sample_zones(track), original);
        }
        let args = json!({"track":track.0,"edits":[{"zone":1,"root_note":64,"low_velocity":0.5,"low_key":36,"high_key":96,"gain_db":-6,"one_shot":true,"choke_group":2}],"remove":[0]});
        editor.begin_agent_request("Remap recordings");
        let report = invoke(&mut editor, "edit_sample_map", args).unwrap();
        editor.end_agent_request();
        let map = inspect(&mut editor)["sample_map"].clone();
        assert_eq!(report["zones"], map);
        assert_eq!(map.as_array().unwrap().len(), 1);
        for (field, expected) in [
            ("root_note", json!(64)),
            ("low_velocity", json!(0.5)),
            ("one_shot", json!(true)),
            ("choke_group", json!(2)),
        ] {
            assert_eq!(map[0][field], expected);
        }
        assert_eq!(map[0]["gain_db"].as_f64(), Some(-6.0));
        assert_eq!(map[0]["keys"]["low"], 36);
        assert_eq!(map[0]["keys"]["high"], 96);
        editor.undo();
        assert_eq!(editor.session.track_sample_zones(track), original);
        editor.redo();
        editor.save().unwrap();
        drop(editor);
        drop(staging);
        let mut reopened = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        assert_eq!(inspect(&mut reopened)["sample_map"], map);
    }

    #[test]
    fn keyboard_recording_keeps_the_original_track_and_releases_held_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        let other = editor.session.add_audio_track("Audio");
        assert_eq!(editor.session.note_take_track(), None);
        editor.start_session_take(Some(Ticks::ZERO), false).unwrap();
        editor.session.set_musical_typing(true);
        editor.selected = other;
        let target = editor.session.note_take_track().unwrap();
        assert_eq!(target, track);
        assert!(editor.session.typing_press(target, "a"));
        assert_eq!(editor.session.typing_keyboard().sounding().count(), 1);
        editor.session.set_musical_typing(false);
        assert_eq!(editor.session.typing_keyboard().sounding().count(), 0);
        let report = editor.session.stop_recording().unwrap();
        assert_eq!(report.takes[0].track, track);
        let clip = report.takes[0].clip.expect("the key press created a clip");
        let clips = editor
            .session
            .project()
            .track(track)
            .unwrap()
            .kind
            .note_clips()
            .unwrap();
        assert_eq!(
            clips.iter().find(|row| row.id == clip).unwrap().notes.len(),
            1
        );
        assert_eq!(editor.session.note_take_track(), None);
        assert!(!editor.session.following_voice());
    }

    #[test]
    fn humming_needs_a_note_track_and_does_not_leak_into_the_next_take() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        assert!(editor.can_record_notes());
        editor.add_singer_track("Singer").unwrap();
        assert!(editor.can_record_notes());
        let audio = editor.session.add_audio_track("Audio");
        editor
            .session
            .arm_track(audio, Some(auris_session::prelude::InputChannels::mono(0)))
            .unwrap();
        assert!(!editor.can_record_notes());
        editor.session.disarm_track(audio);
        editor.selected = audio;
        assert!(!editor.can_record_notes());
        editor.select(0).unwrap();
        assert!(editor.can_record_notes());
        assert!(editor.start_session_take(Some(Ticks::ZERO), true).is_err());
        assert!(!editor.session.voice_input());
        assert!(!editor.session.is_recording());
        editor.start_session_take(None, false).unwrap();
        assert!(!editor.session.following_voice());
        assert!(editor.session.recording_notes());
        assert!(!editor.can_record_notes());
        editor.session.stop_recording().unwrap();
    }

    #[test]
    fn removing_soundfont_keeps_playing_tracks_and_files_but_unregisters_the_font() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Tiny.sf2");
        std::fs::write(&source, super::test_soundfont::bytes()).unwrap();
        let library = root.path().join("library.json");
        let options = || SessionOptions::headless().with_soundfont_library(library.clone());
        let song = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(song.path(), options()).unwrap();
        let font = editor.session.import_soundfont(&source).unwrap();
        let preset = auris_session::prelude::PresetRef {
            font,
            bank: 0,
            patch: 0,
        };
        editor.set_soundfont_preset(preset).unwrap();
        let other = tempfile::tempdir().unwrap();
        assert!(
            Editor::open(other.path(), options())
                .unwrap()
                .session()
                .soundfonts()
                .next()
                .is_some()
        );
        assert_eq!(editor.remove_soundfont(font).unwrap(), 1);
        assert_eq!(editor.selected_preset(), Some(preset));
        assert!(editor.session.soundfont_is_loaded(font));
        assert!(source.exists());
        assert!(
            Editor::open(other.path(), options())
                .unwrap()
                .session()
                .soundfonts()
                .next()
                .is_none()
        );
    }

    #[test]
    fn asset_collection_survives_library_removal_and_rejects_stale_results() {
        let root = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let sf = staging.path().join("Tiny.sf2");
        std::fs::write(&sf, super::test_soundfont::bytes()).unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let font = editor.session.import_soundfont(&sf).unwrap();
        let preset = auris_session::prelude::PresetRef {
            font,
            bank: 0,
            patch: 0,
        };
        editor.set_soundfont_preset(preset).unwrap();
        editor.save().unwrap();
        let copy = |ed: &Editor, cancel| {
            ed.session
                .begin_collect_assets()
                .unwrap()
                .run(&std::sync::atomic::AtomicBool::new(cancel), |_| {})
        };
        assert!(copy(&editor, true).is_none());
        let stale = copy(&editor, false).unwrap();
        editor.toggle(1, 62).unwrap();
        assert_eq!(editor.finish_asset_collection(stale).unwrap(), None);
        assert!(!editor.session.project().soundfonts[&font].path.is_inside());
        let result = copy(&editor, false).unwrap();
        assert_eq!(editor.finish_asset_collection(result).unwrap(), Some(1));
        let result = copy(&editor, false).unwrap();
        assert_eq!(editor.finish_asset_collection(result).unwrap(), Some(0));
        drop(editor);
        drop(staging);
        let reopened = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        assert!(reopened.missing_assets().is_empty());
        assert_eq!(reopened.selected_preset(), Some(preset));
        assert!(reopened.session.soundfont_is_loaded(font));
        assert!(
            reopened.session.project().soundfonts[&font]
                .path
                .is_inside()
        );
    }

    #[test]
    fn sampler_import_preserves_the_clip_collects_files_and_undoes_a_replacement() {
        use auris_session::prelude::{SAMPLER_ID, VelocityRange};
        let root = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track();
        let clip = editor.clip().unwrap().id;
        let rate = editor.session.project().sample_rate;
        let file = |name: &str| sample_file(&staging, rate, name);
        let sf = root.path().join("Tiny.sf2");
        std::fs::write(&sf, super::test_soundfont::bytes()).unwrap();
        let font = editor.session.import_soundfont(&sf).unwrap();
        let preset = auris_session::prelude::PresetRef {
            font,
            bank: 0,
            patch: 0,
        };
        editor.set_soundfont_preset(preset).unwrap();
        assert_eq!(editor.selected_preset(), Some(preset));
        assert!(!editor.session.track_plays_recordings(track));
        let (one, a) = file("Tone_C3.wav");
        let (two, b) = file("Tone_C5.wav");
        editor
            .place_recordings(track, vec![(one, a), (two, b)], false)
            .unwrap();
        let batch = editor.session.track_sample_zones(track);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[1].root - batch[0].root, 24);
        editor.undo();
        assert_eq!(editor.selected_preset(), Some(preset));
        editor
            .place_recordings(track, vec![file("First_C3.wav")], false)
            .unwrap();
        assert!(editor.session.track_plays_recordings(track));
        assert!(editor.selected_preset().is_none());
        editor
            .place_recordings(track, vec![file("Second_C5.wav")], false)
            .unwrap();
        assert_eq!(editor.current_instrument(), Some(SAMPLER_ID));
        assert_eq!(editor.clip().unwrap().id, clip);
        assert_eq!(editor.roll_notes().count(), 1);
        let zones = editor.session.track_sample_zones(track);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[1].root - zones[0].root, 24);
        let mut low = zones[0];
        low.velocity = VelocityRange::new(0., 0.5);
        editor.session.set_sample_zone(track, 0, low).unwrap();
        let (three, c) = file("Tone_A4.wav");
        editor
            .place_recordings(track, vec![(three, c)], true)
            .unwrap();
        assert_eq!(editor.session.track_sample_zones(track).len(), 1);
        editor.undo();
        assert_eq!(
            editor.session.track_sample_zones(track),
            vec![low, zones[1]]
        );
        let keys = editor.instrument_parameters();
        assert!(keys.iter().any(|(d, _)| d.key == "attack"));
        assert!(!keys.iter().any(|(d, _)| d.key == "envelope"));
        editor.save().unwrap();
        drop(editor);
        drop(staging);
        let reopened = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let map = reopened.session.track_sample_map(track);
        assert_eq!(map.len(), 2);
        assert!(map.iter().all(|entry| entry.loaded));
        assert_eq!(map[0].zone, low);
        let mut reopened = reopened;
        reopened.set_soundfont_preset(preset).unwrap();
        assert_eq!(reopened.selected_preset(), Some(preset));
        assert!(reopened.session.track_sample_zones(track).is_empty());
        assert!(
            !reopened
                .instrument_parameters()
                .iter()
                .any(|(d, _)| d.key == "attack")
        );
        reopened.undo();
        assert_eq!(reopened.session.track_sample_map(track), map);
    }

    #[test]
    fn ignored_duplicates_keep_notes_and_reason_across_reopen() {
        use auris_session::lint::{LintScope, LintSuppression, Rule};
        let temp = tempfile::tempdir().unwrap();
        let open = || Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let mut editor = open();
        let clip = editor.clip().unwrap().id;
        let notes = vec![Note::new(60, Ticks::ZERO, Ticks::QUARTER); 2];
        editor.session.replace_notes(clip, notes.clone()).unwrap();
        let rule = LintSuppression {
            rule: Some(Rule::DuplicateNote.name().into()),
            scope: LintScope::Clip { clip },
            reason: String::new(),
        };
        let rev = editor.score_problems().1.revision;
        editor.change_ignore(rev, &rule, true).unwrap();
        assert_eq!(editor.score_problems().1.suppressed, 1);
        assert!(editor.change_ignore_reason(rev, &rule, "stale").is_err());
        editor
            .change_ignore_reason(editor.session.revision(), &rule, "Unison")
            .unwrap();
        editor.save().unwrap();
        drop(editor);
        let mut editor = open();
        assert_eq!(
            editor.session.project().lint_suppressions[0].reason,
            "Unison"
        );
        assert_eq!(editor.score_problems().1.suppressed, 1);
        editor
            .change_ignore(editor.session.revision(), &rule, false)
            .unwrap();
        assert!(
            editor
                .score_problems()
                .1
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::DuplicateNote)
        );
        editor.undo();
        assert_eq!(editor.score_problems().1.suppressed, 1);
        assert_eq!(editor.clip().unwrap().notes, notes);
    }

    #[test]
    fn score_fixes_refresh_reject_stale_taps_and_undo_as_one_edit() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let clip = editor.clip().unwrap().id;
        let notes = [60, 60, 62, 62]
            .into_iter()
            .map(|pitch| Note::new(pitch, Ticks::ZERO, Ticks::QUARTER))
            .collect();
        editor.session.replace_notes(clip, notes).unwrap();
        let before = editor.session.project().clone();
        let (_, report) = editor.score_problems();
        let revision = report.revision;
        let duplicate = report
            .diagnostics
            .iter()
            .find(|d| d.rule == auris_session::lint::Rule::DuplicateNote)
            .unwrap()
            .id();
        assert_eq!(editor.fix_score(revision, Some(&duplicate)).unwrap(), 1);
        assert!(editor.fix_score(revision, None).is_err());
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        let revision = editor.score_problems().1.revision;
        assert!(editor.fix_score(revision, None).unwrap() > 0);
        assert_eq!(editor.clip().unwrap().notes.len(), 2);
        assert!(
            editor
                .score_problems()
                .1
                .diagnostics
                .iter()
                .all(|d| d.rule != auris_session::lint::Rule::DuplicateNote)
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_preview_and_score_restore() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.save().unwrap();
        let cmd = |name: &str, args: Value| {
            auris_toolbox::live_agent::command(name, &args)
                .unwrap()
                .unwrap()
        };
        let flag = AtomicBool::new(false);
        let job = editor
            .begin_agent_job(cmd("preview", json!({"range":{"start_bar":1,"bars":1}})))
            .unwrap();
        let detail = editor
            .finish_agent_job(job.run(&flag).unwrap(), None, &flag)
            .unwrap();
        let root = editor.session.project_folder().unwrap();
        let file = agent_analysis::RenderedPreview::from_report(root, &detail).unwrap();
        assert!(file.checked_path().unwrap().is_file());
        assert!(
            agent_analysis::RenderedPreview::from_report(&root.join("other"), &detail).is_none()
        );
        let clip = editor.clip().unwrap().id.0;
        let revision = editor.session.agent_document_revision().unwrap();
        let pin = cmd(
            "source_material",
            json!({"operation":{"kind":"pin","expected_revision":revision}}),
        );
        let result = editor.agent_command(pin, None).unwrap();
        let source = serde_json::from_str::<Value>(&result).unwrap()["source"].clone();
        editor.toggle(1, 62).unwrap();
        let restore = |rev| {
            cmd(
                "source_material",
                json!({"operation":{"kind":"restore","source":source,"clips":[{"clip":clip}],"expected_revision":rev}}),
            )
        };
        assert!(editor.agent_command(restore(revision), None).is_err());
        editor
            .agent_command(
                restore(editor.session.agent_document_revision().unwrap()),
                None,
            )
            .unwrap();
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
    }

    #[test]
    fn agent_mix_balance_reports_foreground_and_rejects_stale_audio() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track().0;
        let before = editor.session.project().clone();
        let command = || {
            auris_toolbox::live_agent::command(
                "mix_balance",
                &json!({"start_bar":1,"bars":1,"foreground_tracks":[track]}),
            )
            .unwrap()
            .unwrap()
        };
        assert!(crate::agent_modes::available("mix_balance", false, false));
        assert!(!command().is_mutating() && command().needs_worker());
        let flag = AtomicBool::new(false);
        assert!(
            editor
                .begin_agent_job(command())
                .unwrap()
                .run(&AtomicBool::new(true))
                .is_err()
        );
        let result = editor
            .begin_agent_job(command())
            .unwrap()
            .run(&flag)
            .unwrap();
        let text = editor.finish_agent_job(result, None, &flag).unwrap();
        let report: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(report["mix"]["start_bar"], 1);
        assert!(report["mix"]["rms_dbfs"].is_number(), "{report}");
        assert_eq!(report["tracks"][0]["track"], track);
        assert_eq!(report["tracks"][0]["role"], "foreground");
        assert_eq!(&before, editor.session.project());
        let pending = editor.begin_agent_job(command()).unwrap();
        editor.toggle(1, 64).unwrap();
        assert!(
            editor
                .finish_agent_job(pending.run(&flag).unwrap(), None, &flag)
                .unwrap_err()
                .contains("project changed")
        );
    }

    #[test]
    fn agent_measures_track_modulation_without_edits_and_honours_cancellation() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track().0;
        let before = editor.session.project().clone();
        let revision = editor.session.revision();
        let command = |start| {
            serde_json::from_value::<auris_session::live_agent::Command>(json!({
            "action":"modulation_spectrum", "track":track, "start_bar":start, "bars":1, "bands":"octave"
        })).unwrap()
        };
        assert!(!command(1).is_mutating());
        assert!(command(1).needs_worker());
        assert!(editor.begin_agent_job(command(0)).is_err());
        let cancelled = editor.begin_agent_job(command(1)).unwrap();
        assert!(cancelled.run(&AtomicBool::new(true)).is_err());
        let flag = AtomicBool::new(false);
        let result = editor
            .begin_agent_job(command(1))
            .unwrap()
            .run(&flag)
            .unwrap();
        let reply = editor.finish_agent_job(result, None, &flag).unwrap();
        let report: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(report["track"], track);
        assert_eq!(report["regions"].as_array().unwrap().len(), 1);
        let region = &report["regions"][0];
        assert_eq!(region["start_bar"], 1);
        assert_eq!(region["silent"], false);
        assert_eq!(region["bands"].as_array().unwrap().len(), 10);
        assert_eq!(editor.session.project(), &before);
        assert_eq!(editor.session.revision(), revision);

        let pending = editor.begin_agent_job(command(1)).unwrap();
        editor.toggle(1, 64).unwrap();
        let edited = editor.session.project().clone();
        let stale = pending.run(&flag).unwrap();
        let error = editor.finish_agent_job(stale, None, &flag).unwrap_err();
        assert!(error.contains("project changed"));
        assert_eq!(editor.session.project(), &edited);
    }

    #[test]
    fn agent_checks_audio_fixes_one_problem_and_undoes_the_turn() {
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        let clip = editor.clip().unwrap().id;
        editor
            .session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, Ticks::QUARTER); 2])
            .unwrap();
        let before = editor.session.project().clone();
        editor.begin_agent_request("Check a duplicate");
        let command = |args| serde_json::from_value(args).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let job = editor
            .begin_agent_job(command(json!({"action":"lint_project","audio":true})))
            .unwrap();
        let result = job.run(&cancel).unwrap();
        let response = editor.finish_agent_job(result, None, &cancel).unwrap();
        let report: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(report["audio_checked"], true);
        assert!(editor.score_problems().1.audio.is_some());
        let duplicate = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["rule"] == "duplicate_note")
            .unwrap();
        editor
            .agent_command(
                command(json!({"action":"apply_lint_fixes","ids":[duplicate["id"]]})),
                None,
            )
            .unwrap();
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
        assert!(editor.score_problems().1.audio.is_none());
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[cfg(feature = "gpui-desktop-probe")]
    #[test]
    fn layer_dials_and_agent_share_one_shape_and_detach_the_selected_voice() {
        use crate::gpui_roll::layer_shape_ui::{LayerDial, with_layer_dial};
        use auris_session::prelude::{LayerShape, LayerVoice};
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.toggle(0, 64).unwrap();
        let call = |editor: &mut Editor, operation: Value| -> Value {
            let command =
                serde_json::from_value(json!({"action":"layer","operation":operation})).unwrap();
            serde_json::from_str(&editor.agent_command(command, None).unwrap()).unwrap()
        };
        let source = editor.track();
        let added = call(&mut editor, json!({"kind":"add","source":source.0}));
        let layer = TrackId(added["track"].as_u64().unwrap());
        let next = with_layer_dial(
            editor.session.layer_shape(layer).unwrap(),
            LayerDial::Transpose,
            0.75,
        );
        editor.set_layer_shape(layer, next.clone()).unwrap();
        assert_eq!(next.transpose, 12);
        editor.undo();
        assert!(editor.session.layer_shape(layer).unwrap().is_identity());
        editor.redo();
        call(
            &mut editor,
            json!({"kind":"shape","track":layer.0,"shape":{"voice":"top","velocity":0.5}}),
        );
        let report = call(&mut editor, json!({"kind":"read","track":layer.0}));
        assert_eq!(report["shape"]["transpose"], 12);
        assert_eq!(
            editor.session.layer_shape(layer).unwrap().voice,
            LayerVoice::Top
        );
        editor
            .set_layer_shape(layer, LayerShape::default())
            .unwrap();
        assert!(editor.session.layer_shape(layer).unwrap().is_identity());
        editor.undo();
        call(&mut editor, json!({"kind":"detach","track":layer.0}));
        editor.select(1).unwrap();
        assert!(editor.notes().eq([(0, 76)]));
        editor.undo();
        assert_eq!(editor.session.layer_source(layer), Some(source));
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn track_menu_duplicates_layers_and_round_trips_an_empty_project() {
        use crate::gpui_roll::track_edits::TrackEdit;
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::new_document(&root.path().join("Song.auris"), SessionOptions::headless())
                .unwrap();
        editor.toggle(0, 60).unwrap();
        let source = editor.track();
        let choices = |editor: &Editor| {
            TrackEdit::choices(editor.project().track(editor.track()).unwrap()).collect::<Vec<_>>()
        };
        assert!(choices(&editor).contains(&TrackEdit::AddLayer));
        editor.edit_track(source, TrackEdit::Duplicate).unwrap();
        let copy = editor.track();
        assert_ne!(source, copy);
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
        editor.edit_track(copy, TrackEdit::AddLayer).unwrap();
        let layer = editor.track();
        assert_eq!(editor.session.layer_source(layer), Some(copy));
        assert!(choices(&editor).contains(&TrackEdit::DetachLayer));
        editor.edit_track(layer, TrackEdit::DetachLayer).unwrap();
        assert_eq!(editor.session.layer_source(layer), None);
        editor.undo();
        assert_eq!(editor.session.layer_source(layer), Some(copy));
        editor.edit_track(copy, TrackEdit::Delete).unwrap();
        assert_eq!(editor.track(), source);
        assert_eq!(editor.session.layer_source(layer), None);
        editor.undo();
        assert_eq!(editor.session.layer_source(layer), Some(copy));
        editor.redo();
        editor.edit_track(layer, TrackEdit::Delete).unwrap();
        assert!(choices(&editor).contains(&TrackEdit::Delete));
        editor.edit_track(source, TrackEdit::Delete).unwrap();
        assert_eq!(editor.track_rows().len(), 0);
        assert!(editor.roll_clip().is_none());
        editor.undo();
        assert_eq!(editor.track(), source);
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
        editor.redo();
        editor.save().unwrap();
        let mut reopened =
            Editor::open_document(editor.document(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.track_rows().len(), 0);
        reopened.add_named_track(false, "New instrument").unwrap();
        assert!(reopened.roll_clip().is_some());
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn accompany_keeps_the_melody_selected_and_undoes_all_three_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        let id = editor.roll_clip().unwrap();
        assert!(!crate::gpui_roll::part_recipe::can_accompany(
            editor.project(),
            id
        ));
        editor.toggle(0, 60).unwrap();
        editor.toggle(4, 64).unwrap();
        assert!(crate::gpui_roll::part_recipe::can_accompany(
            editor.project(),
            id
        ));
        let before = editor.project().clone();
        editor.accompany_selection(id).unwrap();
        assert_eq!(editor.roll_clip(), Some(id));
        assert_eq!(editor.project().tracks.len(), before.tracks.len() + 3);
        assert_eq!(editor.project().midi_clip(id), before.midi_clip(id));
        editor.undo();
        assert_eq!(editor.project(), &before);
    }

    #[test]
    fn agent_batches_create_a_score_and_roll_back_invalid_edits() {
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let before = editor.session.project().clone();
        let run = |editor: &mut Editor, name: &str, args: Value| {
            let command = auris_toolbox::live_agent::command(name, &args)
                .unwrap()
                .unwrap();
            editor.agent_command(command, None)
        };
        editor.begin_agent_request("Set up the score");
        assert!(run(&mut editor,"setup_tracks",json!({"tracks":[{"kind":"singer","name":"Voice"},{"kind":"instrument","name":"Lead","sound_id":"not-a-portable-sound"}]})).is_err());
        assert_eq!(editor.session.project(), &before);
        let result=run(&mut editor,"setup_tracks",json!({"tracks":[{"kind":"singer","name":"Voice","clips":[{"name":"Verse","start_bar":1,"bars":2}]},{"kind":"instrument","name":"Lead"}]})).unwrap();
        let tracks = serde_json::from_str::<Value>(&result).unwrap()["tracks"].clone();
        let clip = tracks[0]["clips"][0]["clip"].as_u64().unwrap();
        let lead = tracks[1]["track"].as_u64().unwrap();
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        let ready = editor.session.project().clone();
        let rename = json!({"clip":clip,"operation":{"kind":"rename","name":"Opening"}});
        assert!(run(&mut editor,"edit_clips",json!({"operations":[rename,{"clip":999999,"operation":{"kind":"rename","name":"Invalid"}}]})).is_err());
        assert_eq!(editor.session.project(), &ready);
        run(&mut editor, "edit_clips", json!({"operations":[rename]})).unwrap();
        assert_eq!(
            editor
                .session
                .project()
                .midi_clip(auris_session::prelude::ClipId(clip))
                .unwrap()
                .1
                .name,
            "Opening"
        );
        run(&mut editor,"set_harmony",json!({"key":"C major","sections":[{"start_bar":1,"bars":2,"section":"Verse","chords":["I","V"]}]})).unwrap();
        let result = run(
            &mut editor,
            "generate_phrases",
            json!({"phrases":[{"track":lead,"start_bar":1,"bars":2,"part":"lead","seed":7}]}),
        )
        .unwrap();
        let generated = serde_json::from_str::<Value>(&result).unwrap();
        assert_eq!(generated["clips"][0]["track"], lead);
        assert!(generated["clips"][0]["notes"].as_u64().unwrap() > 0);
    }

    #[test]
    fn agent_lyric_batches_reject_partial_updates_and_undo_together() {
        use serde_json::json;
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_singer_track("Lead").unwrap();
        for step in 0..4 {
            editor.toggle(step * 4, 60 + step).unwrap();
        }
        let clip = editor.clip().unwrap().id.0;
        let before = editor.session.project().clone();
        let write = |editor: &mut Editor, second: u64| {
            let cmd = auris_toolbox::live_agent::command(
                "write_lyrics_batch",
                &json!({"writes":[
                    {"clip":clip,"text":"月","reading":"つき","from":0},
                    {"clip":second,"text":"空","reading":"そら","from":2}
                ]}),
            )
            .unwrap()
            .unwrap();
            editor.agent_command(cmd, None)
        };
        assert!(write(&mut editor, 999999).is_err());
        assert_eq!(editor.session.project(), &before);
        write(&mut editor, clip).unwrap();
        assert_eq!(
            editor
                .clip()
                .unwrap()
                .notes
                .iter()
                .map(|note| note.lyric.as_str())
                .collect::<String>(),
            "つきそら"
        );
        assert_eq!(
            editor.session.project().lyrics.text_at(Ticks::ZERO),
            Some("月")
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn large_sketch_reopens_and_accepts_more_tracks_from_the_panel_and_agent() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        for _ in 1..12 {
            editor.add_track(false).unwrap();
        }
        editor.toggle(0, 60).unwrap();
        let last = editor.track();
        editor.save().unwrap();
        drop(editor);
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.select(11).unwrap();
        assert_eq!(editor.track(), last);
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
        assert_eq!(editor.snapshot()["add_track"], true);
        editor.add_named_track(true, "Kit 13").unwrap();
        assert_eq!(editor.session.project().tracks[12].name, "Kit 13");
        assert!(editor.is_drum());
        editor.undo();
        assert_eq!(editor.session.project().tracks.len(), 12);
        editor.redo();
        editor.add_singer_track("Vocal 14").unwrap();
        editor.begin_agent_request("Add one more instrument");
        let command = serde_json::from_value(serde_json::json!({
            "action":"add_track","kind":"instrument","name":"Lead 15"
        }))
        .unwrap();
        editor.agent_command(command, None).unwrap();
        editor.end_agent_request();
        assert_eq!(editor.session.project().tracks[14].name, "Lead 15");
        editor.undo();
        assert_eq!(editor.session.project().tracks.len(), 14);
        editor.redo();
        editor.save().unwrap();
        let reopened =
            Editor::open_document(editor.document(), SessionOptions::headless()).unwrap();
        assert_eq!(reopened.session.project().tracks.len(), 15);
        assert_eq!(reopened.session.project().tracks[11].id, last);
        assert_eq!(reopened.session.project().tracks[13].name, "Vocal 14");
        assert_eq!(reopened.session.project().tracks[14].name, "Lead 15");
    }

    #[test]
    fn agent_comments_use_live_hosts_and_undo_without_changing_notes() {
        use auris_session::prelude::CommentHost;
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.clip().unwrap().id;
        let track = editor.track();
        let before = editor.session.project().clone();
        editor.begin_agent_request("Annotate this passage");
        let call = |editor: &mut Editor, operation: Value| -> std::result::Result<Value, String> {
            let command =
                serde_json::from_value(json!({"action":"edit_comments","operation":operation}))
                    .unwrap();
            let result = editor.agent_command(command, None)?;
            Ok(serde_json::from_str(&result).unwrap())
        };
        let added = call(
            &mut editor,
            json!({"kind":"add","clip":clip.0,"bar":1,"pitch":60,"text":"hold"}),
        )
        .unwrap();
        let id = &added["comment"];
        call(
            &mut editor,
            json!({"kind":"add","track":track.0,"bar":1,"text":"intro"}),
        )
        .unwrap();
        call(
            &mut editor,
            json!({"kind":"add","mixer_node":"track:master","text":"headroom"}),
        )
        .unwrap();
        call(
            &mut editor,
            json!({"kind":"edit","clip":clip.0,"comment":id,"text":"keep\nquiet","bar":1,"beat":2}),
        )
        .unwrap();
        let note = &editor.session.comments(CommentHost::Clip(clip))[0];
        assert_eq!(note.at, Ticks::QUARTER);
        assert_eq!(note.pitch, Some(60));
        assert_eq!(note.text, "keep\nquiet");
        assert!(
            call(
                &mut editor,
                json!({"kind":"remove","track":track.0,"comment":99999})
            )
            .is_err()
        );
        call(
            &mut editor,
            json!({"kind":"remove","clip":clip.0,"comment":id}),
        )
        .unwrap();
        assert!(editor.session.comments(CommentHost::Clip(clip)).is_empty());
        let remaining = &editor.session.comments(CommentHost::Track(track))[0];
        assert_eq!(remaining.id.0, id.as_u64().unwrap());
        assert_eq!(remaining.text, "intro");
        assert_eq!(editor.clip().unwrap().notes.len(), 1);
        editor.end_agent_request();
        editor.undo();
        assert!(editor.session.project() == &before);
    }

    #[test]
    fn agent_backing_preserves_the_lead_and_rejects_cancelled_or_stale_work() {
        use serde_json::{Value, json};
        use std::sync::atomic::AtomicBool;
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.toggle(4, 64).unwrap();
        let lead = editor.clip().unwrap().id;
        let bass = editor.session.add_default_instrument_track("Bass").unwrap();
        let harmony =
            json!({"action":"edit_harmony","start_bar":1,"bars":1,"key":"C major","chords":["I"]});
        editor
            .agent_command(serde_json::from_value(harmony).unwrap(), None)
            .unwrap();
        let make = |editor: &mut Editor| {
            let args = json!({"action":"accompaniment","expected_revision":editor.session.agent_document_revision().unwrap(),"protected_clips":[lead.0],"foreground_clips":[lead.0],"operation":{"kind":"generate","parts":[{"name":"Bass","track":bass.0,"part":"bass","start_bar":1,"bars":1,"seed":37}]}});
            editor
                .begin_agent_job(serde_json::from_value(args).unwrap())
                .unwrap()
        };
        let cancel = AtomicBool::new(false);
        let stale = make(&mut editor).run(&cancel).unwrap();
        editor.toggle(8, 67).unwrap();
        let before = editor.session.project().clone();
        assert!(editor.finish_agent_job(stale, None, &cancel).is_err());
        editor.begin_agent_request("Add bass behind the melody");
        let stopped = make(&mut editor).run(&cancel).unwrap();
        assert!(
            editor
                .finish_agent_job(stopped, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(editor.session.project(), &before);
        let measured = make(&mut editor).run(&cancel).unwrap();
        assert_eq!(editor.session.project(), &before);
        let answer = editor.finish_agent_job(measured, None, &cancel).unwrap();
        let result: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(result["changed"], true);
        assert_eq!(
            editor.session.project().midi_clip(lead),
            before.midi_clip(lead)
        );
        assert_eq!(
            editor
                .session
                .project()
                .track(bass)
                .unwrap()
                .kind
                .note_clips()
                .unwrap()
                .len(),
            1
        );
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_analyzes_a_lead_and_protects_hand_edits() {
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track().0;
        let call = |editor: &mut Editor, args: Value| -> std::result::Result<Value, String> {
            let result = editor.agent_command(serde_json::from_value(args).unwrap(), None)?;
            Ok(serde_json::from_str(&result).unwrap())
        };
        call(&mut editor,json!({"action":"edit_harmony","start_bar":3,"bars":4,"key":"C major","chords":["I","IV","V","I"],"section":"Verse"})).unwrap();
        let result = call(&mut editor,json!({"action":"generate_phrase","track":track,"part":"lead","start_bar":3,"bars":4,"seed":42})).unwrap();
        let clip = result["clip"].as_u64().unwrap();
        let before = editor.session.project().clone();
        let melody = call(&mut editor, json!({"action":"melody_shape","track":track})).unwrap();
        assert_eq!(melody["track"], track);
        assert!(!melody["sections"].as_array().unwrap().is_empty());
        let arrangement = call(&mut editor, json!({"action":"arrangement_shape"})).unwrap();
        assert!(!arrangement["parts"].as_array().unwrap().is_empty());
        assert_eq!(editor.session.project(), &before);
        editor
            .session
            .add_note(
                ClipId(clip),
                auris_session::prelude::Note::new(92, Ticks::ZERO, Ticks::QUARTER),
            )
            .unwrap();
        let changed = editor.session.project().clone();
        let regenerate = json!({"action":"edit_recipe","clips":[clip],"operation":{"kind":"regenerate","take":{"kind":"next"}}});
        assert!(
            call(&mut editor, regenerate)
                .unwrap_err()
                .contains("hand edits")
        );
        assert_eq!(editor.session.project(), &changed);
    }

    #[test]
    fn agent_generates_and_remaps_a_drum_take_in_one_undo() {
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let track = editor.track().0;
        let before = editor.session.project().clone();
        let call = |editor: &mut Editor, args: Value| -> Value {
            serde_json::from_str(
                &editor
                    .agent_command(serde_json::from_value(args).unwrap(), None)
                    .unwrap(),
            )
            .unwrap()
        };
        editor.begin_agent_request("Generate and remap a kick");
        let result = call(
            &mut editor,
            json!({"action":"generate_phrase","track":track,"part":"kick","start_bar":3,"bars":2,"seed":42}),
        );
        let clip = result["clip"].as_u64().unwrap();
        assert!(result["notes"].as_u64().unwrap() > 0);
        let generated = editor.session.project().clone();
        call(
            &mut editor,
            json!({"action":"edit_recipe","clips":[clip],"operation":{"kind":"read"}}),
        );
        assert_eq!(editor.session.project(), &generated);
        call(
            &mut editor,
            json!({"action":"edit_recipe","clips":[clip],"operation":{"kind":"regenerate","take":{"kind":"next"}}}),
        );
        call(
            &mut editor,
            json!({"action":"set_drum_assignment","track":track,"role":"kick","note":35,"remap_clips":true}),
        );
        let take = editor.session.project().midi_clip(ClipId(clip)).unwrap().1;
        assert_eq!(take.recipe.as_ref().unwrap().seed, 43);
        assert!(!take.notes.is_empty());
        assert!(take.notes.iter().all(|n| n.pitch == 35));
        editor.end_agent_request();
        let after = editor.session.project().clone();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        assert_eq!(editor.session.project(), &after);
    }

    #[test]
    fn agent_issue_suggestions_require_valid_text_and_never_publish_or_edit() {
        use auris_session::{issue_report::Suggestion, live_agent::Command};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let before = editor.session.project().clone();
        let command = |title: &str| Command::SuggestIssueReport {
            suggestion: Suggestion {
                title: title.into(),
                explanation: "Observed limitation".into(),
            },
        };
        assert!(editor.agent_command(command(" "), None).is_err());
        let reply: serde_json::Value =
            serde_json::from_str(&editor.agent_command(command("Report"), None).unwrap()).unwrap();
        assert_eq!(reply["published"], false);
        assert_eq!(reply["private_context_included"], false);
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_track_removal_preserves_other_selections_and_undoes_the_turn() {
        use auris_session::live_agent::Command;
        let temp = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::new_document(&temp.path().join("Song.auris"), SessionOptions::headless())
                .unwrap();
        let first = editor.track();
        editor.add_track(false).unwrap();
        let second = editor.track();
        editor.add_track(false).unwrap();
        let third = editor.track();
        let clip = editor.clip().unwrap().id;
        let before = editor.session.project().clone();
        let remove = |editor: &mut Editor, id: TrackId| {
            editor.agent_command(Command::RemoveTrack { track: id.0 }, None)
        };
        editor.begin_agent_request("Remove the tracks");
        remove(&mut editor, second).unwrap();
        assert_eq!(editor.track(), third);
        assert_eq!(editor.clip().unwrap().id, clip);
        assert!(remove(&mut editor, second).is_err());
        assert_eq!(editor.track(), third);
        remove(&mut editor, third).unwrap();
        assert_eq!(editor.track(), first);
        assert!(editor.selected_clip.is_none());
        remove(&mut editor, first).unwrap();
        assert_eq!(editor.track(), TrackId(0));
        assert!(editor.clip().is_none());
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        assert!(editor.session.project().tracks.is_empty());
    }

    #[test]
    fn timing_reset_rejects_a_stale_note_and_undo_restores_the_pin() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.session.add_singer_track("Vocal");
        let clip = editor
            .session
            .add_midi_clip(track, "Verse", Ticks::ZERO, BAR)
            .unwrap();
        editor
            .session
            .add_note(
                clip,
                auris_session::prelude::Note::new(60, Ticks::ZERO, Ticks(480)),
            )
            .unwrap();
        editor.select_clip(clip).unwrap();
        editor.session.set_note_lyric(clip, 0, "か").unwrap();
        let note = editor.roll_notes().next().unwrap();
        let document = editor.document().to_owned();
        let stale = editor.session.revision();
        editor
            .session
            .set_phoneme_duration(clip, 0, 0, Some(0.125))
            .unwrap();
        let revision = editor.session.revision();
        let pinned = editor.session.project().clone();
        assert!(
            editor
                .reset_singer_timing(&document, stale, note, auris_i18n::Language::Japanese)
                .is_err()
        );
        assert!(
            editor
                .reset_singer_timing(
                    Path::new("other.auris"),
                    revision,
                    note,
                    auris_i18n::Language::Japanese
                )
                .is_err()
        );
        assert_eq!(editor.session.project(), &pinned);
        editor
            .reset_singer_timing(&document, revision, note, auris_i18n::Language::Japanese)
            .unwrap();
        assert!(
            editor.session.midi_clip(clip).unwrap().notes[0]
                .phoneme_seconds
                .is_empty()
        );
        editor.undo();
        assert_eq!(editor.session.project(), &pinned);
    }

    #[test]
    fn manual_kana_reading_keeps_original_caption_and_undo_together() {
        use auris_session::prelude::Note;
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.session.add_singer_track("Vocal");
        let clip = editor
            .session
            .add_midi_clip(track, "Verse", Ticks::ZERO, BAR)
            .unwrap();
        editor
            .session
            .replace_notes(
                clip,
                (0..4)
                    .map(|i| Note::new(60, Ticks(i * 480), Ticks(420)))
                    .collect(),
            )
            .unwrap();
        editor.select_clip(clip).unwrap();
        let document = editor.document().to_owned();
        let revision = editor.session.revision();
        let notes = editor.roll_notes().collect::<Vec<_>>();
        assert!(editor.singer_prompt_matches(&document, revision, &notes));
        let mut stale = notes.clone();
        stale[1].pitch += 1;
        assert!(!editor.singer_prompt_matches(&document, revision, &stale));
        let before = editor.session.project().clone();
        let written = "月の夜";
        let reading = "つきのよ";
        assert!(
            editor
                .write_singer_reading(clip, &[0, 1], written, reading)
                .is_err()
        );
        assert_eq!(editor.session.project(), &before);
        assert!(editor.singer_prompt_matches(&document, revision, &notes));
        assert_eq!(
            editor
                .write_singer_reading(clip, &[3, 2, 1, 0], written, reading)
                .unwrap(),
            4
        );
        assert!(!editor.singer_prompt_matches(&document, revision, &notes));
        let project = editor.session.project();
        assert_eq!(project.lyrics.text_at(Ticks::ZERO), Some(written));
        assert_eq!(
            project
                .midi_clip(clip)
                .unwrap()
                .1
                .notes
                .iter()
                .map(|n| n.lyric.as_str())
                .collect::<String>(),
            reading
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);

        editor
            .write_singer_reading(clip, &[3, 2, 1, 0], "月\n空", "つき\nそら")
            .unwrap();
        let project = editor.session.project();
        assert_eq!(project.lyrics.text_at(Ticks::ZERO), Some("月"));
        assert_eq!(project.lyrics.text_at(Ticks(960)), Some("空"));
        assert_eq!(
            project
                .midi_clip(clip)
                .unwrap()
                .1
                .notes
                .iter()
                .map(|n| n.lyric.as_str())
                .collect::<Vec<_>>(),
            ["つ", "き", "そ", "ら"]
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_selection_keeps_storage_indices_and_excludes_stale_roll_notes() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.session.add_singer_track("歌");
        let clip = editor
            .session
            .add_midi_clip(track, "A", Ticks(3840), Ticks(7680))
            .unwrap();
        editor
            .session
            .replace_notes(
                clip,
                vec![
                    Note::new(60, Ticks(0), Ticks(960)),
                    Note::new(64, Ticks(960), Ticks(960)),
                ],
            )
            .unwrap();
        editor.select_clip(clip).unwrap();
        let mut notes = editor.roll_notes().collect::<Vec<_>>();
        notes[0].pitch = 61;
        let snapshot = editor.agent_selection(&notes);
        assert_eq!(snapshot["selected_track_id"], track.0);
        assert_eq!(snapshot["selected_clip_id"], clip.0);
        assert_eq!(snapshot["selected_clips"][0]["start_tick"], 3840);
        assert_eq!(snapshot["selected_note_indices"], serde_json::json!([1]));
        let other = editor
            .session
            .add_midi_clip(track, "B", Ticks(15360), Ticks(7680))
            .unwrap();
        editor.select_clip(other).unwrap();
        assert_eq!(
            editor.agent_selection(&notes)["selected_note_indices"],
            serde_json::json!([])
        );
        assert_eq!(snapshot["selected_track"], "歌");
    }

    #[test]
    fn failed_lyric_navigation_validates_track_note_and_revision_without_editing() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let other = editor.track();
        let track = editor.session.add_singer_track("Singer");
        let clip = editor
            .session
            .add_midi_clip(track, "Verse", Ticks(38400), Ticks(7680))
            .unwrap();
        editor
            .session
            .add_note(clip, Note::new(30, Ticks(2880), Ticks(960)))
            .unwrap();
        let revision = editor.session.revision();
        assert_eq!(editor.select_failed_lyric(revision, other, clip, 0), None);
        assert_eq!(editor.select_failed_lyric(revision, track, clip, 1), None);
        assert_eq!(editor.track(), other);
        assert_eq!(
            editor.select_failed_lyric(revision, track, clip, 0),
            Some(Ticks(41280))
        );
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.roll_notes().next().unwrap().pitch, 30);
        editor.session.set_note_lyric(clip, 0, "あ").unwrap();
        assert_eq!(editor.select_failed_lyric(revision, track, clip, 0), None);
    }

    #[test]
    fn agent_lyric_repair_previews_applies_and_rejects_stale_readings() {
        use auris_session::prelude::Note;
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let session = &mut editor.session;
        let track = session.add_singer_track("Vocal");
        let mut ids = Vec::new();
        for (i, text) in ["ずっときみと", "きみとあえる"].iter().enumerate() {
            let clip = session
                .add_midi_clip(track, "Verse", Ticks(i as i64 * 7680), Ticks(7680))
                .unwrap();
            session
                .replace_notes(
                    clip,
                    (0..6)
                        .map(|i| Note::new(60, Ticks(i * 960), Ticks(800)))
                        .collect(),
                )
                .unwrap();
            session
                .write_lyrics(clip, &[0, 1, 2, 3, 4, 5], text)
                .unwrap();
            ids.push(clip);
        }
        let before = editor.session.project().clone();
        let call = |editor: &mut Editor, args: Value| -> std::result::Result<Value, String> {
            let result = editor.agent_command(serde_json::from_value(args).unwrap(), None)?;
            Ok(serde_json::from_str(&result).unwrap())
        };
        let reference = json!({"clip":ids[0].0,"notes":[0,1,2,3,4,5]});
        let target = json!({"clip":ids[1].0,"notes":[0,1,2,3,4,5]});
        let report=call(&mut editor,json!({"action":"diagnose_song","comparisons":[{"reference":reference,"target":target}]})).unwrap();
        let mut args = json!({"action":"repair_lyrics","target":target,"reference":reference,"expected_revision":report["revision"],"candidates":[{"text":"きっとあえる"}],"apply":false});
        let preview = call(&mut editor, args.clone()).unwrap();
        assert_eq!(preview["selected_candidate"], 1);
        assert_eq!(preview["applied"], false);
        assert_eq!(editor.session.project(), &before);
        args["apply"] = true.into();
        assert_eq!(call(&mut editor, args.clone()).unwrap()["applied"], true);
        assert_ne!(editor.session.project(), &before);
        assert!(call(&mut editor, args).is_err());
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_keeps_display_lyrics_separate_from_sung_readings() {
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_singer_track("Singer").unwrap();
        for step in 0..4 {
            editor.toggle(step * 4, 60 + step).unwrap();
        }
        let clip = editor.clip().unwrap().id.0;
        let track = editor.track().0;
        let before = editor.session.project().clone();
        let call = |editor: &mut Editor, args: Value| {
            editor.agent_command(serde_json::from_value(args).unwrap(), None)
        };
        editor.begin_agent_request("Write a vocal phrase");
        call(
            &mut editor,
            json!({"action":"inspect_singer","track":track}),
        )
        .unwrap();
        let old = editor.session.agent_document_revision().unwrap();
        call(
            &mut editor,
            json!({"action":"write_lyrics","clip":clip,"text":"月の夜","reading":"つきのよ"}),
        )
        .unwrap();
        let sung = |editor: &Editor| {
            editor
                .clip()
                .unwrap()
                .notes
                .iter()
                .map(|note| note.lyric.as_str())
                .collect::<String>()
        };
        assert_eq!(sung(&editor), "つきのよ");
        assert_eq!(
            editor.session.project().lyrics.text_at(Ticks::ZERO),
            Some("月の夜")
        );
        let ornament = |revision: &str| {
            json!({"action":"edit_vocal_notes","clip":clip,"expected_revision":revision,
            "edits":[{"kind":"scoop","index":0,"depth_semitones":1.0,"seconds":0.08}]})
        };
        assert!(call(&mut editor, ornament(&old)).is_err());
        let revision = editor.session.agent_document_revision().unwrap();
        call(&mut editor, ornament(&revision)).unwrap();
        assert_ne!(editor.session.agent_document_revision().unwrap(), revision);
        call(&mut editor,json!({"action":"edit_lyrics","operation":{"kind":"write","lines":[{"text":"月の夜。","start_bar":1,"end_bar":2}]}})).unwrap();
        assert_eq!(sung(&editor), "つきのよ");
        assert_eq!(
            editor.session.project().lyrics.text_at(Ticks::ZERO),
            Some("月の夜。")
        );
        call(&mut editor, json!({"action":"lyric_rhythm","track":track})).unwrap();
        call(
            &mut editor,
            json!({"action":"analyze_lyrics","text":"つきのよ"}),
        )
        .unwrap();
        assert!(editor.session.japanese_dictionary().is_none());
        let written = editor.session.project().clone();
        assert!(
            call(&mut editor, json!({"action":"lyric_accent","track":track}))
                .unwrap_err()
                .contains("dictionary")
        );
        assert_eq!(editor.session.project(), &written);
        editor.end_agent_request();
        let after = editor.session.project().clone();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        assert_eq!(editor.session.project(), &after);
    }

    #[test]
    fn agent_automation_merges_replaces_and_clears_only_the_requested_lane() {
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        editor.set_volume(-8).unwrap();
        let before = editor.session.project().clone();
        let call = |editor: &mut Editor, target: &str, operation: Value, revision: &Value| {
            let command=serde_json::from_value(json!({"action":"automation","target":{"kind":target,"track":track.0},"operation":operation,"expected_revision":revision})).unwrap();
            editor
                .agent_command(command, None)
                .map(|r| serde_json::from_str::<Value>(&r).unwrap())
        };
        let read = |editor: &mut Editor, target| {
            call(editor, target, json!({"kind":"read"}), &Value::Null).unwrap()
        };
        let gain = "track_gain";
        let pan = "track_pan";
        editor.begin_agent_request("Ride the volume and pan");
        let start = read(&mut editor, gain);
        let set = json!({"kind":"set","curve":"linear","points":[{"at_tick":0,"value":-12},{"at_tick":960,"value":-6}]});
        let first = call(&mut editor, gain, set, &start["revision"]).unwrap();
        let merge = json!({"kind":"set","points":[{"at_tick":480,"value":-9}]});
        call(&mut editor, gain, merge, &first["revision"]).unwrap();
        let merged = read(&mut editor, gain);
        assert_eq!(merged["total"], 3);
        assert_eq!(merged["points"][1]["at_tick"], 480);
        let clear = json!({"kind":"clear"});
        assert!(call(&mut editor, gain, clear.clone(), &first["revision"]).is_err());
        let invalid = json!({"kind":"set","replace":true,"points":[{"at_tick":0,"value":-1},{"at_tick":720,"value":999}]});
        assert!(call(&mut editor, gain, invalid, &merged["revision"]).is_err());
        assert_eq!(read(&mut editor, gain), merged);
        let replace = json!({"kind":"set","curve":"hold","replace":true,"points":[{"at_tick":240,"value":-10}]});
        call(&mut editor, gain, replace, &merged["revision"]).unwrap();
        let replaced = read(&mut editor, gain);
        assert_eq!(replaced["total"], 1);
        assert_eq!(replaced["curve"], "Hold");
        let position = read(&mut editor, pan);
        call(
            &mut editor,
            pan,
            json!({"kind":"set","points":[{"at_tick":120,"value":0.25}]}),
            &position["revision"],
        )
        .unwrap();
        let fresh = read(&mut editor, gain);
        call(&mut editor, gain, clear, &fresh["revision"]).unwrap();
        assert_eq!(read(&mut editor, gain)["total"], 0);
        assert_eq!(read(&mut editor, pan)["points"][0]["value"], 0.25);
        assert_eq!(editor.strip(Some(track)).unwrap().gain_db, -8.);
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_arrangement_and_lanes_require_fresh_reads_and_undo_together() {
        use auris_session::live_agent::Command;
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.clip().unwrap().id.0;
        let before = editor.session.project().clone();
        let apply = |editor: &mut Editor, args: Value| {
            let command: Command = serde_json::from_value(args).unwrap();
            editor.agent_command(command, None)
        };
        let read = |editor: &mut Editor, args| {
            serde_json::from_str::<Value>(&apply(editor, args).unwrap()).unwrap()
        };
        let curve = json!({"action":"edit_clip_curve","clip":clip,"curve":{"kind":"controller","number":1},"operation":{"kind":"read"}});
        let runs = json!({"action":"edit_glissando","clip":clip,"operation":{"kind":"read"}});
        editor.begin_agent_request("Arrange the opening bar");
        let old = read(&mut editor, curve.clone());
        apply(&mut editor,json!({"action":"edit_timeline","operation":{"kind":"set_tempo","at_tick":0,"bpm":104.0}})).unwrap();
        apply(&mut editor,json!({"action":"edit_timeline","operation":{"kind":"set_meter","at_tick":0,"numerator":3,"denominator":4}})).unwrap();
        apply(&mut editor,json!({"action":"edit_clip","clip":clip,"operation":{"kind":"rename","name":"Opening"}})).unwrap();
        assert_eq!(editor.clip().unwrap().name, "Opening");
        let write = |revision: &Value| {
            json!({"action":"edit_clip_curve","clip":clip,"curve":curve["curve"],"expected_revision":revision,
            "operation":{"kind":"merge","points":[{"at_tick":120,"value":0.5}]}})
        };
        let arranged = editor.session.project().clone();
        assert!(apply(&mut editor, write(&old["revision"])).is_err());
        assert_eq!(editor.session.project(), &arranged);
        let fresh = read(&mut editor, curve.clone());
        apply(&mut editor, write(&fresh["revision"])).unwrap();
        assert_eq!(read(&mut editor, curve)["points"][0]["at_tick"], 120);
        let draw = |revision: &Value| {
            json!({"action":"edit_glissando","clip":clip,"expected_revision":revision,
            "operation":{"kind":"write","path":[{"bar":1,"beat":1.0,"pitch":60},{"bar":1,"beat":2.0,"pitch":72}],"steps":"white"}})
        };
        assert!(apply(&mut editor, draw(&fresh["revision"])).is_err());
        let empty = read(&mut editor, runs.clone());
        apply(&mut editor, draw(&empty["revision"])).unwrap();
        assert_eq!(
            read(&mut editor, runs)["glissandi"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        editor.end_agent_request();
        let after = editor.session.project().clone();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        assert_eq!(editor.session.project(), &after);
    }

    #[test]
    fn agent_mixer_uses_live_ids_rejects_cycles_and_undoes_the_turn() {
        use auris_session::live_agent::Command;
        use serde_json::{Value, json};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let lead = editor.track();
        editor.add_bus_track("Returns".into());
        let bus = editor.track();
        let before = editor.session.project().clone();
        let apply = |editor: &mut Editor, operation: Value| {
            let command: Command =
                serde_json::from_value(json!({"action":"mixer_graph","operation":operation}))
                    .unwrap();
            editor
                .agent_command(command, None)
                .map(|report| serde_json::from_str::<Value>(&report).unwrap())
        };
        editor.begin_agent_request("Balance the lead and send it to Returns");
        let graph = apply(&mut editor, json!({"action":"read"})).unwrap();
        let node = |id: TrackId| {
            graph["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|node| node["track_id"] == id.0)
                .unwrap()["id"]
                .clone()
        };
        let source = node(lead);
        let target = node(bus);
        apply(
            &mut editor,
            json!({"action":"set_strip","node":source,"gain_db":-6,"pan":-0.25}),
        )
        .unwrap();
        let strip = editor.strip(Some(lead)).unwrap();
        assert_eq!((strip.gain_db, strip.pan), (-6., -0.25));
        apply(&mut editor,json!({"action":"add_output","source":source,"target":target,"gain_db":-12,"pre_fader":false})).unwrap();
        assert_eq!(
            editor.session.project().track(lead).unwrap().outputs.len(),
            2
        );
        let added = apply(
            &mut editor,
            json!({"action":"add_effect","input":target,"effect":"auris.fx.compressor"}),
        )
        .unwrap();
        let effect = &added["result"]["effect"];
        let parameters = apply(&mut editor, json!({"action":"parameters","node":effect})).unwrap();
        assert!(!parameters["parameters"].as_array().unwrap().is_empty());
        apply(
            &mut editor,
            json!({"action":"set_sidechain","effect":effect,"source":source}),
        )
        .unwrap();
        let routed = editor.session.project().clone();
        assert!(
            apply(
                &mut editor,
                json!({"action":"connect","source":target,"target":target})
            )
            .is_err()
        );
        assert!(
            apply(
                &mut editor,
                json!({"action":"set_strip","node":source,"gain_db":-3,"pan":2})
            )
            .is_err()
        );
        assert_eq!(editor.session.project(), &routed);
        editor.end_agent_request();
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        editor.redo();
        assert_eq!(editor.session.project(), &routed);
    }

    #[test]
    fn agent_performance_batch_preserves_notes_and_undoes_together() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let mut clips = Vec::new();
        for pitch in [60, 67] {
            editor.add_track(false).unwrap();
            editor.toggle(0, pitch).unwrap();
            clips.push(editor.clip().unwrap().id);
        }
        let before = editor.session.project().clone();
        editor.begin_agent_request("Shape both clips");
        let command = serde_json::from_value(serde_json::json!({
            "action":"set_performance","edits":[
                {"clip":clips[0].0,"preset":"piano_ballad"},
                {"clip":clips[1].0,"settings":{"swing_percent":60}}
            ]
        }))
        .unwrap();
        editor.agent_command(command, None).unwrap();
        editor.end_agent_request();
        for clip in clips {
            assert!(!editor.session.clip_transforms(clip).unwrap().is_empty());
            assert_eq!(
                editor.session.midi_clip(clip).unwrap().notes,
                before.midi_clip(clip).unwrap().1.notes
            );
        }
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_sound_performance_and_loop_share_one_undo() {
        use auris_session::live_agent::{
            Command, InstrumentControl, performance::PerformancePatch,
        };
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.set_instrument("auris.synth.lead").unwrap();
        editor.toggle(0, 60).unwrap();
        let track = editor.track().0;
        let clip = editor.clip().unwrap().id.0;
        let cutoff = |editor: &mut Editor| {
            editor
                .instrument_parameters()
                .into_iter()
                .find(|(d, _)| d.key == "cutoff")
                .unwrap()
        };
        let (descriptor, original) = cutoff(&mut editor);
        let before = editor.session.project().clone();
        let inspect = || Command::InspectPerformance {
            clip,
            drum_voice: None,
        };
        let patch = |param: &str| InstrumentControl {
            track,
            param: param.into(),
            value: auris_session::live_agent::ControlValue::Number(descriptor.min),
        };
        editor.begin_agent_request("Adjust the lead and loop two bars");
        editor.agent_command(inspect(), None).unwrap();
        assert!(
            editor
                .agent_command(
                    Command::SetInstrumentParams {
                        edits: vec![patch("cutoff"), patch("unknown_control")],
                        expected_revision: None
                    },
                    None
                )
                .is_err()
        );
        assert_eq!(editor.session.project(), &before);
        editor
            .agent_command(
                Command::SetInstrumentParams {
                    edits: vec![patch("cutoff")],
                    expected_revision: None,
                },
                None,
            )
            .unwrap();
        assert_eq!(cutoff(&mut editor).1, descriptor.min);
        editor
            .agent_command(
                Command::SetPerformance {
                    clip: Some(clip),
                    track: None,
                    clips: vec![],
                    drum_voice: None,
                    preset: None,
                    edits: vec![],
                    settings: Some(Box::new(PerformancePatch {
                        swing_percent: Some(60),
                        ..Default::default()
                    })),
                },
                None,
            )
            .unwrap();
        let report = editor.agent_command(inspect(), None).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["settings"]["swing_percent"], 60);
        editor
            .agent_command(
                Command::SetLoop {
                    start_bar: 2,
                    bars: 2,
                },
                None,
            )
            .unwrap();
        editor.end_agent_request();
        assert_eq!(
            editor.loop_region(),
            Some((Ticks::from_beats(4.), Ticks::from_beats(12.)))
        );
        editor.undo();
        assert_eq!(editor.session.project(), &before);
        assert_eq!(cutoff(&mut editor).1, original);
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn prism_lfo_edits_persist_and_undo_individually() {
        use auris_session::prism::{LfoEdit, MsegPreset, MsegShape, PRISM_ID};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.set_instrument(PRISM_ID).unwrap();
        let track = editor.track();
        let before = editor.session.prism_patch(track);
        let mut expected = before.lfo_shapes;
        expected[3] = MsegShape::preset(MsegPreset::Triangle);
        editor
            .session
            .edit_prism_lfo(track, 3, LfoEdit::Preset(MsegPreset::Triangle))
            .unwrap();
        for remove in [false, true] {
            assert!(
                editor
                    .session
                    .edit_prism_lfo(
                        track,
                        3,
                        LfoEdit::Point {
                            x: 0.25,
                            y: 0.85,
                            remove
                        }
                    )
                    .unwrap()
            );
        }
        assert_eq!(editor.session.prism_patch(track).lfo_shapes, expected);
        editor.undo();
        let edited = editor.session.prism_patch(track);
        assert_eq!(edited.lfo_shapes[3].points.len(), 4);
        assert_eq!(edited.lfo_shapes[3].points[1].y, 0.85);
        assert_eq!(edited.fx_order, before.fx_order);
        editor.save().unwrap();
        let opened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(
            opened.session.prism_patch(track).lfo_shapes,
            edited.lfo_shapes
        );
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn prism_wave_edits_only_the_selected_frame_and_oscillator() {
        use auris_session::prism::{CustomWaveTableData, FRAMES, PRISM_ID};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.set_instrument(PRISM_ID).unwrap();
        let track = editor.track();
        let rev = editor.session.revision();
        let mut expected = CustomWaveTableData::from_factory(0);
        expected.set_harmonic(FRAMES - 1, 15, 0.0);
        editor
            .prism_session(track, rev)
            .unwrap()
            .replace_prism_wavetable(track, 2, Some(expected.clone()))
            .unwrap();
        assert!(editor.prism_session(track, rev).is_err());
        for amount in [0.35, 0.75, 1.0, 0.0] {
            editor
                .session
                .step_prism_harmonic(track, 2, 0, FRAMES - 1, 15)
                .unwrap();
            expected.set_harmonic(FRAMES - 1, 15, amount);
            let patch = editor.session.prism_patch(track);
            assert!(patch.custom_tables[0].is_none() && patch.custom_tables[1].is_none());
            assert_eq!(
                patch.custom_tables[2].as_ref().unwrap().frames,
                expected.frames
            );
        }
        editor.undo();
        assert_eq!(
            editor.session.prism_patch(track).custom_tables[2]
                .as_ref()
                .unwrap()
                .harmonic_at(FRAMES - 1, 15),
            1.
        );
        editor.redo();
        editor.save().unwrap();
        let reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert_eq!(
            reopened.session.prism_patch(track).custom_tables[2]
                .as_ref()
                .unwrap()
                .frames,
            expected.frames
        );
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn prism_matrix_edits_are_revision_checked_and_undoable() {
        use auris_session::prism::{MAX_MOD_ROUTES, MatrixEdit::*, ModSource, PRISM_ID};
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.set_instrument(PRISM_ID).unwrap();
        let track = editor.track();
        let original = editor.session.prism_patch(track);
        let i = original.modulations.len();
        let stale = editor.session.revision();
        for edit in [
            Add,
            Source(i),
            Target(i),
            Increase(i),
            Polarity(i),
            Auxiliary(i),
            Bypass(i),
        ] {
            editor
                .edit_prism_matrix(track, editor.session.revision(), edit)
                .unwrap();
        }
        editor.edit_prism_matrix(track, stale, Remove(i)).unwrap();
        let patch = editor.session.prism_patch(track);
        let route = &patch.modulations[i];
        assert_ne!(route.source, ModSource::Lfo1);
        assert_eq!(route.target, "filter1_resonance");
        assert!((route.amount - 0.45).abs() < 0.0001);
        assert!(route.bypass);
        assert_eq!(route.aux_source, Some(ModSource::ModWheel));
        assert_eq!(patch.fx_order, original.fx_order);
        editor
            .edit_prism_matrix(track, editor.session.revision(), Remove(i))
            .unwrap();
        assert_eq!(editor.session.prism_patch(track).modulations.len(), i);
        editor.undo();
        assert_eq!(editor.session.prism_patch(track).modulations.len(), i + 1);
        for _ in i..=MAX_MOD_ROUTES {
            editor
                .edit_prism_matrix(track, editor.session.revision(), Add)
                .unwrap();
        }
        assert_eq!(
            editor.session.prism_patch(track).modulations.len(),
            MAX_MOD_ROUTES
        );
    }

    #[cfg(any(feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
    #[test]
    fn prism_rack_swaps_once_and_ignores_stale_taps() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor
            .set_instrument(auris_session::prism::PRISM_ID)
            .unwrap();
        let track = editor.track();
        let revision = editor.session.revision();
        let original = editor.session.prism_patch(track).fx_order;
        let mut expected = original;
        expected.swap(0, 1);
        editor.move_prism_fx(track, revision, 0, 1).unwrap();
        editor.move_prism_fx(track, revision, 0, 1).unwrap();
        assert_eq!(editor.session.prism_patch(track).fx_order, expected);
        editor.undo();
        assert_eq!(editor.session.prism_patch(track).fx_order, original);
        editor.redo();
        assert_eq!(editor.session.prism_patch(track).fx_order, expected);
    }

    #[test]
    fn instrument_controls_change_audio_and_survive_reopening() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.set_instrument("auris.synth.lead").unwrap();
        editor.toggle(0, 60).unwrap();
        let (cutoff, default) = editor
            .instrument_parameters()
            .into_iter()
            .find(|(descriptor, _)| descriptor.key == "cutoff")
            .unwrap();
        let before = temp.path().join("Original.wav");
        let after = temp.path().join("Edited.wav");
        editor.export_wave(&before).unwrap();
        assert!(
            editor
                .set_instrument_parameter(cutoff.id, f32::NAN)
                .is_err()
        );
        assert_ne!(default, cutoff.min);
        editor
            .set_instrument_parameter(cutoff.id, cutoff.min)
            .unwrap();
        editor.export_wave(&after).unwrap();
        assert_ne!(
            std::fs::read(before).unwrap(),
            std::fs::read(after).unwrap()
        );
        editor.save().unwrap();

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        reopened.select(1).unwrap();
        assert_eq!(reopened.current_instrument(), Some("auris.synth.lead"));
        let value = reopened
            .instrument_parameters()
            .into_iter()
            .find(|(descriptor, _)| descriptor.key == "cutoff")
            .unwrap()
            .1;
        assert_eq!(value, cutoff.min);
    }

    fn peak(path: &Path) -> i32 {
        hound::WavReader::open(path)
            .unwrap()
            .samples::<i32>()
            .map(|sample| sample.unwrap().abs())
            .max()
            .unwrap()
    }

    #[test]
    fn bus_outputs_keep_their_level_and_tap_and_change_rendered_audio() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let track = editor.track();
        editor.toggle(0, 60).unwrap();
        editor.add_bus_track("Returns".into());
        let bus = editor.track();
        let to = Destination::Bus(bus);
        let post = Tap::PostFader;
        let pre = Tap::PreFader;
        assert!(
            editor
                .change_routing(bus, RoutingChange::Destination(to))
                .is_err()
        );
        editor
            .change_routing(track, RoutingChange::Destination(to))
            .unwrap();
        let track_data = |editor: &Editor| editor.session.project().track(track).unwrap().clone();
        assert_eq!(track_data(&editor).outputs.len(), 2);
        editor
            .change_routing(track, RoutingChange::Remove(Destination::Master, post))
            .unwrap();
        let wav = temp.path().join("Routed.wav");
        editor.export_wave(&wav).unwrap();
        let unity = peak(&wav);
        assert!(unity > 0);
        let output = ParamTarget::Output {
            track,
            to,
            tap: post,
        };
        editor.set_parameter(output, -6.0).unwrap();
        editor.export_wave(&wav).unwrap();
        let attenuated = peak(&wav);
        assert!((0.49..0.52).contains(&(f64::from(attenuated) / f64::from(unity))));
        editor
            .change_routing(track, RoutingChange::SwitchTap(to, post))
            .unwrap();
        assert!(editor.set_parameter(output, -9.0).is_err());
        editor
            .set_parameter(ParamTarget::TrackGain(track), -24.0)
            .unwrap();
        editor.export_wave(&wav).unwrap();
        assert!(peak(&wav).abs_diff(attenuated) <= 2);
        editor.save().unwrap();

        let mut reopened =
            Editor::open_document(editor.document(), SessionOptions::headless()).unwrap();
        let saved = track_data(&reopened);
        assert_eq!(saved.outputs.len(), 1);
        assert_eq!(saved.outputs[0].key(), (to, pre));
        assert_eq!(saved.outputs[0].gain_db, -6.0);
        reopened
            .change_routing(track, RoutingChange::Destination(to))
            .unwrap();
        assert!(track_data(&reopened).outputs.is_empty());
        reopened.undo();
        assert_eq!(track_data(&reopened).outputs, saved.outputs);
    }

    #[test]
    fn sidechain_selection_uses_the_effect_and_survives_a_project_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let source = editor.track();
        editor.add_bus_track("Ducked".into());
        let bus = editor.track();
        editor.add_insert(Some(bus), "auris.fx.compressor").unwrap();
        let slot = editor.strip(Some(bus)).unwrap().effects[0].id;
        assert!(editor.supports_sidechain(Some(bus), slot));
        assert!(editor.set_sidechain(Some(bus), slot, Some(bus)).is_err());
        editor.set_sidechain(Some(bus), slot, Some(source)).unwrap();
        editor.undo();
        assert_eq!(editor.session.effect_sidechain(Some(bus), slot), None);
        editor.redo();
        editor.save().unwrap();

        let mut reopened =
            Editor::open_document(editor.document(), SessionOptions::headless()).unwrap();
        assert_eq!(
            reopened.session.effect_sidechain(Some(bus), slot),
            Some(source)
        );
        reopened.set_sidechain(Some(bus), slot, None).unwrap();
        assert_eq!(reopened.session.effect_sidechain(Some(bus), slot), None);
    }

    #[test]
    fn shaper_previews_cover_every_monitored_shaper() {
        for (id, picture) in crate::effect_picture::EffectPicture::ALL {
            assert_eq!(
                shaper_kind(id).is_some(),
                picture.kind() == auris_session::ResonanceKind::Shaper,
                "{id}"
            );
        }
    }

    #[test]
    fn effect_monitor_follows_only_supported_inserts() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.add_insert(None, "auris.fx.filter").unwrap();
        editor.add_insert(None, "auris.fx.gain").unwrap();
        let filter = editor.strip(None).unwrap().effects[0].id;
        let gain = editor.strip(None).unwrap().effects[1].id;
        editor.monitor_effect(Some((None, filter)));
        assert!(editor.effect_monitor.watching());
        editor.monitor_effect(Some((None, gain)));
        assert!(editor.effect_monitor.watching());
        editor.monitor_effect(Some((Some(editor.track()), gain)));
        assert!(!editor.effect_monitor.watching());
        editor.add_insert(None, "auris.fx.compressor").unwrap();
        let compressor = editor.strip(None).unwrap().effects[2].id;
        let revision = editor.session().revision();
        assert!(matches!(
            dynamics_kind("auris.fx.compressor"),
            Some(Dynamics::Level(transfer::Transfer::Compressor))
        ));
        editor.monitor_effect(Some((None, compressor)));
        assert!(editor.effect_monitor.watching());
        editor.monitor_effect(None);
        assert!(!editor.effect_monitor.watching());
        assert_eq!(editor.session().revision(), revision);
    }

    #[test]
    fn master_insert_parameters_keep_their_slot_when_reordered_and_saved() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let output = temp.path().join("Master.wav");
        editor.export_wave(&output).unwrap();
        let original = peak(&output);

        use auris_i18n::Language;
        assert!(
            editor
                .effects(Language::Japanese)
                .iter()
                .any(|(id, name)| id == "auris.fx.gain" && name == "ゲイン & パン")
        );
        editor.add_insert(None, "auris.fx.gain").unwrap();
        editor.add_insert(None, "auris.fx.distortion").unwrap();
        let gain = editor.strip(None).unwrap().effects[0].id;
        let distortion = editor.strip(None).unwrap().effects[1].id;
        assert_eq!(
            editor
                .insert_parameters(None, gain, Language::Japanese)
                .unwrap()
                .0,
            "ゲイン & パン"
        );
        let (name, parameters) = editor
            .insert_parameters(None, gain, Language::English)
            .unwrap();
        assert_eq!(name, "Gain & Pan");
        let param = parameters
            .iter()
            .find(|(descriptor, _)| descriptor.key.as_ref() == "gain_db")
            .unwrap()
            .0
            .id;
        let target = ParamTarget::Effect {
            track: None,
            slot: gain,
            param,
        };
        let wrong_owner = ParamTarget::Effect {
            track: Some(editor.track()),
            slot: gain,
            param,
        };
        assert!(editor.set_parameter(wrong_owner, -6.0).is_err());
        editor.set_parameter(target, -4.0).unwrap();
        editor.set_parameter(target, -12.0).unwrap();
        editor.undo();
        assert_eq!(
            editor.strip(None).unwrap().effects[0].state.params["gain_db"],
            -4.0
        );
        editor.redo();
        editor.reorder_insert(None, gain, 1).unwrap();
        assert_eq!(editor.strip(None).unwrap().effects[0].id, distortion);
        editor.enable_insert(None, distortion, false).unwrap();
        editor.set_parameter(ParamTarget::MasterGain, -6.0).unwrap();
        editor.export_wave(&output).unwrap();
        let ratio = f64::from(peak(&output)) / f64::from(original);
        assert!((0.11..0.14).contains(&ratio), "{ratio}");

        editor.save().unwrap();
        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let master = reopened.strip(None).unwrap();
        assert_eq!(master.gain_db, -6.0);
        assert_eq!(master.effects[0].id, distortion);
        assert!(!master.effects[0].enabled);
        assert_eq!(master.effects[1].id, gain);
        assert_eq!(master.effects[1].state.params["gain_db"], -12.0);
        assert!(
            reopened
                .strip(Some(reopened.track()))
                .unwrap()
                .effects
                .is_empty()
        );
        reopened.remove_insert(None, gain).unwrap();
        assert_eq!(reopened.strip(None).unwrap().effects.len(), 1);
    }

    #[test]
    fn editor_errors_follow_language_switches_without_editing_the_project() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        let revision = editor.session().revision();
        let track = editor.track();
        let error = |editor: &mut Editor| editor.rename_track(track, "  ").unwrap_err().to_string();
        assert_eq!(error(&mut editor), "Enter a track name");
        TEST_LANGUAGE.set(EditorLanguage::Japanese);
        let name = error(&mut editor);
        let tempo = Editor::validate_tempo(-1.).unwrap_err().to_string();
        TEST_LANGUAGE.set(EditorLanguage::English);
        assert_eq!(name, "トラック名を入力してください");
        assert_eq!(
            tempo,
            format!(
                "テンポは{}～{} BPMで指定してください",
                TempoMap::MIN_BPM,
                TempoMap::MAX_BPM
            )
        );
        assert_eq!(error(&mut editor), "Enter a track name");
        assert_eq!(editor.session().revision(), revision);
    }

    #[test]
    fn mixer_controls_change_the_render_and_undo() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let output = temp.path().join("Sketch.wav");
        editor.export_wave(&output).unwrap();
        let loud = peak(&output);

        assert!(editor.set_volume(13).is_err());
        assert!(editor.set_pan(101).is_err());
        editor.set_volume(-12).unwrap();
        editor.export_wave(&output).unwrap();
        // Twelve decibels down is a quarter of the amplitude.
        let ratio = peak(&output) as f64 / loud as f64;
        assert!((0.23..0.27).contains(&ratio), "{ratio}");

        editor.set_pan(-100).unwrap();
        editor.export_wave(&output).unwrap();
        let samples: Vec<i32> = hound::WavReader::open(&output)
            .unwrap()
            .samples::<i32>()
            .map(|s| s.unwrap())
            .collect();
        let right = samples.iter().skip(1).step_by(2).map(|s| s.abs()).max();
        assert_eq!(right, Some(0));

        editor.add_track(false).unwrap();
        editor.toggle(0, 67).unwrap();
        editor.set_solo(true).unwrap();
        editor.export_wave(&output).unwrap();
        let soloed = peak(&output);
        editor.set_solo(false).unwrap();
        editor.select(0).unwrap();
        editor.set_mute(true).unwrap();
        editor.export_wave(&output).unwrap();
        // Soloing the second track and muting the first both leave the second alone.
        assert_eq!(peak(&output), soloed);

        editor.select(1).unwrap();
        assert!(editor.add_effect("auris.fx.nothing").is_err());
        editor.add_effect("auris.fx.distortion").unwrap();
        editor.export_wave(&output).unwrap();
        assert_ne!(peak(&output), soloed);
        let snapshot = editor.snapshot();
        assert_eq!(snapshot["tracks"][0]["volume"], -12);
        assert_eq!(snapshot["tracks"][0]["pan"], -100);
        assert_eq!(snapshot["tracks"][0]["mute"], true);
        assert_eq!(snapshot["tracks"][1]["solo"], false);
        assert_eq!(snapshot["effects"][0][1], "Distortion");
        let slot = snapshot["effects"][0][0].as_str().unwrap().to_string();
        editor.set_effect_enabled(&slot, false).unwrap();
        assert_eq!(editor.snapshot()["effects"][0][2], false);
        editor.export_wave(&output).unwrap();
        assert_eq!(peak(&output), soloed);
        editor.select(0).unwrap();
        assert!(editor.remove_effect(&slot).is_err());
        editor.select(1).unwrap();
        editor.remove_effect(&slot).unwrap();
        assert!(editor.chain().is_empty());
        editor.undo();
        assert_eq!(editor.chain().len(), 1);
        for _ in 0..MAX_EFFECTS - 1 {
            editor.add_effect("auris.fx.gain").unwrap();
        }
        assert!(editor.add_effect("auris.fx.gain").is_err());
    }
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "../../auris-gpui/src/ui/effect_monitor.rs"]
mod effect_monitor;

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "../../auris-gpui/src/ui/effect_view/transfer.rs"]
pub(crate) mod transfer;

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[derive(Clone, Copy)]
pub(crate) enum Dynamics {
    Level(transfer::Transfer),
    Pattern,
    Transient,
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(crate) fn dynamics_kind(id: &str) -> Option<Dynamics> {
    use transfer::Transfer::*;
    match id {
        "auris.fx.compressor" => Some(Dynamics::Level(Compressor)),
        "auris.fx.limiter" => Some(Dynamics::Level(Limiter)),
        "auris.fx.gate" => Some(Dynamics::Level(Gate)),
        "auris.fx.trance_gate" => Some(Dynamics::Pattern),
        "auris.fx.transient" => Some(Dynamics::Transient),
        _ => None,
    }
}

#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
#[path = "../../auris-gpui/src/ui/effect_view/shaper.rs"]
pub(crate) mod shaper;
#[cfg(any(test, feature = "gpui-experiment", feature = "gpui-desktop-probe"))]
pub(crate) fn shaper_kind(id: &str) -> Option<shaper::Shaper> {
    match id {
        "auris.fx.distortion" => Some(shaper::Shaper::Distortion),
        "auris.fx.guitar_amp" => Some(shaper::Shaper::Amp),
        _ => None,
    }
}
