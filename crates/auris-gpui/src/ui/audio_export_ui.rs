//! Choices and labels shared by the desktop and mobile audio export forms.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{
    AudioExportFormat, AudioPreferences, ExportNormalize, ExportPreferences, Mp3Bitrate,
    OfflineOptions, Project, VorbisQuality, WavBitDepth,
};
use auris_session::{RenderJob, stem_tracks};
use gpui::{Div, IntoElement, div, prelude::*};

/// The part of a song to be written by the audio export form.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AudioExportTarget {
    /// The complete arrangement as a single file.
    Mix,
    /// The marked cycle region as a single file.
    Cycle,
    /// Each audible non-bus track as a separate file.
    Stems,
    /// Each named section of the arrangement as a separate file.
    Sections,
}

/// Read long export notes without moving the selection or changing any options.
pub(super) fn scroll_export(scroll: &gpui::ScrollHandle, key: &str) -> bool {
    use gpui::px;
    let mut offset = scroll.offset();
    let page = scroll.bounds().size.height * 0.85;
    let line = page.min(px(36.));
    #[cfg(target_os = "android")]
    let limit = scroll.max_offset().y;
    #[cfg(not(target_os = "android"))]
    let limit = scroll.max_offset().height;
    offset.y = match key {
        "home" => px(0.),
        "end" => -limit,
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "up" => offset.y + line,
        "down" => offset.y - line,
        _ => return false,
    }
    .clamp(-limit, px(0.));
    scroll.set_offset(offset);
    true
}

/// One keyboard-selectable choice in the audio export dialog, in visual Tab order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ExportDialogControl {
    Format(AudioExportFormat),
    Depth(WavBitDepth),
    Rate(Option<u32>),
    Bitrate(Mp3Bitrate),
    VorbisQuality(VorbisQuality),
    Dither,
    IntroLoop,
    TrimSilence,
    Mono,
    Normalize(auris_session::ExportNormalize),
}

/// Whether the export dialog offers trimming, the mono fold and normalisation for `target`.
///
/// Every target but stems: a stem trimmed or normalised on its own no longer lines up with, or
/// balances against, the others, which is the whole of what stems are for.
pub(super) fn export_dialog_shapes(target: AudioExportTarget) -> bool {
    !matches!(target, AudioExportTarget::Stems)
}

pub(super) fn export_dialog_controls(
    target: AudioExportTarget,
    settings: ExportPreferences,
    intro_loop: Option<bool>,
    project_rate: f64,
) -> Vec<ExportDialogControl> {
    let offers_loop = target.offers_intro_loop(settings.format);
    let mut controls = Vec::from(FORMATS.map(ExportDialogControl::Format));
    controls.extend(
        depths(settings.format)
            .iter()
            .copied()
            .map(ExportDialogControl::Depth),
    );
    controls.extend(
        rates(settings, project_rate)
            .into_iter()
            .map(ExportDialogControl::Rate),
    );
    match settings.format {
        AudioExportFormat::Mp3 => {
            controls.extend(MP3_BITRATES.map(ExportDialogControl::Bitrate));
        }
        AudioExportFormat::Ogg => {
            controls.extend(VORBIS_QUALITIES.map(ExportDialogControl::VorbisQuality));
        }
        _ if settings.dither_applies() => controls.push(ExportDialogControl::Dither),
        _ => {}
    }
    if export_dialog_shapes(target) {
        // Disabled buttons take no focus: the loop when the song does not loop, the trim when
        // the loop is on.
        if offers_loop && intro_loop.is_some() {
            controls.push(ExportDialogControl::IntroLoop);
        }
        if !(offers_loop && intro_loop == Some(true)) {
            controls.push(ExportDialogControl::TrimSilence);
        }
        controls.push(ExportDialogControl::Mono);
        controls.extend(
            auris_session::ExportNormalize::CHOICES
                .into_iter()
                .map(ExportDialogControl::Normalize),
        );
    }
    controls
}

impl ExportDialogControl {
    /// Update the tentative settings only. The caller commits them on confirmation.
    pub(super) fn apply(
        self,
        settings: &mut ExportPreferences,
        intro_loop: Option<&mut bool>,
        project_rate: f64,
    ) {
        match self {
            ExportDialogControl::Format(format) => {
                settings.format = format;
                settings.normalize_for_project_rate(project_rate);
            }
            ExportDialogControl::Depth(depth) => settings.bit_depth = depth,
            ExportDialogControl::Rate(rate) => settings.sample_rate = rate,
            ExportDialogControl::Bitrate(bitrate) => settings.mp3_bitrate = bitrate,
            ExportDialogControl::VorbisQuality(quality) => settings.vorbis_quality = quality,
            ExportDialogControl::Dither if settings.dither_applies() => {
                settings.dither = !settings.dither;
            }
            ExportDialogControl::Dither => {}
            ExportDialogControl::IntroLoop => {
                if let Some(on) = intro_loop {
                    *on = !*on;
                }
            }
            ExportDialogControl::TrimSilence => {
                settings.trim_silence = !settings.trim_silence;
            }
            ExportDialogControl::Mono => settings.mono = !settings.mono,
            ExportDialogControl::Normalize(normalize) => settings.normalize = normalize,
        }
    }
}

/// Write a mix or cycle to the destination chosen by the frontend.
/// Stream plain exports and preserve the exact lead-in of looped deliveries.
pub(super) fn render_audio_file(
    job: &mut RenderJob,
    path: &std::path::Path,
    export: ExportPreferences,
    options: &OfflineOptions,
    intro_loop: bool,
    progress: &mut auris_session::prelude::RenderProgress<'_>,
) -> Result<super::export_report::ExportReport, auris_session::SessionError> {
    use super::export_report::ExportReport;
    let settings = export.audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
    let mut shaping = export.shaping();
    if intro_loop {
        shaping.trim_silence = false;
    }
    if !intro_loop && shaping == auris_session::DeliveryShaping::default() {
        let summary = job.render_to_audio(path, &settings, options, progress)?;
        Ok(ExportReport::Audio {
            seconds: summary.seconds,
            peak_db: summary.peak_db,
        })
    } else {
        let file = job.render_delivery(path, &settings, options, &shaping, intro_loop, progress)?;
        Ok(ExportReport::Audio {
            seconds: file.seconds,
            peak_db: file.shaping.peak_db,
        })
    }
}

impl AudioExportTarget {
    /// Only a full mix can include the lead-in and embedded loop markers.
    pub(crate) fn offers_intro_loop(self, format: AudioExportFormat) -> bool {
        self == Self::Mix && format.carries_loop_points()
    }

    /// The command name for this target.
    pub(crate) fn command(self) -> Key {
        match self {
            Self::Mix => Key::CmdExportWav,
            Self::Cycle => Key::CmdExportCycle,
            Self::Stems => Key::CmdExportStems,
            Self::Sections => Key::CmdExportSections,
        }
    }

    /// A reason to refuse the requested export before offering a destination.
    pub(crate) fn unavailable(self, project: &Project) -> Option<Key> {
        match self {
            Self::Cycle
                if project
                    .loop_region
                    .is_none_or(|(start, end)| end.max_zero() <= start.max_zero()) =>
            {
                Some(Key::NoCycleToExport)
            }
            Self::Stems if stem_tracks(project).is_empty() => Some(Key::ErrorNothingToStem),
            Self::Sections
                if project
                    .sections
                    .spans_in(auris_session::prelude::Ticks::ZERO, project.end_tick())
                    .is_empty() =>
            {
                Some(Key::NoSectionsToExport)
            }
            _ => None,
        }
    }

