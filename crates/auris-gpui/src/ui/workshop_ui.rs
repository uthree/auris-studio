//! Shared Workshop presentation and actions for desktop and touch layouts.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_agent::workshop::{Command, Snapshot};
use auris_i18n::Key;
use std::time::{Duration, Instant};
const EXAMPLES: &[Key] = &[
    Key::WorkshopBriefHint,
    Key::WorkshopBriefHintGame,
    Key::WorkshopBriefHintVocal,
    Key::WorkshopBriefHintAmbient,
    Key::WorkshopBriefHintDance,
    Key::WorkshopBriefHintLoop,
];

/// Rotating examples for the empty Workshop input on desktop and Android.
pub(crate) struct BriefExamples {
    index: usize,
    since: Instant,
}

impl Default for BriefExamples {
    fn default() -> Self {
        Self::new(0, Instant::now())
    }
}

impl BriefExamples {
    pub(crate) const INTERVAL: Duration = Duration::from_secs(8);

    pub(crate) fn new(opening: u64, now: Instant) -> Self {
        Self {
            index: opening as usize % EXAMPLES.len(),
            since: now,
        }
    }

    pub(crate) fn placeholder(&self) -> Key {
        EXAMPLES[self.index]
    }

    pub(crate) fn tick(&mut self, empty: bool, now: Instant) -> bool {
        if !empty {
            self.since = now;
        } else if now.duration_since(self.since) >= Self::INTERVAL {
            self.index = (self.index + 1) % EXAMPLES.len();
            self.since = now;
            return true;
        }
        false
    }
}

use auris_session::workshop::Feedback;
use auris_session::{
    AgentPreferences,
    workshop::{Candidate, ThreadInfo},
};
use gpui::{Div, IntoElement, div, prelude::*};

use auris_session::{SongCandidate, WorkshopDraft};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Follow replies while the reader is within one short message of the end.
pub(super) fn follows_transcript(scroll: &gpui::ScrollHandle) -> bool {
    #[cfg(target_os = "android")]
    let height = scroll.max_offset().y;
    #[cfg(not(target_os = "android"))]
    let height = scroll.max_offset().height;
    near_end(f32::from(height), f32::from(scroll.offset().y))
}

fn near_end(range: f32, offset: f32) -> bool {
    range + offset < 64.0
}

pub(super) fn more_candidates_prefix(draft: &str, request: &str) -> Option<String> {
    if draft.contains(request) {
        None
    } else if draft.is_empty() {
        Some(request.to_owned())
    } else {
        Some(format!("{request}\n\n"))
    }
}

pub(super) fn memory_list<D: IntoElement, I: IntoElement>(
    preferences: &auris_session::workshop::Preferences,
    gap: gpui::Pixels,
    digest: impl FnOnce(String) -> D,
    mut item: impl FnMut(usize, String, &auris_session::workshop::Selection) -> I,
) -> Div {
    let mut list = div().flex().flex_col().gap(gap).flex_shrink_0();
    if !preferences.digest.is_empty() {
        list = list.child(digest(preferences.digest.clone()));
    }
    for (index, selection) in preferences.selections.iter().enumerate() {
        if let Some(chosen) = selection.alternatives.get(selection.chosen) {
            list = list.child(item(
                index,
                format!("{} — {}", chosen.title, chosen.description),
                selection,
            ));
        }
    }
    list
}

#[derive(Clone)]
pub(super) enum CandidateProject {
    Finished(Arc<SongCandidate>),
    Checkpoint(PathBuf),
}

impl CandidateProject {
    pub(super) fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Finished(a), Self::Finished(b)) => Arc::ptr_eq(a, b),
            (Self::Checkpoint(a), Self::Checkpoint(b)) => a == b,
            _ => false,
        }
    }

    pub(super) fn draft(&self) -> Result<WorkshopDraft, auris_session::SessionError> {
        match self {
            Self::Finished(song) => Ok(song.draft()),
            Self::Checkpoint(path) => WorkshopDraft::load(path),
        }
    }

    pub(super) fn save_as(
        &self,
        path: &Path,
    ) -> Result<auris_session::SaveReport, auris_session::SessionError> {
        match self {
            Self::Finished(song) => song.save_as(path),
            Self::Checkpoint(checkpoint) => WorkshopDraft::save_checkpoint_as(checkpoint, path),
        }
    }
}

