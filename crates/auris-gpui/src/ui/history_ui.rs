//! Version selection, cached comparisons and history rows shared by both frontends.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::diff::{Bars, Counts, Presence, ProjectDiff, TimelineMap, TrackChange};
use auris_session::prelude::{CC_MODULATION, Edit, Session};
use auris_session::versions::{Author, Reason, Summary, Version};
use gpui::{Div, Hsla, div, prelude::*};
use std::path::PathBuf;

/// Report which version is playing and whether any files are silent.
pub(crate) fn hearing_status(language: Language, reference: &str, missing: usize) -> String {
    let key = if missing == 0 {
        Key::HistoryHearing
    } else {
        Key::HistoryHearingMissing
    };
    key.get(language)
        .replace("{n}", &missing.to_string())
        .replace("{version}", reference)
}

/// What the panel remembers between frames.
#[derive(Default)]
pub(crate) struct HistoryPanel {
    /// The versions as last read, newest first.
    pub(crate) versions: Vec<Version>,
    /// The folder and the session's version count the list was read at.
    read_at: Option<(Option<PathBuf>, u64)>,
    /// Why the list could not be read, when it could not.
    pub(crate) error: Option<String>,
    /// The version whose changes are shown, by id.
    pub(crate) selected: Option<u64>,
    /// The comparison of the selected version with the song, and the document revision it was
    /// made at; a newer edit makes it stale.
    pub(crate) comparison: Option<Comparison>,
}

pub(crate) struct Comparison {
    pub(crate) version: u64,
    revision: u64,
    pub(crate) outcome: Result<ProjectDiff, String>,
}

impl HistoryPanel {
    /// Forgets the selection and the comparison, as when another project is shown.
    fn clear_selection(&mut self) {
        self.selected = None;
        self.comparison = None;
    }
}

impl HistoryPanel {
    /// Reads the version list again if the session has kept a version since, or the project
    /// is somewhere else.
    pub(crate) fn refresh_history(&mut self, session: &Session) {
        let at = (
            session.project_folder().map(std::path::Path::to_path_buf),
            session.versions_generation(),
        );
        if self.read_at.as_ref() == Some(&at) {
            return;
        }
        // Another project's versions share their ids with this one's. The first read has
        // nothing to compare with, and a version named before the panel was ever drawn stays
        // chosen.
        if self
            .read_at
            .as_ref()
            .is_some_and(|(folder, _)| *folder != at.0)
        {
            self.clear_selection();
        }
        match session.versions() {
            Ok(mut versions) => {
                versions.reverse();
                self.versions = versions;
                self.error = None;
            }
            // A song never saved has no folder to keep versions in: an empty list, not a fault.
            Err(auris_session::SessionError::NoPath) => {
                self.versions.clear();
                self.error = None;
            }
            Err(error) => {
                self.versions.clear();
                self.error = Some(error.to_string());
            }
        }
        if self
            .selected
            .is_some_and(|id| !self.versions.iter().any(|v| v.id == id))
        {
            self.clear_selection();
        }
        self.read_at = Some(at);
    }

    /// Compares the selected version with the song, unless the comparison is already current.
    pub(crate) fn refresh_comparison(&mut self, session: &Session) {
        let Some(id) = self.selected else {
            return;
        };
        let revision = session.revision();
        if self
            .comparison
            .as_ref()
            .is_some_and(|c| c.version == id && c.revision == revision)
        {
            return;
        }
        let Some(version) = self.versions.iter().find(|v| v.id == id) else {
            return;
        };
        let outcome = session
            .compare_versions(&version.reference(), None)
            .map_err(|error| error.to_string());
        self.comparison = Some(Comparison {
            version: id,
            revision,
            outcome,
        });
    }

    /// Shows or hides the changes since one version.
    pub(crate) fn select_version(&mut self, id: u64) {
        if self.selected == Some(id) {
            self.clear_selection();
        } else {
            self.selected = Some(id);
            self.comparison = None;
        }
    }

