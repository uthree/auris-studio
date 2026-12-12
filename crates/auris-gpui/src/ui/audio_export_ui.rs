//! Choices and labels shared by the desktop and mobile audio export forms.

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{
    AudioExportFormat, AudioPreferences, ExportNormalize, ExportPreferences, Mp3Bitrate,
    OfflineOptions, Project, VorbisQuality, WavBitDepth,
};
use auris_session::{RenderJob, stem_tracks};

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

impl AudioExportTarget {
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
    pub(crate) fn file_name(self, title: &str, format: AudioExportFormat) -> String {
        let ext = format.extension();
        if self == Self::Cycle {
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