impl CandidateProject {
    /// A running composer still owns its checkpoint. Only expose stable scores.
    pub(super) fn for_entry(
        snapshot: &Snapshot,
        entry: &Candidate,
        switching: bool,
    ) -> Option<Self> {
        if snapshot.progress.contains_key(&entry.id) || switching {
            return None;
        }
        if entry.ready {
            snapshot
                .candidates
                .get(&entry.id)
                .cloned()
                .map(CandidateProject::Finished)
        } else {
            snapshot
                .checkpoints
                .get(&entry.id)
                .cloned()
                .map(CandidateProject::Checkpoint)
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn is_current(&self, snapshot: &Snapshot, thread: &str, id: u64) -> bool {
        snapshot.document.thread_id == thread
            && snapshot
                .document
                .rounds
                .iter()
                .flat_map(|r| &r.candidates)
                .find(|entry| entry.id == id)
                .and_then(|entry| Self::for_entry(snapshot, entry, false))
                .is_some_and(|current| self.matches(&current))
    }
}

pub(super) fn attachment_label(path: &Path, reattach: bool, template: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if reattach {
        template.replace("{name}", &name)
    } else {
        name.into_owned()
    }
}

pub(super) fn attachment_row(reference: impl IntoElement, remove: impl IntoElement) -> Div {
    div()
        .flex()
        .min_w_0()
        .max_w_full()
        .child(reference)
        .child(remove)
}

/// The title and concept are copied separately, without the candidate address or badges.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CandidateField {
    Title,
    Concept,
}

impl CandidateField {
    pub(super) fn content(self, candidate: &Candidate) -> (&'static str, Key, &str) {
        match self {
            Self::Title => (
                "song-copy-title",
                Key::WorkshopCopyTitle,
                &candidate.direction.title,
            ),
            Self::Concept => (
                "song-copy-concept",
                Key::WorkshopCopyConcept,
                &candidate.direction.description,
            ),
        }
    }
}

/// Keep the director's address beside the title, with live badges before the concept.
/// Desktop supplies selectable text and hover controls, touch supplies visible actions.
pub(super) fn candidate_header(
    snapshot: &Snapshot,
    candidate: &Candidate,
    badges: Div,
    gap: gpui::Pixels,
    muted: gpui::Hsla,
    mut render: impl FnMut(CandidateField, Div) -> Div,
) -> [Div; 3] {
    let row = || div().flex().items_start().gap(gap).group("workshop-copy");
    let title = row().when_some(
        snapshot.document.candidate_label(candidate.id),
        |row, label| row.child(div().flex_shrink_0().text_color(muted).child(label)),
    );
    [
        render(CandidateField::Title, title),
        badges,
        render(CandidateField::Concept, row()),
    ]
}

/// A duration as a clock reads it: `4:05`, or `1:02:05` past the hour.
fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A short elapsed time for the tool details and production breakdown.
fn timing_duration(microseconds: u64) -> String {
    let seconds = microseconds as f64 / 1_000_000.0;
    if seconds < 10.0 {
        format!("{seconds:.1}s")
    } else {
        clock(seconds)
    }
}

/// Per-tool totals can overlap, unlike the wall-clock production breakdown.
pub(super) fn tool_elapsed(language: auris_i18n::Language, duration: u64) -> Option<String> {
    (duration > 0).then(|| {
        Key::WorkshopToolElapsed
            .get(language)
            .replace("{time}", &timing_duration(duration))
    })
}

fn timing_labels(
    timing: auris_session::workshop::ProductionTiming,
    language: auris_i18n::Language,
) -> Option<[String; 3]> {
    if timing.elapsed_us == 0 {
        return None;
    }
    Some(
        [
            (Key::WorkshopModelTime, timing.model_wait_us),
            (Key::WorkshopToolsTime, timing.tool_us),
            (Key::WorkshopHostTime, timing.other_us()),
        ]
        .map(|(key, duration)| {
            let share = duration as f64 * 100.0 / timing.elapsed_us as f64;
            key.get(language)
                .replace("{time}", &timing_duration(duration))
                .replace("{percent}", &format!("{share:.0}"))
        }),
    )
}

/// Wrap the live and saved production times in the same order on both surfaces.
pub(super) fn production_breakdown<E: IntoElement>(
    snapshot: &Snapshot,
    candidate: &Candidate,
    language: auris_i18n::Language,
    gap: gpui::Pixels,
    label: impl Fn(String) -> E,
) -> Option<Div> {
    let recorded = candidate.production.timing;
    let timing = snapshot
        .live_timings
        .get(&candidate.id)
        .map_or(recorded, |live| live.breakdown(recorded, Instant::now()));
    let parts = timing_labels(timing, language)?;
    Some(div().flex().flex_wrap().gap(gap).children(parts.map(label)))
}

/// A count short enough for a badge: `950`, `12.3k`, `312k`, `1.25M`.
fn compact(count: u64) -> String {
    let count_f = count as f64;
    match count {
        // Each bound is where the next shorter form would round up into the following one.
        0..1_000 => count.to_string(),
        1_000..99_950 => format!("{:.1}k", count_f / 1e3),
        99_950..999_500 => format!("{:.0}k", count_f / 1e3),
        _ => format!("{:.2}M", count_f / 1e6),
    }
}

/// A count with every digit, grouped in thousands: `1,234,567`.
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(super) fn tool_counts(template: &str, usage: &auris_session::workshop::ToolUsage) -> String {
    template
        .replace("{total}", &usage.total.to_string())
        .replace("{succeeded}", &usage.succeeded.to_string())
        .replace("{failed}", &usage.failed.to_string())
        .replace("{running}", &usage.running().to_string())
        .replace("{interrupted}", &usage.interrupted.to_string())
}

pub(super) fn tool_summary<'a>(
    candidate: &Candidate,
    t: impl Fn(Key) -> &'a str,
) -> (auris_session::workshop::ToolUsage, String) {
    let mut total = auris_session::workshop::ToolUsage::default();
    for usage in candidate.tools.values() {
        total.total += usage.total;
        total.succeeded += usage.succeeded;
        total.failed += usage.failed;
        total.interrupted += usage.interrupted;
    }
    let mut label = t(Key::AgentToolGroup).replace("{count}", &total.total.to_string());
    for (count, key) in [
        (total.running(), Key::AgentToolGroupRunning),
        (total.failed, Key::AgentToolGroupFailed),
    ] {
        if count > 0 {
            label.push_str(" · ");
            label.push_str(&t(key).replace("{count}", &count.to_string()));
        }
    }

    (total, label)
}

