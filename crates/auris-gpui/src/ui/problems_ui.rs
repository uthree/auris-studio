//! Score diagnostic text and controls shared by both GPUI editors.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::{
    lint::{Diagnostic, Fix, LintReport, Rule, Severity, SilenceCause},
    prelude::{ClipId, Project, midi_name},
};
use gpui::{Div, div, prelude::*};

fn number(value: f32) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

pub(crate) struct Problems<'a> {
    pub(crate) project: &'a Project,
    pub(crate) language: Language,
}

impl Problems<'_> {
    fn t(&self, key: Key) -> &'static str {
        key.get(self.language)
    }

    fn lint_clip_label(&self, clip: ClipId) -> String {
        let name = self
            .project
            .midi_clip(clip)
            .map(|(_, c)| &c.name)
            .or_else(|| self.project.audio_clip(clip).map(|c| &c.name));
        match name {
            Some(name) if !name.is_empty() => format!("“{name}”"),
            Some(_) => self.t(Key::ProblemsThisClip).to_string(),
            None => self.t(Key::ProblemsDeleted).to_string(),
        }
    }

    pub(crate) fn summary(&self, report: &LintReport) -> String {
        let (errors, warnings, infos) = report.counts();
        self.t(Key::ProblemsSummary)
            .replace("{errors}", &errors.to_string())
            .replace("{warnings}", &warnings.to_string())
            .replace("{infos}", &infos.to_string())
    }

    pub(crate) fn severity(&self, diagnostic: &Diagnostic) -> &'static str {
        let severity = match diagnostic.severity {
            Severity::Error => Key::LintSeverityError,
            Severity::Warning => Key::LintSeverityWarning,
            Severity::Info => Key::LintSeverityInfo,
        };
        self.t(severity)
    }

    pub(crate) fn message(&self, diagnostic: &Diagnostic) -> Div {
        div()
            .min_w_0()
            .whitespace_normal()
            .child(self.lint_message(diagnostic))
    }

    /// One problem, said in the interface language.
    pub(crate) fn lint_message(&self, diagnostic: &Diagnostic) -> String {
        let key = match diagnostic.rule {
            Rule::CrowdedOnset => Key::LintCrowdedOnset,
            Rule::DenseNotes => Key::LintDenseNotes,
            Rule::HarshInterval => Key::LintHarshInterval,
            Rule::MuddyLowInterval => Key::LintMuddyLowInterval,
            Rule::OutOfKey => Key::LintOutOfKey,
            Rule::AvoidNote => Key::LintAvoidNote,
            Rule::MissingChord => Key::LintMissingChord,
            Rule::SingerOverlap => Key::LintSingerOverlap,
            Rule::MissingLyric if diagnostic.pitches.is_empty() => Key::LintMissingLyricClip,
            Rule::MissingLyric => Key::LintMissingLyric,
            Rule::LongLyricLine if diagnostic.severity == Severity::Info => {
                Key::LintLongLyricLinePortrait
            }
            Rule::LongLyricLine => Key::LintLongLyricLine,
            Rule::PitchMismatch => Key::LintPitchMismatch,
            Rule::SilentNote => Key::LintSilentNote,
            Rule::Unpitched if diagnostic.pitches.is_empty() => Key::LintUnpitchedTrack,
            Rule::Unpitched => Key::LintUnpitched,
            Rule::PhaseCancellation => Key::LintPhaseCancellation,
            Rule::DuplicateNote => Key::LintDuplicateNote,
            Rule::OverlappingClips => Key::LintOverlappingClips,
            Rule::InaudibleVelocity => Key::LintInaudibleVelocity,
            Rule::ExtremePitch => Key::LintExtremePitch,
            Rule::TightStrum => Key::LintTightStrum,
            Rule::ImpossibleDrumHit if diagnostic.value.unwrap_or_default() <= 0.0 => {
                Key::LintImpossibleHiHat
            }
            Rule::ImpossibleDrumHit => Key::LintImpossibleDrumHit,
            Rule::NoBreath => Key::LintNoBreath,
            Rule::UnfrettableChord => Key::LintUnfrettableChord,
            Rule::GuitarPositionJump => Key::LintGuitarPositionJump,
            Rule::Clipping => Key::LintClipping,
            Rule::TooLoud => Key::LintTooLoud,
            Rule::TooQuiet => Key::LintTooQuiet,
            Rule::OffTargetLoudness
                if diagnostic.value.unwrap_or_default() < diagnostic.limit.unwrap_or_default() =>
            {
                Key::LintOffTargetQuiet
            }
            Rule::OffTargetLoudness => Key::LintOffTargetLoud,
            Rule::SilentTrack => match diagnostic.cause {
                Some(SilenceCause::MissingSoundfont) => Key::LintSilentTrackNoSoundFont,
                Some(SilenceCause::MissingSample) => Key::LintSilentTrackNoSample,
                Some(SilenceCause::MissingInstrument) => Key::LintSilentTrackNoInstrument,
                None => Key::LintSilentTrack,
            },
        };
        let pitches = diagnostic
            .pitches
            .iter()
            .map(|pitch| midi_name(i32::from(*pitch)))
            .collect::<Vec<_>>()
            .join("・");
        let value = match diagnostic.rule {
            Rule::InaudibleVelocity => format!("{:.2}", diagnostic.value.unwrap_or_default()),
            Rule::PitchMismatch => format!("{:+.0}", diagnostic.value.unwrap_or_default()),
            Rule::Unpitched | Rule::PhaseCancellation | Rule::LongLyricLine => {
                format!("{:.0}", diagnostic.value.unwrap_or_default())
            }
            _ => number(diagnostic.value.unwrap_or_default()),
        };
        let clips = diagnostic
            .clips
            .iter()
            .map(|clip| self.lint_clip_label(*clip))
            .collect::<Vec<_>>()
            .join("・");
        self.t(key)
            .replace("{pitches}", &pitches)
            .replace("{clips}", &clips)
            .replace("{value}", &value)
            .replace("{limit}", &number(diagnostic.limit.unwrap_or_default()))
    }

    /// The fix, said as the button's tooltip and the menu row.
    pub(crate) fn lint_fix_label(&self, fix: &Fix) -> String {
        match fix {
            Fix::RemoveNotes { .. } => self.t(Key::LintFixRemove).into(),
            Fix::TrimNotes { .. } => self.t(Key::LintFixTrim).into(),
            Fix::SetPitches { pitches, .. } => self.t(Key::LintFixPitch).replace(
                "{pitch}",
                &pitches
                    .iter()
                    .map(|(_, pitch)| midi_name(i32::from(*pitch)))
                    .collect::<Vec<_>>()
                    .join("・"),
            ),
            Fix::SetVelocity { .. } => self.t(Key::LintFixVelocity).into(),
            Fix::ResetFader { .. } => self.t(Key::LintFixFader).into(),
            Fix::NormalizeMix => self.t(Key::LintFixNormalize).into(),
            Fix::TrimClip { .. } => self.t(Key::LintFixTrimClip).into(),
            Fix::Crossfade { .. } => self.t(Key::LintFixCrossfade).into(),
            Fix::SetChords { chords, .. } => {
                let harmony = &self.project.harmony;
                let names = chords
                    .iter()
                    .map(|(at, numeral)| numeral.name_in(harmony.key_at(*at)))
                    .collect::<Vec<_>>()
                    .join(" | ");
                self.t(Key::LintFixChords).replace("{chords}", &names)
            }
        }
    }

    /// Where a problem is: its track, or the mix, and its bar.
    pub(crate) fn lint_location(&self, diagnostic: &Diagnostic) -> String {
        let project = self.project;
        let place = diagnostic
            .track
            .and_then(|track| project.track(track))
            .map_or_else(
                || match diagnostic.rule {
                    Rule::LongLyricLine => self.t(Key::ProblemsLyrics).to_string(),
                    _ => self.t(Key::ProblemsMix).to_string(),
                },
                |t| t.name.clone(),
            );
        let bar = project.signatures.bar_of(diagnostic.start);
        format!(
            "{place} · {}",
            self.t(Key::ProblemsLocation)
                .replace("{bar}", &bar.to_string())
        )
    }
}