    /// Resolves the range at the rate the encoder will actually use.
    pub(crate) fn options(
        self,
        job: &RenderJob,
        settings: ExportPreferences,
    ) -> Option<OfflineOptions> {
        let whole = OfflineOptions {
            sample_rate: settings.sample_rate.map(f64::from),
            ..OfflineOptions::whole_project()
        };
        if self == Self::Cycle {
            job.loop_options(whole)
        } else {
            Some(whole)
        }
    }

    /// Suggests a file name distinct from the full mix when exporting the cycle.
    pub(crate) fn file_name(
        self,
        title: &str,
        format: AudioExportFormat,
        intro_loop: bool,
    ) -> String {
        let ext = format.extension();
        if intro_loop && self.offers_intro_loop(format) {
            format!("{title} (intro-loop).{ext}")
        } else if self == Self::Cycle {
            format!("{title} (cycle).{ext}")
        } else {
            format!("{title}.{ext}")
        }
    }
}

pub(crate) const FORMATS: [AudioExportFormat; 4] = [
    AudioExportFormat::Wav,
    AudioExportFormat::Flac,
    AudioExportFormat::Mp3,
    AudioExportFormat::Ogg,
];

pub(crate) const VORBIS_QUALITIES: [VorbisQuality; 3] =
    [VorbisQuality::Q3, VorbisQuality::Q5, VorbisQuality::Q8];

pub(crate) fn vorbis_quality_label(quality: VorbisQuality) -> String {
    format!("Q{}", quality.level())
}

pub(super) const MP3_BITRATES: [Mp3Bitrate; 4] = [
    Mp3Bitrate::Kbps128,
    Mp3Bitrate::Kbps192,
    Mp3Bitrate::Kbps256,
    Mp3Bitrate::Kbps320,
];

pub(crate) fn depths(format: AudioExportFormat) -> &'static [WavBitDepth] {
    match format {
        AudioExportFormat::Wav => &[WavBitDepth::Int16, WavBitDepth::Int24, WavBitDepth::Float32],
        AudioExportFormat::Flac => &[WavBitDepth::Int16, WavBitDepth::Int24],
        AudioExportFormat::Mp3 | AudioExportFormat::Ogg => &[],
    }
}

pub(super) fn rates(settings: ExportPreferences, project_rate: f64) -> Vec<Option<u32>> {
    let rate_choices: &[u32] = if settings.format == AudioExportFormat::Mp3 {
        &ExportPreferences::MP3_RATE_CHOICES
    } else {
        &AudioPreferences::RATE_CHOICES
    };
    let mut rates = Vec::new();
    if settings
        .format
        .supports_sample_rate(project_rate.round().max(1.0) as u32)
    {
        rates.push(None);
    }
    rates.extend(
        rate_choices
            .iter()
            .copied()
            .filter(|rate| settings.format.supports_sample_rate(*rate))
            .map(Some),
    );
    if let Some(custom) = settings.sample_rate
        && settings.format.supports_sample_rate(custom)
        && !rate_choices.contains(&custom)
    {
        rates.push(Some(custom));
    }
    rates
}

pub(super) fn rate_label(language: Language, rate: Option<u32>, project_rate: f64) -> String {
    match rate {
        Some(rate) => messages::rate_single(language, f64::from(rate) / 1_000.0),
        None => format!(
            "{} · {}",
            Key::ProjectRate.get(language),
            messages::rate_single(language, project_rate / 1_000.0)
        ),
    }
}

/// The same loudness and peak presets appear in both export dialogs.
pub(crate) fn normalize_key(preset: ExportNormalize) -> Key {
    match preset {
        ExportNormalize::Off => Key::ValueOff,
        ExportNormalize::PeakMinus1 => Key::NormalizePeak1,
        ExportNormalize::PeakMinus3 => Key::NormalizePeak3,
        ExportNormalize::Lufs16 => Key::NormalizeLufs16,
        ExportNormalize::Lufs23 => Key::NormalizeLufs23,
    }
}

pub(crate) fn format_key(format: AudioExportFormat) -> Key {
    match format {
        AudioExportFormat::Wav => Key::FormatWav,
        AudioExportFormat::Flac => Key::FormatFlac,
        AudioExportFormat::Mp3 => Key::FormatMp3,
        AudioExportFormat::Ogg => Key::FormatOgg,
    }
}

pub(crate) fn depth_key(depth: WavBitDepth) -> Key {
    match depth {
        WavBitDepth::Int16 => Key::WavPcm16,
        WavBitDepth::Int24 => Key::WavPcm24,
        WavBitDepth::Float32 => Key::WavFloat32,
    }
}

// Each stem is rendered in isolation, regardless of the listening solo switches.
// Mix, cycle and section renders use the graph's routing-aware solo resolution.
// Archives (None) also include muted and non-solo tracks.
fn export_tracks(
    project: &Project,
    target: Option<AudioExportTarget>,
) -> impl Iterator<Item = &auris_session::prelude::Track> {
    let solo = (target.is_some_and(|t| t != AudioExportTarget::Stems) && project.has_solo())
        .then(|| project.solo_resolution());
    project
        .tracks
        .iter()
        .enumerate()
        .filter_map(move |(index, track)| {
            (target.is_none()
                || !track.mixer.mute && solo.as_ref().is_none_or(|heard| heard[index]))
            .then_some(track)
        })
}

impl AudioExportTarget {
    /// Match the export's routing, just as the credit review does. A solo can
    /// exclude a missing instrument from a mix, but never from separate stems.
    pub(crate) fn silent_tracks(
        self,
        session: &auris_session::Session,
        sample_rate: Option<u32>,
    ) -> Vec<auris_session::prelude::SilentTrack> {
        let project = session.project();
        let mut silent = match self {
            Self::Mix | Self::Stems => session.silent_tracks(),
            Self::Cycle => session.silent_tracks_in_ranges(project.loop_region, sample_rate),
            Self::Sections => session.silent_tracks_in_ranges(
                project
                    .sections
                    .spans_in(auris_session::prelude::Ticks::ZERO, project.end_tick())
                    .into_iter()
                    .map(|span| (span.start, span.end)),
                sample_rate,
            ),
        };
        if !silent.is_empty() && self != Self::Stems && project.has_solo() {
            let included: std::collections::HashSet<_> = export_tracks(project, Some(self))
                .map(|track| track.id)
                .collect();
            silent.retain(|track| included.contains(&track.track));
        }
        silent
    }
}

fn credit_tracks(
    project: &Project,
    target: AudioExportTarget,
) -> impl Iterator<Item = &auris_session::prelude::Track> {
    export_tracks(project, Some(target)).filter(|track| track.kind.is_singer())
}