fn failure_label(language: auris_i18n::Language, reason: Option<&str>) -> String {
    let detail = match reason.map(str::trim) {
        None => Key::WorkshopCheckingFailure.get(language),
        Some("") => Key::WorkshopMissingFailure.get(language),
        Some(text) => {
            auris_i18n::messages::agent_interruption(text).map_or(text, |key| key.get(language))
        }
    };
    format!("{} · {detail}", Key::WorkshopLastFailure.get(language))
}

pub(super) fn tool_details<E: IntoElement>(
    snapshot: &Snapshot,
    language: auris_i18n::Language,
    candidate: &Candidate,
    gap: gpui::Pixels,
    summary: impl IntoElement,
    row: impl Fn(&str, &auris_session::workshop::ToolUsage, u64) -> E,
) -> Div {
    let now = std::time::Instant::now();
    let live_timing = snapshot.live_timings.get(&candidate.id);
    let mut tools_by_time: Vec<_> = candidate
        .tools
        .iter()
        .map(|(name, usage)| {
            let pending = live_timing.map_or(0, |live| live.pending_tool_us(name, now));
            (name, usage, usage.elapsed_us.saturating_add(pending))
        })
        .collect();
    // Keep a short failed validation visible above long successful renders.
    tools_by_time
        .sort_by_key(|(_, usage, duration)| (usage.failed == 0, std::cmp::Reverse(*duration)));
    div()
        .flex()
        .flex_col()
        .gap(gap)
        .child(summary)
        .children(tools_by_time.into_iter().map(|(name, usage, duration)| {
            let reason = snapshot
                .tool_failures
                .get(&candidate.id)
                .and_then(|tools| tools.get(name))
                .map(AsRef::as_ref);
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_shrink_0()
                .gap(gap)
                .child(row(name, usage, duration))
                .children((usage.failed > 0).then(|| {
                    div()
                        .min_w_0()
                        .text_sm()
                        .child(failure_label(language, reason))
                }))
        }))
}

pub(super) enum CandidateBadge {
    Selected,
    Draft,
    Time(String),
    Tokens {
        count: String,
        input: String,
        output: String,
    },
    Generating,
}