    /// Keep the current document and reveal it after the generation advances.
    pub(crate) fn name_version(
        &mut self,
        session: &Session,
        name: &str,
    ) -> Result<(), auris_session::SessionError> {
        let version = session.name_version(name.trim())?;
        self.selected = Some(version.id);
        self.comparison = None;
        Ok(())
    }
}

impl Comparison {
    pub(crate) fn lines(&self, language: Language) -> Vec<String> {
        match &self.outcome {
            Ok(diff) if diff.is_empty() => vec![Key::HistoryIdentical.get(language).to_owned()],
            Ok(diff) => change_lines(diff, language),
            Err(error) => vec![
                Key::HistoryUnreadable
                    .get(language)
                    .replace("{error}", error),
            ],
        }
    }
}
/// What an undo step is called.
pub fn edit_key(edit: Edit) -> Key {
    match edit {
        Edit::ExternalChanges => Key::EditExternalChanges,
        Edit::RestoreBranch => Key::EditRestoreBranch,
        Edit::ApplyDrumMap => Key::EditApplyDrumMap,
        Edit::SetDrumAssignment => Key::EditSetDrumAssignment,
        Edit::ToggleLoop => Key::EditToggleLoop,
        Edit::SetLoopRegion => Key::EditSetLoopRegion,
        Edit::SetPunchRegion => Key::EditSetPunchRegion,
        Edit::ChangeTempo(_) => Key::EditChangeTempo,
        Edit::SetTempoPoint => Key::EditSetTempoPoint,
        Edit::SetStyle => Key::EditSetStyle,
        Edit::SetTuning => Key::EditSetTuning,
        Edit::RemoveTempoPoint => Key::EditRemoveTempoPoint,
        Edit::SetTempoRamp => Key::EditSetTempoRamp,
        Edit::ChangeSignature(_) => Key::EditChangeSignature,
        Edit::SetSignaturePoint => Key::EditSetSignaturePoint,
        Edit::RemoveSignaturePoint => Key::EditRemoveSignaturePoint,
        Edit::AddInstrumentTrack => Key::EditAddInstrumentTrack,
        Edit::AddDrumTrack => Key::EditAddDrumTrack,
        Edit::AddSingerTrack => Key::EditAddSingerTrack,
        Edit::AddAudioTrack => Key::EditAddAudioTrack,
        Edit::AddBusTrack => Key::EditAddBusTrack,
        Edit::DeleteTrack => Key::EditDeleteTrack,
        Edit::DuplicateTrack => Key::EditDuplicateTrack,
        Edit::PlaceExcerpt => Key::EditPlaceExcerpt,
        Edit::AddLayerTrack => Key::EditAddLayerTrack,
        Edit::SetLayerShape => Key::EditSetLayerShape,
        Edit::DetachLayer => Key::EditDetachLayer,
        Edit::ConvertTrackToAudio => Key::EditConvertTrackToAudio,
        Edit::MoveTrack => Key::EditMoveTrack,
        Edit::MoveMixerNodes => Key::EditMoveMixerNodes,
        Edit::ArrangeMixerNodes => Key::EditArrangeMixerNodes,
        Edit::RenameTrack => Key::EditRenameTrack,
        Edit::SetTrackColor => Key::EditSetTrackColor,
        Edit::SetTrackColors => Key::EditSetTrackColors,
        Edit::SetTrackHeight => Key::EditSetTrackHeight,
        Edit::MuteTrack => Key::EditMuteTrack,
        Edit::SoloTrack => Key::EditSoloTrack,
        Edit::SetTrackOutput => Key::EditSetTrackOutput,
        Edit::SetOutputTap => Key::EditSetOutputTap,
        Edit::ChangeInstrument => Key::EditChangeInstrument,
        Edit::RelinkPlugins => Key::EditRelinkPlugins,
        Edit::Accompany => Key::EditAccompany,
        Edit::AddClip => Key::EditAddClip,
        Edit::DeleteClip => Key::EditDeleteClip,
        Edit::CutClips => Key::EditCutClips,
        Edit::PasteClips => Key::EditPasteClips,
        Edit::DuplicateClip => Key::EditDuplicateClip,
        Edit::SplitClip => Key::EditSplitClip,
        Edit::JoinClips => Key::EditJoinClips,
        Edit::RenameClip => Key::EditRenameClip,
        Edit::MuteClip => Key::EditMuteClip,
        Edit::MoveClip => Key::EditMoveClip,
        Edit::ResizeClip => Key::EditResizeClip,
        Edit::InsertClipTime => Key::EditInsertClipTime,
        Edit::DeleteClipTime => Key::EditDeleteClipTime,
        Edit::LoopClip => Key::EditLoopClip,
        Edit::SetClipGain => Key::EditSetClipGain,
        Edit::SetClipFade => Key::EditSetClipFade,
        Edit::Crossfade => Key::EditCrossfade,
        Edit::SetClipTempo => Key::EditSetClipTempo,
        Edit::AddNote => Key::EditAddNote,
        Edit::DeleteNotes => Key::EditDeleteNotes,
        Edit::CutNotes => Key::EditCutNotes,
        Edit::PasteNotes => Key::EditPasteNotes,
        Edit::DuplicateNotes => Key::EditDuplicateNotes,
        Edit::TransposeNotes => Key::EditTransposeNotes,
        Edit::SetNoteVelocity => Key::EditSetNoteVelocity,
        Edit::EditEvent => Key::EditEditEvent,
        Edit::MoveNotes => Key::EditMoveNotes,
        Edit::ResizeNote => Key::EditResizeNote,
        Edit::QuantizeNotes => Key::EditQuantizeNotes,
        Edit::SetLyric => Key::EditSetLyric,
        Edit::WriteLyrics => Key::EditWriteLyrics,
        Edit::SetPhonemes => Key::EditSetPhonemes,
        Edit::SetPhonemeDuration(..) => Key::EditPhonemeDuration,
        Edit::ResetPhonemeTiming => Key::EditResetPhonemeTiming,
        Edit::SetScoop(..) => Key::EditScoop,
        Edit::SetFall(..) => Key::EditFall,
        Edit::SetVibrato(..) => Key::EditVibrato,
        Edit::ResetOrnaments => Key::EditResetOrnaments,
        Edit::SetFrameHop => Key::EditSetFrameHop,
        Edit::SetSingerVoice => Key::EditSetSingerVoice,
        Edit::SetSingerSpeaker => Key::EditSetSingerSpeaker,
        Edit::Sing => Key::EditSing,
        Edit::LintFix => Key::EditLintFix,
        Edit::LintSuppression => Key::EditLintSuppression,
        Edit::AddEffect => Key::EditAddEffect,
        Edit::RemoveEffect => Key::EditRemoveEffect,
        Edit::BypassEffect => Key::EditBypassEffect,
        Edit::ReorderEffects => Key::EditReorderEffects,
        Edit::SetEffectSidechain => Key::EditSetEffectSidechain,
        Edit::AdjustParameter(_) => Key::EditAdjustParameter,
        Edit::WriteAutomation(_) => Key::EditWriteAutomation,
        Edit::EraseAutomation => Key::EditEraseAutomation,
        Edit::WriteBend(_) => Key::EditWriteBend,
        Edit::EraseBend => Key::EditEraseBend,
        Edit::WriteTension(_) => Key::EditWriteTension,
        Edit::EraseTension => Key::EditEraseTension,
        // The wheel is named, because everybody knows what it is; any other controller is named by
        // its kind, because "the modulation" over a pedal movement would be a menu that lies.
        Edit::WriteController(number, _) if number == CC_MODULATION => Key::EditWriteModulation,
        Edit::EraseController(number) if number == CC_MODULATION => Key::EditEraseModulation,
        Edit::WriteController(..) => Key::EditWriteController,
        Edit::EraseController(_) => Key::EditEraseController,
        Edit::ClearAutomation => Key::EditClearAutomation,
        Edit::ImportAudio => Key::EditImportAudio,
        Edit::RecordTake => Key::EditRecordTake,
        Edit::ImportSoundFont => Key::EditImportSoundFont,
        Edit::LoadSample => Key::EditLoadSample,
        Edit::EditSampleMap => Key::EditSampleMap,
        Edit::ChoosePreset | Edit::ApplySoundPreset => Key::EditChoosePreset,
        Edit::SetPluginState => Key::EditSetPluginState,
        Edit::SetKey => Key::EditSetKey,
        Edit::SetChord => Key::EditSetChord,
        Edit::MoveChord => Key::EditMoveChord,
        Edit::ClearHarmony => Key::EditClearHarmony,
        Edit::SetSection => Key::EditSetSection,
        Edit::MoveSection => Key::EditMoveSection,
        Edit::SetLyricLine => Key::EditSetLyricLine,
        Edit::MoveLyricLine => Key::EditMoveLyricLine,
        Edit::SetComment => Key::EditSetComment,
        Edit::MoveComment => Key::EditMoveComment,
        Edit::SetGlissando => Key::EditSetGlissando,
        Edit::BakeGlissando => Key::EditBakeGlissando,
        Edit::SetDynamics => Key::EditSetDynamics,
        Edit::StampProgression => Key::EditStampProgression,
        Edit::ComposeCue => Key::EditComposeCue,
        Edit::GenerateClip => Key::EditGenerateClip,
        Edit::FreezeClip => Key::EditFreezeClip,
        Edit::SetClipTransforms(_) => Key::EditSetClipTransforms,
        Edit::FreezeClipTransforms => Key::EditFreezeClipTransforms,
        Edit::Compose => Key::EditCompose,
        Edit::BalanceLevels => Key::EditBalanceLevels,
    }
}