/// A reviewable draft, since the selected voice may have changed since the last take.
pub(crate) fn voice_credits<E: IntoElement>(
    session: &auris_session::Session,
    target: AudioExportTarget,
    format: Option<AudioExportFormat>,
    language: Language,
    copy: impl Fn(&'static str, Key, String) -> E,
) -> Option<Div> {
    let project = session.project();
    let mut draft = CreditDraft::collect(project, Some(target))?;
    if target == AudioExportTarget::Stems
        && let Some(format) = format
    {
        draft.record_stems(project, format);
    }
    let section_copy = format
        .filter(|_| target == AudioExportTarget::Sections)
        .map(|format| section_text(project, format, language))
        .filter(|text| !text.is_empty())
        .map(|text| copy("copy-section-credits", Key::ExportSectionCredits, text));
    let review = take_review(project, target, language);
    Some(
        draft
            .panel(language, Key::ExportVoiceCreditHelp, copy)
            .children(section_copy.map(|button| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .child(Key::ExportSectionCreditHelp.get(language)),
                    )
                    .child(button)
            }))
            .children(review.into_iter().map(|line| div().text_xs().child(line))),
    )
}

// Read only the stored performance. Loading a model or contacting an Engine
// from a redraw would make this depend on which libraries are available.
pub(crate) fn take_voice_note(
    singer: &auris_session::prelude::SingerTrack,
    lang: Language,
) -> Option<String> {
    let (backend, credit) = rendered_credit(singer)?;
    // Credits omit the VOICEVOX style. Here a change of style matters.
    let style = rendered_voicevox_style(singer);
    let name = style.unwrap_or(&credit);
    let captured = || format!("{} {backend}:{name}", Key::ExportTakeVoice.get(lang));
    let Some(voice) = &singer.voice else {
        return Some(captured());
    };
    let selected = match voice.speaker.as_deref() {
        Some(speaker) if style.is_some() && !speaker.is_empty() => speaker.to_owned(),
        Some(speaker) if !speaker.is_empty() && speaker != voice.name => {
            format!("{} ({speaker})", voice.name)
        }
        _ => voice.name.clone(),
    };
    (name != selected).then(|| {
        format!(
            "{} · {} {selected}",
            captured(),
            Key::ExportSelectedVoice.get(lang)
        )
    })
}