/// Both layouts show elapsed production time, independent of audio duration.
pub(super) fn candidate_badges<E: IntoElement>(
    snapshot: &Snapshot,
    candidate: &Candidate,
    draft: bool,
    gap: gpui::Pixels,
    badge: impl Fn(CandidateBadge) -> E,
) -> Div {
    let id = candidate.id;
    let mut row = div().flex().flex_wrap().gap(gap);
    if snapshot.document.selected == Some(id) {
        row = row.child(badge(CandidateBadge::Selected));
    }
    if draft {
        row = row.child(badge(CandidateBadge::Draft));
    }
    let production = candidate.production;
    let seconds = production.seconds
        + snapshot
            .running_since
            .get(&id)
            .map_or(0.0, |since| since.elapsed().as_secs_f64());
    if seconds >= 1.0 {
        row = row.child(badge(CandidateBadge::Time(clock(seconds))));
    }
    if production.tokens() > 0 {
        row = row.child(badge(CandidateBadge::Tokens {
            count: compact(production.tokens()),
            input: grouped(production.input_tokens),
            output: grouped(production.output_tokens),
        }));
    }
    if snapshot.progress.contains_key(&id) {
        row = row.child(badge(CandidateBadge::Generating));
    }
    row
}

/// Keep the five rating controls together even if the caption must wrap.
pub(super) fn rating_row<E: IntoElement>(
    feedback: Option<&Feedback>,
    caption: impl IntoElement,
    gap: gpui::Pixels,
    mut star: impl FnMut(u8, bool) -> E,
) -> Div {
    let rating = feedback.map_or(0, |f| f.rating.min(5));
    let mut stars = div().flex().items_center().gap(gap).flex_shrink_0();
    for value in 1..=5 {
        stars = stars.child(star(value, value <= rating));
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(gap)
        .child(caption)
        .child(stars)
}

pub(super) fn selection_message(
    doc: &auris_session::workshop::Document,
    candidate: &Candidate,
    template: &str,
) -> String {
    template
        .replace(
            "{label}",
            &doc.candidate_label(candidate.id).unwrap_or_default(),
        )
        .replace("{song}", &candidate.direction.title)
}

pub(super) fn impressions_key(feedback: &Feedback) -> Key {
    if feedback.comment.is_empty() {
        Key::WorkshopWriteImpressions
    } else {
        Key::WorkshopEditImpressions
    }
}

pub(super) fn visible_threads<'a>(
    threads: &'a [ThreadInfo],
    active: Option<&'a str>,
    archived: bool,
) -> impl Iterator<Item = &'a ThreadInfo> {
    threads
        .iter()
        .filter(move |t| !t.archived || archived || Some(t.id.as_str()) == active)
}

pub(super) fn thread_title(thread: &ThreadInfo, fallback: &str) -> String {
    if thread.title.is_empty() {
        fallback.to_owned()
    } else {
        thread.title.clone()
    }
}

/// New source data may replace an idle audition, never a playing or preparing one.
pub(super) fn should_refresh_audition(
    played: Option<&Arc<auris_session::prelude::AudioBuffer>>,
    latest: Option<&Arc<auris_session::prelude::AudioBuffer>>,
    playing: bool,
    preparing: bool,
) -> bool {
    !playing
        && !preparing
        && played
            .zip(latest)
            .is_some_and(|(played, latest)| !Arc::ptr_eq(played, latest))
}

/// An earlier failure is not a terminal warning while another attempt is running.
pub(super) fn recovery_summary(
    candidate: &Candidate,
    running: bool,
    caption: &str,
) -> (Option<String>, bool) {
    let limit = auris_agent::workshop::AUTO_RECOVERY_LIMIT;
    let used = candidate.recoveries;
    (
        (used > 0).then(|| format!("{caption} {used}/{limit}")),
        !running && !candidate.ready && used >= limit,
    )
}

/// Keep the opening prompt and instructions together on both screen sizes.
pub(super) fn greeting(
    gap: gpui::Pixels,
    heading: impl FnOnce(Key) -> Div,
    hint: impl FnOnce(Key) -> Div,
) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(gap)
        .child(heading(Key::WorkshopGreeting))
        .child(hint(Key::WorkshopChatHint))
}

/// Prefer a composer's own description while a candidate is running.
pub(super) fn candidate_activity<'a>(
    snapshot: &'a Snapshot,
    id: u64,
    translate: impl FnOnce(Key) -> &'a str,
) -> Option<&'a str> {
    let stage = snapshot.progress.get(&id)?;
    Some(
        snapshot
            .status_line(id)
            .unwrap_or_else(|| translate(stage_key(stage))),
    )
}