/// How long ago `at`, in milliseconds since the Unix epoch, was: "now", or minutes, hours or
/// days.
pub(crate) fn relative_time(at: u64, language: auris_i18n::Language) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let minutes = ((now.saturating_sub(u128::from(at))) / 60_000) as u64;
    if minutes < 1 {
        Key::AgentConversationNow.get(language).into()
    } else if minutes < 60 {
        Key::AgentConversationMinutes
            .get(language)
            .replace("{n}", &minutes.to_string())
    } else if minutes < 1440 {
        Key::AgentConversationHours
            .get(language)
            .replace("{n}", &(minutes / 60).to_string())
    } else {
        Key::AgentConversationDays
            .get(language)
            .replace("{n}", &(minutes / 1440).to_string())
    }
}

/// Title, relative time, authorship and edit summary for one version.
pub(crate) fn version_content(
    version: &Version,
    language: Language,
    muted: Hsla,
    faint: Hsla,
) -> Div {
    let title = version_title(version, language);
    let when = relative_time(version.time.saturating_mul(1000), language);
    let detail = [
        Some(author_label(&version.author, language).to_owned()),
        summary_line(&version.summary, language),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let note = version.note.clone();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .min_w_0()
                .child(div().flex_1().min_w_0().truncate().child(title))
                .child(div().flex_shrink_0().text_color(muted).child(when)),
        )
        .child(div().truncate().text_color(muted).child(detail))
        .when_some(note, |this, note| {
            this.child(
                div()
                    .truncate()
                    .text_color(faint)
                    .child(format!("“{note}”")),
            )
        })
}

