//! Search, range fitting and finder layout shared by the desktop and Android voice surfaces.
#[cfg(target_os = "android")]
use crate::gpui;
use std::path::Path;

use auris_i18n::{Key, Language};
use auris_session::prelude::{Project, Session, TrackId, midi_name};
use auris_session::voice_ranges::{RangeFit, RangeScanReport, range_fit, range_offset};
use auris_session::voice_timbres::{
    PREVIEW_PITCH, VoiceMap, VoiceMapControl, VoicePoint, VoiceTargets,
};
use gpui::{AnyElement, IntoElement, Pixels, SharedString, div, prelude::*};

/// Prefer the selected singer and fall back only to a unique singer.
pub(crate) fn singer_target(project: &Project, selected: Option<TrackId>) -> Option<TrackId> {
    if let Some(id) = selected
        && project.track(id).is_some_and(|t| t.kind.is_singer())
    {
        return Some(id);
    }
    let mut singers = project.tracks.iter().filter(|t| t.kind.is_singer());
    let only = singers.next()?.id;
    singers.next().is_none().then_some(only)
}

/// Keep catalog discovery distinct from a scan with a known speaker count.
pub(crate) fn scan_summary(lang: Language, done: usize, total: usize) -> String {
    if total == 0 {
        Key::VoiceMapListing.get(lang).to_owned()
    } else {
        format!("{} {done}/{total}", Key::AnalysisRunning.get(lang))
    }
}

/// Include skipped speakers even when the remaining voices form a usable map.
pub(crate) fn map_summary(lang: Language, map: &VoiceMap) -> String {
    let mut parts = vec![format!(
        "{}: {}",
        Key::VoiceMapVoices.get(lang),
        map.points().len()
    )];
    if !map.failures().is_empty() {
        parts.push(format!(
            "{}: {}",
            Key::TimbreMapSkipped.get(lang),
            map.failures().len()
        ));
    }
    if map.limited() {
        parts.push(Key::VoiceMapLimited.get(lang).to_owned());
    }
    parts.join(" · ")
}

/// Identify a failed speaker separately from a bank that could not be opened.
pub(crate) fn failure_line(failure: &auris_session::voice_timbres::VoiceMapFailure) -> String {
    match &failure.speaker {
        Some(speaker) => format!("{} / {speaker}: {}", failure.voice, failure.reason),
        None => format!("{}: {}", failure.voice, failure.reason),
    }
}

#[test]
fn failure_details_identify_the_failed_speaker_or_the_whole_bank() {
    let mut failure = auris_session::voice_timbres::VoiceMapFailure {
        voice: "Bank".into(),
        speaker: Some("Style".into()),
        reason: "silent".into(),
    };
    assert_eq!(failure_line(&failure), "Bank / Style: silent");
    failure.speaker = None;
    assert_eq!(failure_line(&failure), "Bank: silent");
}

#[test]
fn scan_summary_waits_for_the_speaker_count() {
    for lang in [Language::English, Language::Japanese] {
        assert_eq!(scan_summary(lang, 0, 0), Key::VoiceMapListing.get(lang));
        assert_eq!(
            scan_summary(lang, 2, 7),
            format!("{} 2/7", Key::AnalysisRunning.get(lang))
        );
    }
}

/// Highlight the best five matches only when a timbre or range filter ranks the list.
pub(crate) fn highlighted_voices(
    rows: &[(usize, Option<f64>)],
    ranked: bool,
) -> impl Iterator<Item = usize> + '_ {
    rows.iter()
        .take(if ranked { 5 } else { 0 })
        .map(|row| row.0)
}

/// The three axes, in the map's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoiceAxis {
    Brightness,
    Breathiness,
    Depth,
}

impl VoiceAxis {
    const ALL: [Self; 3] = [Self::Brightness, Self::Breathiness, Self::Depth];

    fn label(self) -> Key {
        match self {
            Self::Brightness => Key::VoiceAxisBrightness,
            Self::Breathiness => Key::VoiceAxisBreathiness,
            Self::Depth => Key::VoiceAxisDepth,
        }
    }