pub(super) fn stage_key(stage: &str) -> Key {
    match stage {
        "harmony" => Key::WorkshopHarmonyProgress,
        "melody" => Key::WorkshopMelodyProgress,
        "compose" => Key::WorkshopComposing,
        "sing" => Key::WorkshopSinging,
        "render" => Key::WorkshopRendering,
        "render_wait" => Key::WorkshopQueued,
        "stopping" => Key::WorkshopStopping,
        "planning" => Key::WorkshopPlanning,
        "recovering" => Key::WorkshopRecovering,
        _ => Key::WorkshopArrangeProgress,
    }
}

/// Both frontends keep actions in the same order, including unavailable ones.
pub(super) fn candidate_actions(
    gap: gpui::Pixels,
    select: impl IntoElement,
    open: impl IntoElement,
    retry: impl IntoElement,
    save: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(gap)
        .child(select)
        .child(open)
        .child(retry)
        .child(save)
}

pub(super) struct CandidateControls {
    pub(super) select: bool,
    pub(super) open: bool,
    pub(super) retry: bool,
    pub(super) save: bool,
}

#[derive(Clone, Copy)]
pub(super) struct CandidateAction {
    id: u64,
    running: bool,
    ready: bool,
    pub(super) enabled: bool,
}
impl CandidateAction {
    pub(super) fn new(snapshot: &Snapshot, candidate: &Candidate) -> Self {
        let running = snapshot.progress.contains_key(&candidate.id);
        Self {
            id: candidate.id,
            running,
            ready: candidate.ready,
            enabled: running || (!snapshot.planning && snapshot.progress.len() < 3),
        }
    }
    pub(super) fn controls(
        self,
        switching: bool,
        loaded: bool,
        has_project: bool,
        editor_busy: bool,
    ) -> CandidateControls {
        let save = has_project && !self.running && !switching;
        CandidateControls {
            select: self.ready && loaded && !self.running && !switching,
            open: save && !editor_busy,
            retry: self.enabled && !switching,
            save,
        }
    }

    pub(super) fn key(self) -> Key {
        if self.running {
            Key::WorkshopCancel
        } else if self.ready {
            Key::WorkshopRetry
        } else {
            Key::WorkshopRecover
        }
    }
    pub(super) fn command(self, prefs: AgentPreferences) -> Command {
        if self.running {
            Command::Stop(Some(self.id))
        } else if self.ready {
            Command::Retry(self.id, Box::new(prefs))
        } else {
            Command::Recover(self.id, Box::new(prefs))
        }
    }
}

/// Show captured songs beside the message that supplied them.
pub(super) fn message_inputs(
    doc: &auris_session::workshop::Document,
    message: usize,
    language: auris_i18n::Language,
) -> impl Iterator<Item = (u64, String)> + '_ {
    doc.inputs
        .iter()
        .filter(move |input| input.message == message)
        .map(move |input| (input.id, input_label(input, language)))
}