/// What a version is called in the list: its name, or why it was kept.
fn version_title(version: &Version, language: Language) -> String {
    if let Some(name) = &version.name {
        return name.clone();
    }
    match version.reason {
        Reason::Save => Key::HistoryReasonSave,
        Reason::Baseline => Key::HistoryReasonBaseline,
        Reason::BeforeAgent => Key::HistoryReasonBeforeAgent,
        Reason::Agent => Key::HistoryReasonAgent,
        Reason::Named => Key::HistoryReasonNamed,
    }
    .get(language)
    .to_owned()
}

/// Who made a version's change.
fn author_label(author: &Author, language: Language) -> &'static str {
    match author {
        Author::Person => Key::HistoryAuthorPerson,
        Author::Agent => Key::HistoryAuthorAgent,
        Author::Tool => Key::HistoryAuthorTool,
    }
    .get(language)
}

/// A row for the edits an Undo walked back from.
pub(crate) fn branch_label(
    steps: usize,
    last_edit: &str,
    agent: bool,
    language: Language,
) -> String {
    let key = if agent {
        Key::HistoryUndoneAgent
    } else {
        Key::HistoryUndoneSteps
    };
    key.get(language)
        .replace("{n}", &steps.to_string())
        .replace("{edit}", last_edit)
}