// A take starts at timeline zero. Its stored length can prove it ended
// before a cut, but does not tell us about silence or downstream effect tails.
// Keep these hints separate from the text copied to the clipboard.
fn take_review(project: &Project, target: AudioExportTarget, lang: Language) -> Vec<String> {
    use auris_session::prelude::Ticks;
    let cuts: Vec<_> = match target {
        AudioExportTarget::Cycle => project
            .loop_region
            .into_iter()
            .filter(|(start, end)| end.max_zero() > start.max_zero())
            .map(|(start, _)| (start.max_zero(), target.command().get(lang).to_owned()))
            .collect(),
        AudioExportTarget::Sections => project
            .sections
            .spans_in(Ticks::ZERO, project.end_tick())
            .into_iter()
            .map(|span| {
                let label = if project.sections.repeats(&span.label) > 1 {
                    format!("{} {}", span.label, span.instance)
                } else {
                    span.label
                };
                (span.start, label)
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut review = Vec::new();
    for track in credit_tracks(project, target) {
        let Some(singer) = track.kind.as_singer() else {
            continue;
        };
        let Some(take) = &singer.take else {
            continue;
        };
        if let Some(note) = take_voice_note(singer, lang) {
            review.push(format!("{} · {note}", track.name));
        }
        if cuts.is_empty() {
            continue;
        }
        let Some(source) = project.audio_sources.get(&take.source) else {
            continue;
        };
        if !source.sample_rate.is_finite() || source.sample_rate <= 0.0 {
            continue;
        }
        let end = source.frame_count as f64 / source.sample_rate;
        let outside: Vec<_> = cuts
            .iter()
            .filter(|(start, _)| project.tempo_map.ticks_to_seconds(*start).0 >= end)
            .map(|(_, label)| label.as_str())
            .collect();
        if !outside.is_empty() {
            review.push(format!(
                "{} · {} · {}",
                track.name,
                outside.join(", "),
                Key::ExportTakeBeforeCut.get(lang)
            ));
        }
    }
    review
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct AudioCredit {
    name: String,
    page: String,
    author: String,
    license: String,
}

impl AudioCredit {
    fn text(&self, language: Language) -> String {
        let mut parts = vec![self.name.as_str()];
        if !self.author.is_empty() {
            parts.push(&self.author);
        }
        parts.push(if self.license.is_empty() {
            Key::AgentAudioNoLicense.get(language)
        } else {
            &self.license
        });
        if !self.page.is_empty() {
            parts.push(&self.page);
        }
        parts.join(" · ")
    }
}

fn audio_credit(project: &Project, id: auris_session::prelude::SourceId) -> Option<AudioCredit> {
    let source = project.audio_sources.get(&id)?;
    let metadata = &source.provenance;
    let url = metadata.get("source_url")?;
    let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let field = |key: &str| metadata.get(key).map_or_else(String::new, |s| clean(s));
    // Never copy signed download queries into public credits.
    let page = metadata
        .get("source_page")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(url);
    let page = page.split(['?', '#']).next().unwrap_or_default();
    Some(AudioCredit {
        name: clean(&source.name),
        page: clean(page),
        author: field("attribution"),
        license: field("license"),
    })
}

// Like the general draft, this is a review aid. Do not infer silence from the
// current score or substitute the currently selected voice for a saved take.
fn section_text(project: &Project, format: AudioExportFormat, language: Language) -> String {
    let files = auris_session::section_files(project, format);
    let mut entries = vec![std::collections::BTreeSet::new(); files.len()];
    for track in export_tracks(project, Some(AudioExportTarget::Sections)) {
        if let Some(singer) = track.kind.as_singer()
            && let Some(take) = &singer.take
        {
            let line = rendered_credit(singer)
                .map_or_else(
                    || format!("{} — {}", track.name, Key::ExportCheckSinger.get(language)),
                    |(backend, name)| format!("{backend}:{name}"),
                )
                .replace(['\r', '\n'], " ");
            let end = project
                .audio_sources
                .get(&take.source)
                .filter(|s| s.sample_rate.is_finite() && s.sample_rate > 0.)
                .map(|s| s.frame_count as f64 / s.sample_rate);
            for ((span, _), rows) in files.iter().zip(&mut entries) {
                if end.is_some_and(|end| project.tempo_map.ticks_to_seconds(span.start).0 >= end) {
                    break;
                }
                rows.insert(line.clone());
            }
        }
        if let Some(audio) = track.kind.as_audio() {
            for clip in &audio.clips {
                let Some(item) = audio_credit(project, clip.source) else {
                    continue;
                };
                let start = files.partition_point(|(span, _)| span.end <= clip.start);
                let end = clip.start + project.audio_clip_sounding_ticks(clip);
                if end <= clip.start {
                    continue;
                }
                let line = item.text(language);
                for ((span, _), rows) in files[start..].iter().zip(&mut entries[start..]) {
                    if span.start >= end {
                        break;
                    }
                    rows.insert(line.clone());
                }
            }
        }
    }
    files
        .into_iter()
        .zip(entries)
        .filter(|(_, rows)| !rows.is_empty())
        .map(|((_, name), rows)| {
            format!(
                "{name}\n{}",
                rows.into_iter().collect::<Vec<_>>().join("\n")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Credit information captured alongside the project snapshot being exported.
#[derive(Default)]
pub(crate) struct CreditDraft {
    audio: std::collections::BTreeSet<AudioCredit>,
    lines: Vec<String>,
    unknown: Vec<String>,
    by_track: Vec<(String, Option<String>)>,
    // Captured before the background archive job, never included in clipboard text.
    archive_notes: Vec<String>,
}

impl CreditDraft {
    fn collect(project: &Project, target: Option<AudioExportTarget>) -> Option<Self> {
        use auris_session::prelude::Ticks;
        // Match RenderJob::section_cuts. Unlabelled gaps have no output file.
        let sections = (target == Some(AudioExportTarget::Sections))
            .then(|| project.sections.spans_in(Ticks::ZERO, project.end_tick()));
        let tracks = || export_tracks(project, target);
        let mut draft = credit_draft(tracks()).unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        for clip in tracks()
            .filter_map(|track| track.kind.as_audio())
            .flat_map(|audio| &audio.clips)
        {
            if target == Some(AudioExportTarget::Cycle)
                && let Some((start, end)) = project.loop_region
                && (clip.start >= end
                    || clip.start + project.audio_clip_sounding_ticks(clip) <= start)
            {
                continue;
            }
            if let Some(spans) = &sections {
                // Spans are ordered and disjoint. Only the first one ending after
                // the clip starts can establish whether there is an overlap.
                let index = spans.partition_point(|span| span.end <= clip.start);
                let end = clip.start + project.audio_clip_sounding_ticks(clip);
                if end <= clip.start || spans.get(index).is_none_or(|span| span.start >= end) {
                    continue;
                }
            }
            if !seen.insert(clip.source) {
                continue;
            }
            if let Some(item) = audio_credit(project, clip.source) {
                draft.audio.insert(item);
            }
        }
        (!draft.lines.is_empty() || !draft.unknown.is_empty() || !draft.audio.is_empty())
            .then_some(draft)
    }

    /// A project archive includes saved takes even on muted or non-solo tracks.
    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn archive(project: &Project, language: Language) -> Option<Self> {
        let mut draft = Self::collect(project, None)?;
        for (index, track) in project.tracks.iter().enumerate() {
            let label = format!("{} · {}", index + 1, track.name);
            if let Some(singer) = track.kind.as_singer()
                && let Some(note) = take_voice_note(singer, language)
            {
                draft.archive_notes.push(format!("{label} · {note}"));
            }
            draft.record_track(track, label);
        }
        Some(draft)
    }

    fn record_stems(&mut self, project: &Project, format: AudioExportFormat) {
        for (track, name) in auris_session::stem_files(project, format) {
            self.record_track(track, name);
        }
    }

    fn record_track(&mut self, track: &auris_session::prelude::Track, label: String) {
        let Some(singer) = track.kind.as_singer().filter(|s| s.take.is_some()) else {
            return;
        };
        let credit = rendered_credit(singer).map(|(backend, name)| format!("{backend}:{name}"));
        self.by_track
            .push((label.replace(['\r', '\n'], " "), credit));
    }

    fn track_text(&self, language: Language) -> String {
        self.by_track
            .iter()
            .map(|(label, credit)| {
                format!(
                    "{label} — {}",
                    credit
                        .as_deref()
                        .unwrap_or_else(|| Key::ExportCheckSinger.get(language))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Show known singers separately from tracks that require manual attribution.
    pub(crate) fn panel<E: IntoElement>(
        &self,
        language: Language,
        help: Key,
        copy: impl Fn(&'static str, Key, String) -> E,
    ) -> Div {
        let Self { lines, unknown, .. } = self;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_shrink_0()
            .text_sm()
            .when(!lines.is_empty() || !unknown.is_empty(), |panel| {
                panel.child(help.get(language))
            })
            .children(
                self.archive_notes
                    .iter()
                    .map(|note| div().text_xs().child(note.clone())),
            );
        if !unknown.is_empty() {
            panel = panel.child(format!(
                "{}: {}",
                Key::ExportVoiceCreditUnknown.get(language),
                unknown.join(", ")
            ));
        }
        if !lines.is_empty() {
            let text = lines.join("\n");
            panel = panel.child(div().child(text.clone())).child(copy(
                "copy-voice-credits",
                Key::ExportVoiceCredits,
                text,
            ));
        }
        if !self.by_track.is_empty() {
            let text = self.track_text(language);
            panel = panel.child(div().text_xs().child(text.clone())).child(copy(
                "copy-track-credits",
                Key::ExportTrackCredits,
                text,
            ));
        }
        if !self.audio.is_empty() {
            let text = self
                .audio
                .iter()
                .map(|item| item.text(language))
                .collect::<Vec<_>>()
                .join("\n");
            panel = panel
                .child(Key::ExportAudioCreditHelp.get(language))
                .child(div().text_xs().child(text.clone()))
                .child(copy("copy-audio-credits", Key::ExportAudioCredits, text));
        }
        panel
    }
}

fn credit_draft<'a>(
    tracks: impl IntoIterator<Item = &'a auris_session::prelude::Track>,
) -> Option<CreditDraft> {
    let mut lines = Vec::new();
    let mut unknown = Vec::new();
    for track in tracks {
        let Some(singer) = track.kind.as_singer() else {
            continue;
        };
        // Without a take the graph plays the preview instrument. A later voice
        // selection is never evidence of who sang an existing take.
        if singer.take.is_none() {
            continue;
        }
        if let Some((backend, label)) = rendered_credit(singer) {
            let line = format!("{backend}:{label}");
            if !lines.contains(&line) {
                lines.push(line);
            }
        } else {
            unknown.push(track.name.clone());
        }
    }
    (!lines.is_empty() || !unknown.is_empty()).then_some(CreditDraft {
        lines,
        unknown,
        ..Default::default()
    })
}

// Product names in copied credits must not inherit translated setup labels.
fn rendered_credit(singer: &auris_session::prelude::SingerTrack) -> Option<(&'static str, String)> {
    let evidence = singer.take.as_ref()?.provenance.as_deref()?;
    let backend = match evidence.identity.backend.as_str() {
        "voicevox" => {
            return Some(("VOICEVOX", rendered_voicevox_credit(singer)?.to_owned()));
        }
        "diffsinger" => "DiffSinger",
        "leapsinger" => "LeapSinger",
        _ => return None,
    };
    let read = |key: &str| {
        evidence
            .settings
            .get(key)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains(char::is_control))
    };
    let label = match (read("voice_display_name"), read("voice_speaker_name")) {
        (Some(name), Some(speaker)) if name != speaker => format!("{name} ({speaker})"),
        (Some(name), _) | (_, Some(name)) => name.to_owned(),
        _ => return None,
    };
    Some((backend, label))
}

fn rendered_voicevox_credit(singer: &auris_session::prelude::SingerTrack) -> Option<&str> {
    rendered_voicevox_style(singer).map(voicevox_credit_name)
}

fn rendered_voicevox_style(singer: &auris_session::prelude::SingerTrack) -> Option<&str> {
    let evidence = singer.take.as_ref()?.provenance.as_deref()?;
    if evidence.identity.backend != "voicevox" {
        return None;
    }
    let label = evidence.settings.get("voicevox_style_name")?.trim();
    if label.is_empty() || label.len() > 512 || label.contains(char::is_control) {
        return None;
    }
    Some(label)
}

// VoicevoxStyle::label combines the character and style for selection. A character
// shared by several styles should only appear once in the credit draft.
fn voicevox_credit_name(label: &str) -> &str {
    label
        .split_once(" / ")
        .filter(|(singer, style)| !singer.trim().is_empty() && !style.trim().is_empty())
        .map_or(label, |(singer, _)| singer.trim())
}

#[cfg(test)]
mod tests {
    use super::{
        AudioExportTarget, Project, credit_tracks, rendered_voicevox_credit, voicevox_credit_name,
    };

    #[test]
    fn export_controls_follow_format_changes_and_remember_the_loop_choice() {
        use super::{
            AudioExportFormat as Format, ExportDialogControl as Control, ExportPreferences,
            WavBitDepth, export_dialog_controls,
        };
        let mut settings = ExportPreferences {
            format: Format::Wav,
            bit_depth: WavBitDepth::Float32,
            ..Default::default()
        };
        let mut looping = false;
        let controls = |settings, looping| {
            export_dialog_controls(
                super::AudioExportTarget::Mix,
                settings,
                Some(looping),
                96_000.,
            )
        };
        assert!(!controls(settings, looping).contains(&Control::Dither));
        Control::IntroLoop.apply(&mut settings, Some(&mut looping), 96_000.);
        assert!(!controls(settings, looping).contains(&Control::TrimSilence));
        Control::Format(Format::Flac).apply(&mut settings, Some(&mut looping), 96_000.);
        assert_eq!(settings.bit_depth, WavBitDepth::Int24);
        assert!(controls(settings, looping).contains(&Control::TrimSilence));
        Control::Format(Format::Mp3).apply(&mut settings, Some(&mut looping), 96_000.);
        assert_eq!(settings.sample_rate, Some(44_100));
        assert!(!controls(settings, looping).contains(&Control::IntroLoop));
        Control::Format(Format::Ogg).apply(&mut settings, Some(&mut looping), 96_000.);
        assert!(looping);
        assert!(!controls(settings, looping).contains(&Control::TrimSilence));
    }

    #[test]
    fn intro_loop_is_only_available_for_wav_and_ogg_mixes() {
        use super::AudioExportFormat::{Ogg, Wav};
        use AudioExportTarget::{Cycle, Mix, Sections, Stems};
        for target in [Mix, Cycle, Sections, Stems] {
            for format in super::FORMATS {
                assert_eq!(
                    target.offers_intro_loop(format),
                    target == Mix && matches!(format, Wav | Ogg)
                );
            }
        }
    }

    #[test]
    fn loop_export_keeps_the_lead_in_and_does_not_overwrite_the_mix_name() {
        use auris_session::{
            Session, SessionOptions,
            prelude::{AudioExportFormat, ExportPreferences, Note, RenderProgress, Ticks},
        };
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let beat = Ticks::QUARTER;
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, beat * 4)
            .unwrap();
        session.add_note(clip, Note::new(60, beat, beat)).unwrap();
        session.set_tempo_at(Ticks::ZERO, 120.);
        session.set_loop_region(beat, beat * 4);
        session.set_loop_enabled(true);
        let export = ExportPreferences {
            format: AudioExportFormat::Wav,
            sample_rate: Some(44100),
            trim_silence: true,
            ..Default::default()
        };
        let target = AudioExportTarget::Mix;
        let mut job = session.render_job_at(Some(44100.));
        let options = target.options(&job, export).unwrap();
        let path = dir
            .path()
            .join(target.file_name("Demo", export.format, true));
        assert_eq!(path.file_name().unwrap(), "Demo (intro-loop).wav");
        assert_eq!(target.file_name("Demo", export.format, false), "Demo.wav");
        assert_eq!(
            AudioExportTarget::Cycle.file_name("Demo", export.format, false),
            "Demo (cycle).wav"
        );
        super::render_audio_file(
            &mut job,
            &path,
            export,
            &options,
            true,
            &mut RenderProgress::default(),
        )
        .unwrap();
        let wav = std::fs::read(path).unwrap();
        let marker = wav.windows(4).position(|w| w == b"smpl").unwrap();
        let word = |at| u32::from_le_bytes(wav[at..at + 4].try_into().unwrap());
        assert_eq!(word(marker + 52), 22050);
        assert_eq!(word(marker + 56), 88199);

        let ogg = ExportPreferences {
            format: AudioExportFormat::Ogg,
            ..export
        };
        let path = dir.path().join(target.file_name("Demo", ogg.format, true));
        let mut job = session.render_job_at(Some(44100.));
        super::render_audio_file(
            &mut job,
            &path,
            ogg,
            &options,
            true,
            &mut RenderProgress::default(),
        )
        .unwrap();
        let bytes = std::fs::read(path).unwrap();
        for tag in [b"LOOPSTART=22050".as_slice(), b"LOOPLENGTH=66150"] {
            assert!(bytes.windows(tag.len()).any(|part| part == tag));
        }
    }

    #[test]
    fn section_clipboard_matches_rendered_takes_after_a_speaker_change_and_reopen() {
        use auris_session::{
            Session, SessionOptions,
            prelude::{AudioExportSettings, OfflineOptions, RenderProgress, Ticks},
        };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Review.auris");
        let output = root.path().join("sections");
        std::fs::create_dir(&output).unwrap();
        std::fs::create_dir(root.path().join("Audio")).unwrap();
        // This catalog is only read locally. The take is already on disk.
        std::fs::write(
            root.path().join("test.voicevox.json"),
            r#"{
            "format_version":1,"name":"Test voice","url":"http://127.0.0.1:1",
            "styles":[
                {"name":"First / Normal","query_style_id":6000,"decode_style_id":3001},
                {"name":"Second / Soft","query_style_id":6000,"decode_style_id":3002}
            ]
        }"#,
        )
        .unwrap();
        let mut project = Project::new("Review", 48000.);
        let track = project.add_singer_track("Lead", "auris.synth.chiptune");
        let beat = Ticks::QUARTER;
        project
            .add_midi_clip(track, "Song", Ticks::ZERO, beat * 5)
            .unwrap();
        project.sections.set_point(Ticks::ZERO, Some("A".into()));
        project.sections.set_point(beat, None);
        project.sections.set_point(beat * 2, Some("A".into()));
        project.sections.set_point(beat * 3, Some("End".into()));
        let frames = project.tempo_map.ticks_to_samples(beat * 3, 48000.).raw();
        let mut wav = hound::WavWriter::create(
            root.path().join("Audio/take.wav"),
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        // The omitted middle beat is deliberately the loudest.
        for i in 0..frames {
            let amplitude = [0.1, 0.8, 0.3][(i * 3 / frames) as usize];
            let wave = (i as f64 * std::f64::consts::TAU / 100.).sin();
            wav.write_sample((wave * amplitude * 32767.) as i16)
                .unwrap();
        }
        wav.finalize().unwrap();
        let source = project.add_audio_source(
            "Take",
            serde_json::from_value(serde_json::json!({"inside":"Audio/take.wav"})).unwrap(),
            frames,
            48000.,
            1,
        );
        let singer = project.tracks[0].kind.as_singer_mut().unwrap();
        singer.voice = Some(serde_json::from_value(serde_json::json!({
            "path":{"inside":"test.voicevox.json"},"name":"Test voice","speaker":"First / Normal"
        })).unwrap());
        singer.take = Some(
            serde_json::from_value(serde_json::json!({"source":source,"fingerprint":1,"seed":2}))
                .unwrap(),
        );
        let evidence = singer
            .take
            .as_mut()
            .unwrap()
            .provenance
            .get_or_insert_with(Default::default);
        evidence.identity.backend = "voicevox".into();
        evidence
            .settings
            .insert("voicevox_style_name".into(), "First / Normal".into());
        std::fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        {
            let mut session = Session::new(SessionOptions::headless()).unwrap();
            session.open(&path).unwrap();
            session
                .set_singer_speaker(track, Some("Second / Soft"))
                .unwrap();
            session.save(&path).unwrap();
        }
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session.open(&path).unwrap();
        let target = AudioExportTarget::Sections;
        let language = super::Language::Japanese;
        let review = super::take_review(session.project(), target, language);
        assert!(
            review
                .iter()
                .any(|s| s.contains("First / Normal") && s.contains("Second / Soft")),
            "{review:?}"
        );
        let copied = std::cell::RefCell::new(String::new());
        let settings = AudioExportSettings::default();
        let panel = super::voice_credits(
            &session,
            target,
            Some(settings.format),
            language,
            |id, _, text| {
                if id == "copy-section-credits" {
                    *copied.borrow_mut() = text;
                }
                super::div()
            },
        );
        assert!(panel.is_some());
        let files = session
            .render_job()
            .render_sections(
                &output,
                &settings,
                &OfflineOptions::default(),
                &Default::default(),
                &mut RenderProgress::default(),
            )
            .unwrap();
        assert_eq!(files.len(), 3);
        let names: Vec<_> = files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["A 1.wav", "A 2.wav", "End.wav"]);
        assert_eq!(
            copied.into_inner(),
            format!(
                "{}\nVOICEVOX:First\n\n{}\nVOICEVOX:First",
                names[0], names[1]
            )
        );
        let peaks: Vec<_> = files
            .iter()
            .map(|f| {
                let mut reader = hound::WavReader::open(&f.path).unwrap();
                reader
                    .samples::<i32>()
                    .map(|sample| sample.unwrap().unsigned_abs())
                    .max()
                    .unwrap()
            })
            .collect();
        assert!(
            peaks[0] > 1000 && peaks[1] > 2 * peaks[0] && peaks[1] < 4 * peaks[0],
            "{peaks:?}"
        );
        assert!(peaks[2] < peaks[0] / 100, "{peaks:?}");
    }

    #[test]
    fn partial_export_reviews_waveform_boundaries_without_replacing_recorded_credits() {
        use auris_session::prelude::Ticks;
        let lang = super::Language::Japanese;
        let mut project = Project::new("Review", 48000.0);
        let track = project.add_singer_track("Lead", "preview");
        let beat = Ticks::QUARTER;
        project
            .add_midi_clip(track, "Song", Ticks::ZERO, beat * 16)
            .unwrap();
        let frames = project.tempo_map.ticks_to_samples(beat * 4, 48000.0).raw();
        let source = project.add_audio_source(
            "Take",
            serde_json::from_value(serde_json::json!({"inside":"Audio/take.wav"})).unwrap(),
            frames,
            48000.0,
            1,
        );
        let singer = project.tracks[0].kind.as_singer_mut().unwrap();
        singer.voice = Some(
            serde_json::from_value(
                serde_json::json!({"path":{"inside":"Voice/current"},"name":"New voice"}),
            )
            .unwrap(),
        );
        singer.take = Some(
            serde_json::from_value(serde_json::json!({"source":source,"fingerprint":1,"seed":2}))
                .unwrap(),
        );
        let evidence = singer
            .take
            .as_mut()
            .unwrap()
            .provenance
            .get_or_insert_with(Default::default);
        evidence.identity.backend = "voicevox".into();
        evidence
            .settings
            .insert("voicevox_style_name".into(), "Old voice / Style".into());
        project.loop_region = Some((beat * 4, beat * 8));
        let review = super::take_review(&project, AudioExportTarget::Cycle, lang);
        assert_eq!(review.len(), 2);
        assert!(review[0].contains("Old voice") && review[0].contains("New voice"));
        let draft = super::credit_draft(credit_tracks(&project, AudioExportTarget::Cycle)).unwrap();
        assert_eq!(draft.lines, ["VOICEVOX:Old voice"]);
        project
            .sections
            .set_point(Ticks::ZERO, Some("Intro".into()));
        project.sections.set_point(beat * 4, Some("Verse".into()));
        assert_eq!(
            super::section_text(&project, super::AudioExportFormat::Flac, lang),
            "Intro.flac
VOICEVOX:Old voice"
        );
        let current = project.tracks[0]
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap();
        current.speaker = Some("Old voice / Style".into());
        assert!(super::take_review(&project, AudioExportTarget::Mix, lang).is_empty());
        assert!(
            super::CreditDraft::archive(&project, lang)
                .unwrap()
                .archive_notes
                .is_empty()
        );
        project.tracks[0]
            .kind
            .as_singer_mut()
            .unwrap()
            .voice
            .as_mut()
            .unwrap()
            .speaker = Some("Old voice / Another".into());
        let comparison = super::take_review(&project, AudioExportTarget::Mix, lang);
        assert!(
            comparison[0].contains("Old voice / Style")
                && comparison[0].contains("Old voice / Another")
        );
        project.loop_region = Some((beat * 3, beat * 8));
        assert_eq!(
            super::take_review(&project, AudioExportTarget::Cycle, lang).len(),
            1
        );
        project
            .sections
            .set_point(Ticks::ZERO, Some("Intro".into()));
        project.sections.set_point(beat * 8, Some("Outro".into()));
        let review = super::take_review(&project, AudioExportTarget::Sections, lang);
        assert!(review[1].contains("Outro") && !review[1].contains("Intro"));
        project.tracks[0].mixer.mute = true;
        assert!(super::take_review(&project, AudioExportTarget::Sections, lang).is_empty());
        // The ZIP still contains this muted take. Show the style change in the
        // review, but never substitute the new selection in the attribution.
        let archive = super::CreditDraft::archive(&project, lang).unwrap();
        assert_eq!(archive.archive_notes.len(), 1);
        let note = &archive.archive_notes[0];
        assert!(note.starts_with("1 · Lead"));
        assert!(note.contains("Old voice / Style") && note.contains("Old voice / Another"));
        assert!(note.contains(super::Key::ExportSelectedVoice.get(lang)));
        assert_eq!(archive.lines, ["VOICEVOX:Old voice"]);
        assert!(!archive.track_text(lang).contains("Another"));
    }

    #[test]
    fn imported_audio_credits_deduplicate_and_respect_export_scope() {
        use auris_session::prelude::Ticks;
        let mut project = Project::new("Credits", 48000.0);
        let track = project.add_audio_track("Rain");
        let source = project.add_audio_source(
            "Rain",
            serde_json::from_value(serde_json::json!({"inside":"Audio/rain.wav"})).unwrap(),
            48000,
            48000.0,
            1,
        );
        project.add_audio_clip(track, source, Ticks::ZERO).unwrap();
        project
            .add_audio_clip(track, source, Ticks::QUARTER)
            .unwrap();
        assert!(super::CreditDraft::archive(&project, super::Language::English).is_none());
        project
            .audio_sources
            .get_mut(&source)
            .unwrap()
            .provenance
            .extend([
                (
                    "source_url".into(),
                    "https://example.org/file?secret".into(),
                ),
                (
                    "source_page".into(),
                    "https://example.org/page#fragment".into(),
                ),
                ("attribution".into(), "Test\nAuthor".into()),
                ("license".into(), "CC0".into()),
            ]);
        let export = |p: &Project, target| super::CreditDraft::collect(p, Some(target));
        let draft = export(&project, AudioExportTarget::Mix).unwrap();
        assert_eq!(draft.audio.len(), 1);
        assert_eq!(
            draft.audio.first().unwrap().text(super::Language::English),
            "Rain · Test Author · CC0 · https://example.org/page"
        );
        project.loop_region = Some((Ticks::QUARTER * 8, Ticks::QUARTER * 9));
        assert!(export(&project, AudioExportTarget::Cycle).is_none());
        project.loop_region = Some((Ticks::ZERO, Ticks::QUARTER));
        assert!(export(&project, AudioExportTarget::Cycle).is_some());
        project.add_audio_track("Other");
        project.tracks[1].mixer.solo = true;
        assert!(export(&project, AudioExportTarget::Mix).is_none());
        assert!(export(&project, AudioExportTarget::Stems).is_some());
        project.tracks[0].mixer.mute = true;
        assert!(export(&project, AudioExportTarget::Stems).is_none());
        let meta = &mut project.audio_sources.get_mut(&source).unwrap().provenance;
        meta.remove("license");
        meta.remove("source_page");
        let draft = super::CreditDraft::archive(&project, super::Language::English).unwrap();
        let ja = super::Language::Japanese;
        let text = draft.audio.first().unwrap().text(ja);
        assert!(text.contains(super::Key::AgentAudioNoLicense.get(ja)));
        assert!(text.ends_with("https://example.org/file"));
    }

    #[test]
    fn section_credits_skip_gaps_and_count_a_later_use_of_the_same_source() {
        use auris_session::prelude::Ticks;
        let mut project = Project::new("Sections", 48000.0);
        let track = project.add_audio_track("Rain");
        let source = project.add_audio_source(
            "Rain",
            serde_json::from_value(serde_json::json!({"inside":"Audio/rain.wav"})).unwrap(),
            48000,
            48000.0,
            1,
        );
        project
            .audio_sources
            .get_mut(&source)
            .unwrap()
            .provenance
            .insert("source_url".into(), "https://example.org/rain".into());
        let beat = Ticks::QUARTER;
        project.add_audio_clip(track, source, beat * 4).unwrap();
        let duration =
            project.audio_clip_sounding_ticks(&project.tracks[0].kind.as_audio().unwrap().clips[0]);
        let next = beat * 4 + duration;
        project.sections.set_point(Ticks::ZERO, Some("A".into()));
        project.sections.set_point(beat * 4, None);
        project.sections.set_point(next, Some("B".into()));
        // Extend the project beyond B without adding another attributed source.
        let notes = project.add_singer_track("Lead", "preview");
        project
            .add_midi_clip(notes, "Song", Ticks::ZERO, next + beat * 8)
            .unwrap();
        let sections =
            |p: &Project| super::CreditDraft::collect(p, Some(AudioExportTarget::Sections));
        assert!(sections(&project).is_none());
        assert!(super::CreditDraft::archive(&project, super::Language::English).is_some());
        assert!(super::CreditDraft::collect(&project, Some(AudioExportTarget::Mix)).is_some());
        project.add_audio_clip(track, source, next + beat).unwrap();
        assert_eq!(sections(&project).unwrap().audio.len(), 1);
        project
            .add_audio_clip(track, source, beat * 4 - Ticks(1))
            .unwrap();
        assert_eq!(sections(&project).unwrap().audio.len(), 1);
        project.sections.set_point(next, Some("A".into()));
        let text = super::section_text(
            &project,
            super::AudioExportFormat::Flac,
            super::Language::English,
        );
        assert!(
            text.starts_with("A 1.flac\n") && text.contains("\n\nA 2.flac\n"),
            "{text}"
        );
        assert_eq!(text.matches("https://example.org/rain").count(), 2);
        project.tracks[0].mixer.mute = true;
        assert!(
            super::section_text(
                &project,
                super::AudioExportFormat::Flac,
                super::Language::English
            )
            .is_empty()
        );
    }

    #[test]
    fn export_warnings_follow_chased_notes_repeats_and_unnamed_gaps() {
        use super::AudioExportTarget::{Cycle, Mix, Sections, Stems};
        use auris_session::{
            Session, SessionOptions,
            prelude::{Note, SAMPLER_ID, Ticks},
        };
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let bar = Ticks::QUARTER * 4;
        let track = session.add_instrument_track("Missing", SAMPLER_ID).unwrap();
        let clip = session
            .add_midi_clip(track, "Offset", bar, bar * 4)
            .unwrap();
        session.add_note(clip, Note::new(60, bar, bar * 2)).unwrap();
        // The note sounds on [2, 4), then on [6, 7) in the truncated repeat.
        session.set_clip_loop(clip, bar * 6).unwrap();
        for (start, end, count) in [(0, 2, 0), (3, 4, 1), (4, 6, 0), (6, 7, 1), (7, 8, 0)] {
            session.set_loop_region(bar * start, bar * end);
            assert_eq!(
                Cycle.silent_tracks(&session, Some(44_100)).len(),
                count,
                "{start}..{end}"
            );
        }
        session.set_section(Ticks::ZERO, Some("A".into()));
        session.set_section(bar * 2, None);
        session.set_section(bar * 4, Some("B".into()));
        session.set_section(bar * 6, None);
        assert!(Sections.silent_tracks(&session, None).is_empty());
        assert_eq!(Mix.silent_tracks(&session, None).len(), 1);
        assert_eq!(Stems.silent_tracks(&session, None).len(), 1);
        session.set_section(bar * 3, Some("C".into()));
        assert_eq!(Sections.silent_tracks(&session, None).len(), 1);
        session.set_clip_muted(clip, true).unwrap();
        assert!(Sections.silent_tracks(&session, None).is_empty());
    }

    #[test]
    fn export_warnings_follow_solo_routing_but_stems_ignore_solo() {
        use super::AudioExportTarget::{Cycle, Mix, Sections, Stems};
        use auris_session::{
            Session, SessionOptions,
            prelude::{Destination, Note, SAMPLER_ID, Ticks},
        };
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let bus = session.add_bus_track("Group");
        let inside = session.add_instrument_track("Inside", SAMPLER_ID).unwrap();
        let outside = session.add_instrument_track("Outside", SAMPLER_ID).unwrap();
        session
            .set_track_output(inside, Destination::Bus(bus))
            .unwrap();
        for id in [inside, outside] {
            let clip = session
                .add_midi_clip(id, "Test", Ticks::ZERO, Ticks::QUARTER)
                .unwrap();
            session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
        }
        session.set_loop_region(Ticks::ZERO, Ticks::QUARTER);
        session.set_section(Ticks::ZERO, Some("Intro".into()));
        assert_eq!(Mix.silent_tracks(&session, None).len(), 2);
        session.set_track_solo(bus, true).unwrap();
        for target in [Mix, Cycle, Sections] {
            let warnings = target.silent_tracks(&session, None);
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0].track, inside);
        }
        assert_eq!(Stems.silent_tracks(&session, None).len(), 2);
        session.set_track_mute(inside, true).unwrap();
        assert!(Mix.silent_tracks(&session, None).is_empty());
        let stems = Stems.silent_tracks(&session, None);
        assert_eq!(stems.len(), 1);
        assert_eq!(stems[0].track, outside);
    }

    #[test]
    fn export_credits_follow_solo_except_when_writing_separate_stems() {
        let mut project = Project::new("Credits", 48_000.0);
        let lead = project.add_singer_track("Lead", "preview");
        let harmony = project.add_singer_track("Harmony", "preview");
        let muted = project.add_singer_track("Muted", "preview");
        project.add_audio_track("Drums");
        project
            .tracks
            .iter_mut()
            .find(|t| t.id == muted)
            .unwrap()
            .mixer
            .mute = true;
        let ids = |p: &Project, target| credit_tracks(p, target).map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(&project, AudioExportTarget::Mix), [lead, harmony]);
        project
            .tracks
            .iter_mut()
            .find(|t| t.id == lead)
            .unwrap()
            .mixer
            .solo = true;
        for target in [
            AudioExportTarget::Mix,
            AudioExportTarget::Cycle,
            AudioExportTarget::Sections,
        ] {
            assert_eq!(ids(&project, target), [lead]);
        }
        assert_eq!(ids(&project, AudioExportTarget::Stems), [lead, harmony]);
    }

    #[test]
    fn stem_credit_names_include_instrument_collisions_and_recorded_singers() {
        let mut project = Project::new("Stems", 48000.0);
        project.add_audio_track("Lead");
        project.add_singer_track("Lead", "preview");
        project.add_singer_track("Lead", "preview");
        project.add_singer_track("Lead", "preview");
        project.tracks[0].mixer.solo = true;
        project.tracks[2].mixer.mute = true;
        for track in &mut project.tracks[1..] {
            let singer = track.kind.as_singer_mut().unwrap();
            singer.take = Some(
                serde_json::from_value(serde_json::json!({"source":11,"fingerprint":1,"seed":2}))
                    .unwrap(),
            );
            let evidence = singer
                .take
                .as_mut()
                .unwrap()
                .provenance
                .get_or_insert_with(Default::default);
            evidence.identity.backend = "voicevox".into();
            evidence
                .settings
                .insert("voicevox_style_name".into(), "Singer / Style".into());
        }
        let mut draft =
            super::credit_draft(credit_tracks(&project, AudioExportTarget::Stems)).unwrap();
        draft.record_stems(&project, super::AudioExportFormat::Flac);
        assert_eq!(draft.lines, ["VOICEVOX:Singer"]);
        assert_eq!(
            draft.by_track,
            [
                (
                    "Lead 2.flac".to_string(),
                    Some("VOICEVOX:Singer".to_string())
                ),
                (
                    "Lead 3.flac".to_string(),
                    Some("VOICEVOX:Singer".to_string())
                )
            ]
        );
    }

    #[test]
    fn credit_copy_excludes_preview_and_flags_unidentified_takes() {
        let mut project = Project::new("Credits", 48_000.0);
        project.add_singer_track("Legacy", "preview");
        project.add_singer_track("Preview", "preview");
        project.add_singer_track("Lead", "preview");
        for index in [0, 2] {
            let singer = project.tracks[index].kind.as_singer_mut().unwrap();
            singer.take = Some(
                serde_json::from_value(serde_json::json!({
                    "source":11,"fingerprint":1,"seed":2
                }))
                .unwrap(),
            );
        }
        let take = project.tracks[2]
            .kind
            .as_singer_mut()
            .unwrap()
            .take
            .as_mut()
            .unwrap();
        let evidence = take.provenance.get_or_insert_with(Default::default);
        evidence.identity.backend = "voicevox".into();
        evidence
            .settings
            .insert("voicevox_style_name".into(), "Singer / Style".into());
        let super::CreditDraft { lines, unknown, .. } =
            super::credit_draft(credit_tracks(&project, AudioExportTarget::Mix)).unwrap();
        assert_eq!(unknown, ["Legacy"]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].ends_with(":Singer"));
        project.tracks[0].mixer.mute = true;
        project.tracks[1].mixer.solo = true;
        assert!(super::credit_draft(credit_tracks(&project, AudioExportTarget::Mix)).is_none());
        let archive = super::CreditDraft::archive(&project, super::Language::English).unwrap();
        project.tracks.clear();
        assert_eq!(
            archive.track_text(super::Language::English),
            "1 · Legacy — Check singer manually\n3 · Lead — VOICEVOX:Singer"
        );
        assert!(super::CreditDraft::archive(&project, super::Language::English).is_none());
        assert_eq!(archive.lines, lines);
        assert_eq!(archive.unknown, unknown);
    }

    #[test]
    fn export_preserves_rendered_voice_without_a_current_model() {
        let mut singer: auris_session::prelude::SingerTrack =
            serde_json::from_value(serde_json::json!({
                "instrument_id":"preview", "clips":[],
                "take":{"source":11,"fingerprint":1,"seed":2}
            }))
            .unwrap();
        assert_eq!(rendered_voicevox_credit(&singer), None);
        let take = singer.take.as_mut().unwrap();
        take.provenance = Some(Default::default());
        let evidence = take.provenance.as_mut().unwrap();
        evidence.identity.backend = "voicevox".into();
        evidence
            .settings
            .insert("voicevox_style_name".into(), "四国めたん / ノーマル".into());
        assert_eq!(rendered_voicevox_credit(&singer), Some("四国めたん"));
        let lang = super::Language::Japanese;
        let note = super::take_voice_note(&singer, lang).unwrap();
        assert!(note.contains("四国めたん / ノーマル"));
        assert!(!note.contains(super::Key::ExportSelectedVoice.get(lang)));
        singer.take = None;
        assert_eq!(super::take_voice_note(&singer, lang), None);
    }

    #[test]
    fn export_credits_use_frozen_local_names_without_a_voice_library() {
        let mut singer: auris_session::prelude::SingerTrack =
            serde_json::from_value(serde_json::json!({
                "instrument_id":"preview","clips":[],"take":{"source":11,"fingerprint":1,"seed":2}
            }))
            .unwrap();
        for (backend, key) in [("diffsinger", "DiffSinger"), ("leapsinger", "LeapSinger")] {
            let evidence = singer
                .take
                .as_mut()
                .unwrap()
                .provenance
                .insert(Default::default());
            evidence.identity.backend = backend.into();
            evidence
                .settings
                .insert("voice_display_name".into(), "Lead".into());
            evidence
                .settings
                .insert("voice_speaker_name".into(), "Soft".into());
            assert_eq!(
                super::rendered_credit(&singer),
                Some((key, "Lead (Soft)".into()))
            );
            let evidence = singer.take.as_mut().unwrap().provenance.as_mut().unwrap();
            evidence
                .settings
                .insert("voice_speaker_name".into(), "bad\nlabel".into());
            assert_eq!(super::rendered_credit(&singer), Some((key, "Lead".into())));
        }
    }

    #[test]
    fn voicevox_credit_uses_the_character_across_styles() {
        for label in [
            "ずんだもん / ノーマル",
            "ずんだもん / あまあま (3001)",
            "ずんだもん",
        ] {
            assert_eq!(voicevox_credit_name(label), "ずんだもん");
        }
        assert_eq!(voicevox_credit_name("Legacy/Custom"), "Legacy/Custom");
    }
}