/// Describe the saved copy without exposing paths, lyrics or missing file names.
pub(super) fn input_label(
    input: &auris_session::workshop::InputProject,
    language: auris_i18n::Language,
) -> String {
    let mut label = Key::WorkshopInputProject
        .get(language)
        .replace("{title}", &input.title);
    if !input.missing.is_empty() {
        label.push_str(" · ");
        label.push_str(
            &Key::WorkshopMissingInputAssets
                .get(language)
                .replace("{count}", &input.missing.len().to_string()),
        );
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workshop_input_labels_show_only_the_matching_song_and_missing_count() {
        use auris_i18n::Language;
        use auris_session::workshop::{Document, InputProject};
        let mut doc = Document::default();
        doc.inputs.push(InputProject {
            id: 12,
            title: "Moon".into(),
            origin: "private/song.auris".into(),
            message: 4,
            outline: "private lyrics".into(),
            missing: vec!["private.wav".into(), "strings.sf2".into()],
        });
        for language in [Language::English, Language::Japanese] {
            assert_eq!(message_inputs(&doc, 3, language).count(), 0);
            let rows = message_inputs(&doc, 4, language).collect::<Vec<_>>();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].0, 12);
            let label = &rows[0].1;
            assert_eq!(label, &input_label(&doc.inputs[0], language));
            assert!(label.contains("Moon") && label.contains('2'));
            assert!(
                !label.contains("private") && !label.contains("strings") && !label.contains('{')
            );
        }
        doc.inputs[0].missing.clear();
        assert_eq!(
            input_label(&doc.inputs[0], Language::English),
            "Song to draw from: Moon"
        );
    }
    #[test]
    fn failure_labels_distinguish_lookup_missing_and_localized_reasons() {
        use auris_i18n::Language;
        for lang in [Language::English, Language::Japanese] {
            assert!(failure_label(lang, None).ends_with(Key::WorkshopCheckingFailure.get(lang)));
            assert!(
                failure_label(lang, Some("  ")).ends_with(Key::WorkshopMissingFailure.get(lang))
            );
            assert!(
                failure_label(lang, Some("The agent disconnected"))
                    .ends_with(Key::AgentWorkerDisconnected.get(lang))
            );
            let detail = "Invalid input\noperation.entry.key is required";
            assert!(failure_label(lang, Some(detail)).ends_with(detail));
        }
    }

    #[test]
    fn workshop_follow_respects_reading_older_replies() {
        assert!(near_end(0., 0.));
        assert!(near_end(800., -800.));
        assert!(near_end(800., -737.));
        assert!(!near_end(800., -736.));
        assert!(!near_end(800., 0.));
    }

    #[test]
    fn timing_labels_skip_missing_measurements_and_separate_call_totals() {
        use auris_i18n::Language;
        use auris_session::workshop::ProductionTiming;
        for lang in [Language::Japanese, Language::English] {
            assert!(timing_labels(ProductionTiming::default(), lang).is_none());
            assert!(tool_elapsed(lang, 0).is_none());
            let parts = timing_labels(
                ProductionTiming {
                    elapsed_us: 80_000_000,
                    model_wait_us: 60_000_000,
                    tool_us: 16_000_000,
                },
                lang,
            )
            .unwrap();
            for (part, (time, share)) in
                parts
                    .iter()
                    .zip([("1:00", "75%"), ("0:16", "20%"), ("4.0s", "5%")])
            {
                assert!(
                    part.contains(time) && part.contains(share) && !part.contains('{'),
                    "{part}"
                );
            }
            assert!(tool_elapsed(lang, 23_000_000).unwrap().contains("0:23"));
        }
    }

    #[test]
    fn production_figures_read_as_a_clock_and_a_short_count() {
        assert_eq!(clock(0.4), "0:00");
        assert_eq!(clock(125.9), "2:05");
        assert_eq!(clock(3_725.0), "1:02:05");
        assert_eq!(compact(950), "950");
        assert_eq!(compact(12_345), "12.3k");
        assert_eq!(compact(99_960), "100k");
        assert_eq!(compact(312_400), "312k");
        assert_eq!(compact(999_600), "1.00M");
        assert_eq!(compact(1_254_000), "1.25M");
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(100_000), "100,000");
    }

    #[test]
    fn workshop_card_controls_distinguish_checkpoints_and_running_jobs() {
        let action = CandidateAction {
            id: 1,
            running: false,
            ready: true,
            enabled: true,
        };
        let idle = action.controls(false, true, true, false);
        assert!(idle.select && idle.open && idle.retry && idle.save);
        let busy = action.controls(false, true, true, true);
        assert!(!busy.open && busy.save);
        let checkpoint = CandidateAction {
            ready: false,
            ..action
        }
        .controls(false, false, true, false);
        assert!(!checkpoint.select && checkpoint.open && checkpoint.save && checkpoint.retry);
        let running = CandidateAction {
            running: true,
            ..action
        }
        .controls(false, true, true, false);
        assert!(!running.select && !running.open && !running.save && running.retry);
        let switching = action.controls(true, true, true, false);
        assert!(!switching.select && !switching.open && !switching.retry && !switching.save);
    }

    #[test]
    fn workshop_action_preserves_candidate_and_recovery_mode() {
        for (running, ready) in [(true, false), (true, true), (false, false), (false, true)] {
            let action = CandidateAction {
                id: 73,
                running,
                ready,
                enabled: true,
            };
            match (running, ready, action.command(Default::default())) {
                (true, _, Command::Stop(Some(73))) => {
                    assert!(matches!(action.key(), Key::WorkshopCancel))
                }
                (false, true, Command::Retry(73, _)) => {
                    assert!(matches!(action.key(), Key::WorkshopRetry))
                }
                (false, false, Command::Recover(73, _)) => {
                    assert!(matches!(action.key(), Key::WorkshopRecover))
                }
                _ => panic!("wrong action for candidate"),
            }
        }
    }
}