/// `+2 −1 ~3`, leaving out what is zero; `None` when everything is.
fn counts(counts: &Counts) -> Option<String> {
    let parts: Vec<String> = [
        (counts.added, '+'),
        (counts.removed, '−'),
        (counts.changed, '~'),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, sign)| format!("{sign}{count}"))
    .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// How much a version changed from the one before it, in one line.
fn summary_line(summary: &Summary, language: Language) -> Option<String> {
    let mut parts: Vec<String> = [
        (Key::HistoryTracks, &summary.tracks),
        (Key::HistoryClips, &summary.clips),
        (Key::HistoryNotes, &summary.notes),
    ]
    .into_iter()
    .filter_map(|(key, value)| {
        counts(value).map(|counts| format!("{} {counts}", key.get(language)))
    })
    .collect();
    if summary.timeline > 0 {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryTimeline.get(language),
            summary.timeline
        ));
    }
    if summary.automation > 0 {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryAutomation.get(language),
            summary.automation
        ));
    }
    if !summary.settings.is_empty() {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryOther.get(language),
            summary.settings.len()
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `bars 5–8`, or `bar 5`.
pub(crate) fn bars(bars: Bars, language: Language) -> String {
    if bars.first == bars.last {
        Key::HistoryBar
            .get(language)
            .replace("{bar}", &bars.first.to_string())
    } else {
        Key::HistoryBars
            .get(language)
            .replace("{first}", &bars.first.to_string())
            .replace("{last}", &bars.last.to_string())
    }
}

fn presence(change: Presence, language: Language) -> &'static str {
    match change {
        Presence::Added => Key::HistoryAdded,
        Presence::Removed => Key::HistoryRemoved,
        Presence::Changed => Key::HistoryChanged,
    }
    .get(language)
}

fn timeline_map(map: TimelineMap, language: Language) -> &'static str {
    match map {
        TimelineMap::Tempo => Key::HistoryTempo,
        TimelineMap::Signature => Key::HistorySignature,
        TimelineMap::Key => Key::HistoryKey,
        TimelineMap::Chord => Key::HistoryChords,
        TimelineMap::Section => Key::HistorySections,
        TimelineMap::Lyric => Key::HistoryLyrics,
    }
    .get(language)
}

/// One line for a track: what happened to it and, for an edit, to its clips and notes.
fn track_line(track: &TrackChange, language: Language) -> String {
    let mut parts = vec![presence(track.change, language).to_owned()];
    if track.change == Presence::Changed {
        if let Some(from) = &track.renamed_from {
            parts.push(
                Key::HistoryRenamedFrom
                    .get(language)
                    .replace("{name}", from),
            );
        }
        if track.position.is_some() {
            parts.push(Key::HistoryMoved.get(language).to_owned());
        }
        let mut clips = Counts::default();
        let mut notes = Counts::default();
        let mut span: Option<Bars> = None;
        for clip in &track.clips {
            match clip.change {
                Presence::Added => clips.added += 1,
                Presence::Removed => clips.removed += 1,
                Presence::Changed => clips.changed += 1,
            }
            if let Some(changed) = clip.notes {
                notes.added += changed.added;
                notes.removed += changed.removed;
                notes.changed += changed.changed;
            }
            if let Some(bars) = clip.bars {
                span = Some(match span {
                    Some(span) => Bars {
                        first: span.first.min(bars.first),
                        last: span.last.max(bars.last),
                    },
                    None => bars,
                });
            }
        }
        if let Some(clips) = counts(&clips) {
            parts.push(format!("{} {clips}", Key::HistoryClips.get(language)));
        }
        if let Some(notes) = counts(&notes) {
            parts.push(format!("{} {notes}", Key::HistoryNotes.get(language)));
        }
        if let Some(span) = span {
            parts.push(bars(span, language));
        }
        if !track.fields.is_empty() || track.kind.is_some() {
            parts.push(Key::HistorySettings.get(language).to_owned());
        }
    }
    format!("{}: {}", track.name, parts.join(", "))
}