    /// The low, middle and high choices, in the control's order after "Any".
    fn choices(self) -> [Key; 3] {
        match self {
            Self::Brightness => [
                Key::VoiceTargetDark,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetBright,
            ],
            Self::Breathiness => [
                Key::VoiceTargetClean,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetBreathy,
            ],
            Self::Depth => [
                Key::VoiceTargetLight,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetDeep,
            ],
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The target a choice stands for, on the session's 0..1 scale: 0 is "Any".
pub(crate) fn target_value(choice: usize) -> Option<f64> {
    match choice {
        1 => Some(0.15),
        2 => Some(0.5),
        3 => Some(0.85),
        _ => None,
    }
}

/// The choices, one per axis, as the session's targets.
pub(crate) fn voice_targets(choices: [usize; 3]) -> VoiceTargets {
    VoiceTargets {
        brightness: target_value(choices[0]),
        breathiness: target_value(choices[1]),
        depth: target_value(choices[2]),
    }
}

/// How many neighbours "Find Similar Voices" lists.
const SIMILAR: usize = 12;

/// The rows the list shows, each with the distance that ranked it when something did: every
/// voice in map order; the neighbours of `similar_to`, nearest first; or, with targets, those
/// voices (all of them, or the neighbours) ordered by distance from the targets.
pub(crate) fn voice_rows(
    map: &VoiceMap,
    similar_to: Option<usize>,
    targets: &VoiceTargets,
) -> Vec<(usize, Option<f64>)> {
    let neighbours = similar_to
        .filter(|anchor| *anchor < map.points().len())
        .map(|anchor| map.nearest(anchor, SIMILAR));
    if targets.is_empty() {
        return match neighbours {
            Some(neighbours) => neighbours.into_iter().map(|(i, d)| (i, Some(d))).collect(),
            None => (0..map.points().len()).map(|i| (i, None)).collect(),
        };
    }
    map.search(targets)
        .into_iter()
        .filter(|(i, _)| {
            neighbours
                .as_ref()
                .is_none_or(|neighbours| neighbours.iter().any(|(n, _)| n == i))
        })
        .map(|(i, d)| (i, Some(d)))
        .collect()
}

/// How each mapped voice holds the melody the list is narrowed to: its fit and how far the
/// melody's middle sits from the middle of where the voice is comfortable.
pub(crate) type RangeFits = [(RangeFit, Option<f64>)];

/// Orders `rows` by how each voice holds a melody: comfortable first, then usable, then not
/// measured, and out of range last. Rows something already ranked keep that order within a
/// tier; otherwise a tier is ordered by how centred the melody sits in the voice.
pub(crate) fn rank_by_range(rows: &mut [(usize, Option<f64>)], fits: &RangeFits) {
    let ranked = rows.iter().any(|(_, distance)| distance.is_some());
    rows.sort_by(|a, b| {
        let (fit_a, offset_a) = fits[a.0];
        let (fit_b, offset_b) = fits[b.0];
        let tier = fit_a.cmp(&fit_b);
        if ranked {
            return tier;
        }
        let offset = |offset: Option<f64>| offset.unwrap_or(f64::INFINITY);
        tier.then(offset(offset_a).total_cmp(&offset(offset_b)))
    });
}

/// The lowest and highest note the manual range may name: the span ranges are measured over.
pub(crate) const RANGE_LIMITS: (u8, u8) = (36, 96);

/// The manual range after one step of its low (`low`) or high end by `delta` semitones, kept
/// inside [`RANGE_LIMITS`] and never crossing the other end.
pub(crate) fn step_range(span: (u8, u8), low: bool, delta: i8) -> (u8, u8) {
    let moved = |pitch: u8| {
        (i16::from(pitch) + i16::from(delta))
            .clamp(i16::from(RANGE_LIMITS.0), i16::from(RANGE_LIMITS.1)) as u8
    };
    if low {
        (moved(span.0).min(span.1), span.1)
    } else {
        (span.0, moved(span.1).max(span.0))
    }
}

fn fit_label(fit: RangeFit) -> Key {
    match fit {
        RangeFit::Comfortable => Key::VoiceRangeFits,
        RangeFit::Usable => Key::VoiceRangeEdge,
        RangeFit::Unmeasured => Key::VoiceRangeUnmeasured,
        RangeFit::Outside => Key::VoiceRangeOutside,
    }
}

/// An axis value, −1..1, as the percentage the window shows (0 % the low end).
pub(crate) fn axis_percent(value: f64) -> f64 {
    ((value + 1.0) / 2.0 * 100.0).clamp(0.0, 100.0)
}

/// The melody from the chosen source.
pub(crate) fn range_span(
    source: usize,
    track_span: Option<(u8, u8)>,
    manual: (u8, u8),
) -> Option<(u8, u8)> {
    match source {
        1 => track_span,
        2 => Some(manual),
        _ => None,
    }
}

/// Seeds the manual range the first time it is used.
pub(crate) fn initial_manual_range(manual: (u8, u8), track_span: Option<(u8, u8)>) -> (u8, u8) {
    if manual == (0, 0) {
        track_span.unwrap_or((60, 72))
    } else {
        manual
    }
}

/// How each mapped voice holds the melody, read from the installation's range book.
pub(crate) fn voice_range_fits(
    session: &Session,
    map: &VoiceMap,
    span: (u8, u8),
) -> Vec<(RangeFit, Option<f64>)> {
    map.points()
        .iter()
        .map(|point| {
            let range = session
                .voice_range(&point.entry.voice, Some(&point.entry.speaker))
                .map(|entry| &entry.range);
            (range_fit(range, span), range_offset(range, span))
        })
        .collect()
}

fn pitch_name(pitch: u8) -> String {
    midi_name(i32::from(pitch))
}

fn span_text((low, high): (u8, u8)) -> String {
    format!("{}–{}", pitch_name(low), pitch_name(high))
}

/// A speaker's comfortable or usable range as it appears in the list and inspector.
pub(crate) fn voice_range_text(
    session: &Session,
    language: Language,
    voice: &Path,
    speaker: &str,
) -> String {
    let range = session
        .voice_range(voice, Some(speaker))
        .and_then(|entry| entry.range.comfortable.or(entry.range.usable));
    match range {
        Some(span) => format!("{} {}", Key::VoiceMapRange.get(language), span_text(span)),
        None => Key::VoiceMapNoRange.get(language).to_owned(),
    }
}

/// A group's name is the voice nearest its centre.
pub(crate) fn voice_group_name(language: Language, map: &VoiceMap, group: usize) -> String {
    map.cluster_summaries()
        .iter()
        .find(|summary| summary.id == group)
        .and_then(|summary| map.points().get(summary.representative()))
        .map(|point| {
            Key::VoiceMapGroupLike
                .get(language)
                .replace("{name}", point.name())
        })
        .unwrap_or_default()
}

/// Show the closest alternative only for voices near a group boundary.
pub(crate) fn voice_group_caption(language: Language, map: &VoiceMap, index: usize) -> String {
    let primary = voice_group_name(language, map, map.clusters()[index]);
    match map.adjacent_group(index) {
        Some(other) => format!("{primary} / {}", voice_group_name(language, map, other)),
        None => primary,
    }
}

/// The axes in brightness, breathiness and depth order.
pub(crate) fn voice_axis_labels(language: Language) -> [&'static str; 3] {
    VoiceAxis::ALL.map(|axis| axis.label().get(language))
}

/// The three axis readings for the selected voice.
pub(crate) fn axis_summary(language: Language, point: &VoicePoint) -> String {
    let [brightness, breathiness, depth] = voice_axis_labels(language);
    let axes = point.axes;
    format!(
        "{brightness} {:.0}% · {breathiness} {:.0}% · {depth} {:.0}%",
        axis_percent(axes.brightness),
        axis_percent(axes.breathiness),
        axis_percent(axes.depth),
    )
}

/// A control event for the surface that owns the finder.
#[derive(Clone, Copy)]
pub(crate) enum VoiceFinderAction {
    /// Open singing settings without losing the finder.
    SingingSettings,
    /// Change one timbre target, by axis index and choice index.
    Target(usize, usize),
    /// Change the source of the melody.
    RangeSource(usize),
    /// Move the low (true) or high (false) end of the range by semitones.
    StepRange(bool, i8),
    /// Measure the voices missing from the range book.
    MeasureRanges,
    /// Stop measuring the range book.
    CancelRangeScan,
    /// Clear the similarity filter.
    ClearSimilar,
    /// List all groups again.
    ClearGroup,
    /// Select and audition a voice by map index.
    Select(usize),
    /// Sing a MIDI pitch with the selected speaker.
    Preview(u8),
    /// Stop the voice audition.
    StopPreview,
}

/// Text roles used by the finder.
#[derive(Clone, Copy)]
pub(crate) enum VoiceFinderText {
    /// A muted caption.
    Caption,
    /// The keyboard heading.
    Text,
    /// An editable scientific pitch name.
    Pitch,
    /// A compact numeric distance.
    Distance,
    /// A range warning or error.
    Danger,
}

/// The appearance of a finder button.
#[derive(Clone, Copy)]
pub(crate) enum VoiceFinderButtonKind {
    /// A regular push button.
    Plain,
    /// A secondary button.
    Ghost,
    /// A one-semitone step downward.
    ArrowDown,
    /// A one-semitone step upward.
    ArrowUp,
    /// A removable similarity filter.
    Chip,
}

/// The content and state of a finder button.
pub(crate) struct VoiceFinderButton {
    /// Stable control identity.
    pub(crate) id: SharedString,
    /// Display label, or the accessible label for an icon.
    pub(crate) label: String,
    /// The control's appearance.
    pub(crate) kind: VoiceFinderButtonKind,
    /// Whether the button responds to input.
    pub(crate) enabled: bool,
    /// Additional help for the control.
    pub(crate) tooltip: Option<&'static str>,
}

/// Provide a way to configure voices before asking for another scan.
pub(crate) fn setup_button(controls: &impl VoiceFinderControls, language: Language) -> AnyElement {
    controls.button(
        VoiceFinderButton {
            id: "voice-finder-setup".into(),
            label: Key::VoiceSetupTitle.get(language).into(),
            kind: VoiceFinderButtonKind::Plain,
            enabled: true,
            tooltip: None,
        },
        VoiceFinderAction::SingingSettings,
    )
}

/// A result, with either a range fit or a timbre distance at its trailing edge.
pub(crate) struct VoiceFinderRow {
    /// Voice index in the map.
    pub(crate) index: usize,
    /// Speaker label.
    pub(crate) name: String,
    /// Voice model and, when filtering by range, the measured span.
    pub(crate) description: String,
    /// Timbre cluster index, for the row's colour.
    pub(crate) group: usize,
    /// Whether this voice is selected.
    pub(crate) selected: bool,
    /// Optional ranked distance or range fit.
    pub(crate) trailing: Option<(String, VoiceFinderText)>,
}

/// Native controls used by the shared finder layout.
pub(crate) trait VoiceFinderControls {
    /// A label styled for its role.
    fn text(&self, text: String, style: VoiceFinderText) -> AnyElement;
    /// An ordered single selection.
    fn segments(
        &self,
        id: SharedString,
        choices: &[&'static str],
        selected: usize,
        action: impl Fn(usize) -> VoiceFinderAction + 'static,
    ) -> AnyElement;
    /// A button that sends its action to the owning surface.
    fn button(&self, button: VoiceFinderButton, action: VoiceFinderAction) -> AnyElement;
    /// A one-octave audition keyboard.
    fn piano(&self, enabled: bool, pressed: Option<u8>) -> AnyElement;
    /// Range scan progress, as a fraction between zero and one.
    fn progress(&self, ratio: f32) -> AnyElement;
    /// A voice result that selects and auditions its speaker.
    fn row(&self, id: SharedString, row: VoiceFinderRow) -> AnyElement;
}

fn button(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    kind: VoiceFinderButtonKind,
    enabled: bool,
    tooltip: Option<&'static str>,
) -> VoiceFinderButton {
    VoiceFinderButton {
        id: id.into(),
        label: label.into(),
        kind,
        enabled,
        tooltip,
    }
}

/// The three timbre targets and their ordered choices.
pub(crate) fn render_targets(
    controls: &impl VoiceFinderControls,
    language: Language,
    targets: [usize; 3],
    gap: Pixels,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(gap)
        .children(VoiceAxis::ALL.map(|axis| {
            let [low, middle, high] = axis.choices();
            let choices = [Key::EnvelopeAny, low, middle, high].map(|key| key.get(language));
            div()
                .flex()
                .flex_col()
                .gap(gap)
                .child(controls.text(
                    axis.label().get(language).to_owned(),
                    VoiceFinderText::Caption,
                ))
                .child(controls.segments(
                    format!("voice-target-{axis:?}").into(),
                    &choices,
                    targets[axis.index()],
                    move |choice| VoiceFinderAction::Target(axis.index(), choice),
                ))
        }))
        .into_any_element()
}

/// Range source, melody and optional measurement progress.
pub(crate) struct RangeControls<'a> {
    /// Source choice, in the order any, singer track, manual.
    pub(crate) source: usize,
    /// Manually entered pitch limits.
    pub(crate) manual: (u8, u8),
    /// Name of the target singer track.
    pub(crate) track: Option<&'a str>,
    /// Melody span of the target track, if known.
    pub(crate) track_span: Option<(u8, u8)>,
    /// The range measurement currently in progress.
    pub(crate) scan: Option<&'a VoiceMapControl>,
    /// The host renders progress and cancellation in its fixed toolbar.
    pub(crate) progress_in_header: bool,
    /// Results from the last range measurement.
    pub(crate) report: Option<&'a RangeScanReport>,
    /// Range fits of the mapped voices, if filtering the list.
    pub(crate) fits: Option<&'a RangeFits>,
}

/// Keep cancellation accessible when the finder body scrolls independently.
pub(crate) fn render_range_progress(
    controls: &impl VoiceFinderControls,
    language: Language,
    control: &VoiceMapControl,
    gap: Pixels,
) -> AnyElement {
    let t = |key: Key| key.get(language);
    let muted = |text: String| controls.text(text, VoiceFinderText::Caption);
    let completed = control.completed();
    let total = control.total();
    if control.is_cancelled() {
        return muted(format!("{} {completed}/{total}", t(Key::ExportCancelling)));
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(gap)
        .child(
            div()
                .w(gpui::rems(6.))
                .child(controls.progress(completed as f32 / total.max(1) as f32)),
        )
        .child(muted(format!(
            "{} {completed}/{total}",
            t(Key::VoiceRangeMeasuring)
        )))
        .child(controls.button(
            button(
                "voice-range-cancel",
                t(Key::Cancel),
                VoiceFinderButtonKind::Ghost,
                true,
                None,
            ),
            VoiceFinderAction::CancelRangeScan,
        ))
        .into_any_element()
}

/// The melody source, manual pitch controls and range scan status.
pub(crate) fn render_range(
    controls: &impl VoiceFinderControls,
    language: Language,
    range: &RangeControls<'_>,
    gap: Pixels,
) -> AnyElement {
    let t = |key: Key| key.get(language);
    let muted = |text: String| controls.text(text, VoiceFinderText::Caption);
    let mut column = div()
        .flex()
        .flex_col()
        .gap(gap)
        .child(muted(t(Key::VoiceRangeLabel).to_owned()))
        .child(
            controls.segments(
                "voice-range-source".into(),
                &[
                    Key::EnvelopeAny,
                    Key::VoiceRangeFromTrack,
                    Key::VoiceRangeManual,
                ]
                .map(t),
                range.source,
                VoiceFinderAction::RangeSource,
            ),
        );
    match range.source {
        1 => {
            let line = match (range.track, range.track_span) {
                (Some(track), Some(span)) => format!("{track} {}", span_text(span)),
                (Some(_), None) => t(Key::VoiceRangeNoNotes).to_owned(),
                (None, _) => t(Key::SingerSelectTrack).to_owned(),
            };
            column = column.child(muted(line));
        }
        2 => {
            let (low, high) = range.manual;
            let mut row = div().flex().flex_wrap().items_center().gap(gap);
            for (is_low, label, pitch) in [
                (true, Key::VoiceRangeLowest, low),
                (false, Key::VoiceRangeHighest, high),
            ] {
                let side = if is_low { "low" } else { "high" };
                row = row
                    .child(muted(t(label).to_owned()))
                    .child(controls.button(
                        button(
                            format!("voice-range-{side}-down"),
                            t(Key::VoiceRangeDown),
                            VoiceFinderButtonKind::ArrowDown,
                            true,
                            Some(t(Key::VoiceRangeDown)),
                        ),
                        VoiceFinderAction::StepRange(is_low, -1),
                    ))
                    .child(controls.text(pitch_name(pitch), VoiceFinderText::Pitch))
                    .child(controls.button(
                        button(
                            format!("voice-range-{side}-up"),
                            t(Key::VoiceRangeUp),
                            VoiceFinderButtonKind::ArrowUp,
                            true,
                            Some(t(Key::VoiceRangeUp)),
                        ),
                        VoiceFinderAction::StepRange(is_low, 1),
                    ));
            }
            column = column.child(row);
        }
        _ => {}
    }
    if let Some(control) = range.scan {
        column = column
            .when(!range.progress_in_header, |row| {
                row.child(render_range_progress(controls, language, control, gap))
            })
            .child(muted(t(Key::VoiceRangeSlow).to_owned()));
    } else if let Some(fits) = range.fits {
        let unmeasured = fits
            .iter()
            .filter(|(fit, _)| *fit == RangeFit::Unmeasured)
            .count();
        if unmeasured > 0 {
            let count = unmeasured.to_string();
            column = column
                .child(muted(
                    t(Key::VoiceRangeUnmeasuredCount).replace("{count}", &count),
                ))
                .child(controls.button(
                    button(
                        "voice-range-measure",
                        t(Key::VoiceRangeMeasure).replace("{count}", &count),
                        VoiceFinderButtonKind::Plain,
                        true,
                        Some(t(Key::VoiceRangeSlow)),
                    ),
                    VoiceFinderAction::MeasureRanges,
                ));
        }
    }
    if let Some(report) = range.report {
        if report.cancelled {
            column = column.child(muted(t(Key::AnalysisCancelled).to_owned()));
        }
        if let Some(error) = &report.unsaved {
            column = column.child(controls.text(format!("! {error}"), VoiceFinderText::Danger));
        }
        for failure in report.failures.iter().take(3) {
            let who = match &failure.speaker {
                Some(speaker) => format!("{} / {speaker}", failure.voice),
                None => failure.voice.clone(),
            };
            column = column.child(muted(format!("{who}: {}", failure.reason)));
        }
    }
    column.into_any_element()
}

/// Audition state for the current speaker.
pub(crate) struct KeyboardControls {
    /// Whether a speaker can be auditioned.
    pub(crate) enabled: bool,
    /// The last pitch requested.
    pub(crate) pressed: Option<u8>,
    /// Whether the current preview is being rendered.
    pub(crate) singing: bool,
}

/// Keep the voice bank visible even when two banks expose the same speaker name.
pub(crate) fn selected_details(
    session: &Session,
    language: Language,
    map: &VoiceMap,
    index: usize,
) -> Vec<String> {
    let Some(point) = map.points().get(index) else {
        return Vec::new();
    };
    let mut lines = vec![point.entry.voice_name.clone()];
    lines.push(voice_group_caption(language, map, index));
    lines.push(axis_summary(language, point));
    lines.push(voice_range_text(
        session,
        language,
        &point.entry.voice,
        &point.entry.speaker,
    ));
    lines
}

/// Use the same captions and ordering on the touch and desktop inspectors.
pub(crate) fn render_selected_details(
    controls: &impl VoiceFinderControls,
    session: &Session,
    language: Language,
    map: &VoiceMap,
    index: usize,
) -> Vec<AnyElement> {
    selected_details(session, language, map, index)
        .into_iter()
        .map(|text| controls.text(text, VoiceFinderText::Caption))
        .collect()
}

/// Name the destination before committing a voice change.
pub(crate) fn target_hint(language: Language, name: Option<&str>) -> String {
    name.map(|name| auris_i18n::messages::voice_target(language, name))
        .unwrap_or_else(|| Key::SingerSelectTrack.get(language).to_owned())
}

/// The piano and replay controls for the selected speaker.
pub(crate) fn render_keyboard(
    controls: &impl VoiceFinderControls,
    language: Language,
    keyboard: &KeyboardControls,
    gap: Pixels,
) -> AnyElement {
    let t = |key: Key| key.get(language);
    div()
        .flex()
        .flex_col()
        .gap(gap)
        .flex_shrink_0()
        .child(controls.text(t(Key::VoiceMapKeyboard).to_owned(), VoiceFinderText::Text))
        .child(controls.piano(keyboard.enabled, keyboard.pressed))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(gap)
                .child(controls.button(
                    button(
                        "voice-replay",
                        t(Key::TimbreMapReplay),
                        VoiceFinderButtonKind::Plain,
                        keyboard.enabled,
                        None,
                    ),
                    VoiceFinderAction::Preview(PREVIEW_PITCH),
                ))
                .child(controls.button(
                    button(
                        "voice-stop",
                        t(Key::TimbreMapStop),
                        VoiceFinderButtonKind::Ghost,
                        keyboard.enabled,
                        None,
                    ),
                    VoiceFinderAction::StopPreview,
                ))
                .when(keyboard.singing, |row| {
                    row.child(
                        controls.text(t(Key::VoiceMapSinging).to_owned(), VoiceFinderText::Caption),
                    )
                }),
        )
        .into_any_element()
}

/// The current results and their sources.
pub(crate) struct VoiceRows<'a> {
    /// Session holding measured voice ranges.
    pub(crate) session: &'a Session,
    /// Analysed voices.
    pub(crate) map: &'a VoiceMap,
    /// Voice indices in display order, with optional timbre distances.
    pub(crate) rows: &'a [(usize, Option<f64>)],
    /// Range fit by voice index, if filtering by range.
    pub(crate) fits: Option<&'a RangeFits>,
    /// The highlighted voice.
    pub(crate) selected: Option<usize>,
    /// The similarity filter anchor.
    pub(crate) similar_to: Option<usize>,
}

/// The list's stable identity, shared with the row identities.
pub(crate) fn voice_list_id(similar_to: Option<usize>) -> &'static str {
    if similar_to.is_some() {
        "voice-neighbors"
    } else {
        "voice-all"
    }
}

/// Group browsing and nearest-neighbour search are alternative list scopes.
/// Keep the original indices for audition, colour, and range ranking.
pub(crate) fn scoped_rows(
    map: &VoiceMap,
    similar: Option<usize>,
    group: Option<usize>,
    targets: &VoiceTargets,
) -> Vec<(usize, Option<f64>)> {
    let mut rows = voice_rows(map, similar.filter(|_| group.is_none()), targets);
    if let Some(group) = group {
        rows.retain(|(index, _)| map.clusters().get(*index) == Some(&group));
    }
    rows
}

/// Show which legend entry is limiting the results.
pub(crate) fn render_group_chip(
    controls: &impl VoiceFinderControls,
    language: Language,
    map: &VoiceMap,
    group: Option<usize>,
) -> Option<AnyElement> {
    Some(controls.button(
        button(
            "voice-group-chip",
            voice_group_name(language, map, group?),
            VoiceFinderButtonKind::Chip,
            true,
            Some(Key::TimbreRemoveCondition.get(language)),
        ),
        VoiceFinderAction::ClearGroup,
    ))
}

/// The removable similarity filter, when an anchor is set.
pub(crate) fn render_similarity_chip(
    controls: &impl VoiceFinderControls,
    language: Language,
    map: &VoiceMap,
    similar_to: Option<usize>,
) -> Option<AnyElement> {
    let anchor = map.points().get(similar_to?)?;
    Some(controls.button(
        button(
            "voice-similar-chip",
            format!("{}: {}", Key::VoiceMapNearest.get(language), anchor.name()),
            VoiceFinderButtonKind::Chip,
            true,
            Some(Key::TimbreRemoveCondition.get(language)),
        ),
        VoiceFinderAction::ClearSimilar,
    ))
}

/// The voice items, ready for the surface's scroll container.
pub(crate) fn render_rows(
    controls: &impl VoiceFinderControls,
    language: Language,
    voices: &VoiceRows<'_>,
) -> Vec<AnyElement> {
    let list_id = voice_list_id(voices.similar_to);
    voices
        .rows
        .iter()
        .map(|&(index, distance)| {
            let point = &voices.map.points()[index];
            let group = voices.map.clusters()[index];
            let description = if voices.fits.is_some() {
                let range = voice_range_text(
                    voices.session,
                    language,
                    &point.entry.voice,
                    &point.entry.speaker,
                );
                format!("{} · {range}", point.entry.voice_name)
            } else {
                point.entry.voice_name.clone()
            };
            let trailing = if let Some(&(fit, _)) = voices.fits.and_then(|fits| fits.get(index)) {
                let style = if fit == RangeFit::Outside {
                    VoiceFinderText::Danger
                } else {
                    VoiceFinderText::Caption
                };
                Some((fit_label(fit).get(language).to_owned(), style))
            } else {
                distance.map(|distance| (format!("{distance:.2}"), VoiceFinderText::Distance))
            };
            controls.row(
                format!("{list_id}-{index}").into(),
                VoiceFinderRow {
                    index,
                    name: point.name().to_owned(),
                    description,
                    group,
                    selected: voices.selected == Some(index),
                    trailing,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn singer_destination_requires_a_selection_only_for_multiple_singers() {
        use auris_session::{Session, SessionOptions};
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let keys = session.add_default_instrument_track("Keys").unwrap();
        let target = super::singer_target;
        assert_eq!(target(session.project(), Some(keys)), None);
        let lead = session.add_singer_track("Lead");
        assert_eq!(target(session.project(), Some(keys)), Some(lead));
        assert_eq!(target(session.project(), None), Some(lead));
        let backing = session.add_singer_track("Backing");
        assert_eq!(target(session.project(), Some(keys)), None);
        assert_eq!(target(session.project(), None), None);
        assert_eq!(target(session.project(), Some(backing)), Some(backing));
        assert_eq!(target(session.project(), Some(lead)), Some(lead));
    }

    use super::highlighted_voices;

    #[test]
    fn highlights_follow_the_filtered_order_and_skip_unranked_lists() {
        let rows = [7, 3, 12, 4, 0, 1].map(|index| (index, None));
        assert!(highlighted_voices(&rows, false).next().is_none());
        assert_eq!(
            highlighted_voices(&rows, true).collect::<Vec<_>>(),
            [7, 3, 12, 4, 0]
        );
        assert_eq!(
            highlighted_voices(&rows[..2], true).collect::<Vec<_>>(),
            [7, 3]
        );
    }
}