/// The changes since a version, one line each: tracks first, then the song's maps, then the
/// rest.
pub(crate) fn change_lines(diff: &ProjectDiff, language: Language) -> Vec<String> {
    let mut lines: Vec<String> = diff
        .tracks
        .iter()
        .map(|track| track_line(track, language))
        .collect();
    for change in &diff.timeline {
        lines.push(format!(
            "{}: {}, {}",
            timeline_map(change.map, language),
            Key::HistoryChanged.get(language),
            bars(change.bars, language)
        ));
    }
    if !diff.automation.is_empty() {
        lines.push(format!(
            "{}: {} ~{}",
            Key::HistoryAutomation.get(language),
            Key::HistoryLanes.get(language),
            diff.automation.len()
        ));
    }
    if !diff.settings.is_empty() {
        lines.push(format!(
            "{}: {}",
            Key::HistoryOther.get(language),
            diff.settings.join(", ")
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_leave_out_what_did_not_happen() {
        let c = |added, removed, changed| Counts {
            added,
            removed,
            changed,
        };
        assert_eq!(counts(&c(0, 0, 0)), None);
        assert_eq!(counts(&c(2, 0, 3)).as_deref(), Some("+2 ~3"));
        assert_eq!(counts(&c(0, 1, 0)).as_deref(), Some("−1"));
    }

    #[test]
    fn a_summary_names_only_what_changed() {
        let summary = Summary {
            notes: Counts {
                added: 12,
                removed: 4,
                changed: 0,
            },
            timeline: 1,
            ..Summary::default()
        };
        assert_eq!(
            summary_line(&summary, Language::English).as_deref(),
            Some("Notes +12 −4 · Timeline ~1")
        );
        assert_eq!(summary_line(&Summary::default(), Language::English), None);
    }

    #[test]
    fn a_single_bar_is_not_a_range() {
        assert_eq!(bars(Bars { first: 5, last: 5 }, Language::English), "bar 5");
        assert_eq!(
            bars(Bars { first: 5, last: 8 }, Language::English),
            "bars 5–8"
        );
    }

    #[test]
    fn the_changes_since_a_version_read_in_the_songs_terms() {
        use auris_session::prelude::{Project, TempoMap};
        let mut before = Project::default();
        let piano = before.add_bus_track("Piano");
        let mut after = before.clone();
        after.add_bus_track("Strings");
        after.track_mut(piano).unwrap().name = "Keys".into();
        after.tempo_map = TempoMap::constant(90.0);
        let lines = change_lines(
            &auris_session::diff::diff_projects(&before, &after),
            Language::English,
        );
        assert!(
            lines.contains(&"Keys: changed, renamed from Piano".to_owned()),
            "{lines:?}"
        );
        assert!(lines.contains(&"Strings: added".to_owned()), "{lines:?}");
        assert!(
            lines.iter().any(|line| line.starts_with("Tempo: changed")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_version_without_a_name_is_called_by_why_it_was_kept() {
        let mut version: Version = serde_json::from_value(serde_json::json!({
            "id": 3, "time": 0, "author": {"kind": "agent"}, "reason": "agent",
            "summary": {"tracks": {"added": 0, "removed": 0, "changed": 0},
                        "clips": {"added": 0, "removed": 0, "changed": 0},
                        "notes": {"added": 0, "removed": 0, "changed": 0}},
            "manifest": {"rest": "", "tracks": []}
        }))
        .unwrap();
        assert_eq!(version_title(&version, Language::English), "Agent request");
        version.name = Some("サビ案".into());
        assert_eq!(version_title(&version, Language::English), "サビ案");
    }
}
