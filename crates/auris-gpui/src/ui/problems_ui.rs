//! Score diagnostic text and controls shared by both GPUI editors.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::{
    Session, SessionError,
    lint::{Diagnostic, Fix, LintReport, LintScope, LintSuppression, Rule, Severity, SilenceCause},
    prelude::{ClipId, Project, midi_name},
    session::NormalizeJob,
};
use gpui::{Div, div, prelude::*};

#[allow(dead_code)]
/// How long the document must hold still after an edit before the song is rendered.
pub const AUDIO_DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(4);

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Drive detached measurements in both Problems panels. The editor owns the cancellation
/// token, so closing a song or replacing a run also discards its queued completion.
pub(crate) fn normalize<T: 'static>(
    cx: &mut gpui::Context<T>,
    mut job: NormalizeJob,
    cancel: Arc<AtomicBool>,
    session: impl for<'a> Fn(&'a mut T, &Arc<AtomicBool>) -> Option<&'a mut Session> + 'static,
    finish: impl Fn(&mut T, Result<(), SessionError>, &mut gpui::Context<T>) + 'static,
) {
    cx.spawn(async move |view, cx| {
        loop {
            let flag = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&flag) })
                .await;
            let next = view.update(cx, |view, cx| {
                let live = session(view, &cancel)?;
                let step = result
                    .and_then(|measurement| live.continue_lint_normalization(measurement, &cancel));
                match step {
                    Ok(Some(next)) => Some(next),
                    done => {
                        if !cancel.load(Ordering::Relaxed) {
                            finish(view, done.map(|_| ()), cx);
                        } else {
                            finish(view, Err(SessionError::LintStale), cx);
                        }
                        None
                    }
                }
            });
            let Ok(Some(next)) = next else { break };
            job = next;
        }
    })
    .detach();
}

/// Both editors focus the first affected clip, selecting only notes belonging to it.
pub(crate) fn note_selection(
    diagnostic: &Diagnostic,
) -> Option<(ClipId, std::collections::BTreeSet<usize>)> {
    let clip = diagnostic.notes.first()?.clip;
    let indices = diagnostic
        .notes
        .iter()
        .filter(|n| n.clip == clip)
        .map(|n| n.index)
        .collect();
    Some((clip, indices))
}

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

pub(crate) enum AudioStatus {
    Failed,
    Pending,
    Measured,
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

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn agent_prompt(&self, diagnostic: &Diagnostic) -> String {
        self.t(Key::ProblemsAgentPrompt)
            .replace("{problem}", &self.lint_message(diagnostic))
            .replace("{where}", &self.lint_location(diagnostic))
            .replace("{rule}", diagnostic.rule.name())
            .replace("{id}", &diagnostic.id())
            .replace("{start}", &diagnostic.start.raw().to_string())
            .replace("{end}", &diagnostic.end.raw().to_string())
    }

    pub(crate) fn audio_status(
        &self,
        report: &LintReport,
        running: bool,
        error: Option<&str>,
        hosted: bool,
    ) -> (String, AudioStatus) {
        if running {
            return (
                self.t(Key::ProblemsAnalyzing).to_owned(),
                AudioStatus::Measured,
            );
        }
        if let Some(error) = error {
            return (
                self.t(Key::ProblemsAudioFailed).replace("{error}", error),
                AudioStatus::Failed,
            );
        }
        if let Some(summary) = &report.audio {
            let line = match summary.integrated_lufs {
                Some(lufs) => self
                    .t(Key::ProblemsAudioSummary)
                    .replace("{lufs}", &format!("{lufs:.1}"))
                    .replace("{peak}", &format!("{:.1}", summary.peak_db)),
                None => self.t(Key::ProblemsAudioSilent).to_owned(),
            };
            return (line, AudioStatus::Measured);
        }
        let key = if hosted {
            Key::ProblemsHostedManual
        } else {
            Key::ProblemsAudioPending
        };
        (self.t(key).to_owned(), AudioStatus::Pending)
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
    /// A rule's short name, in the interface language.
    pub(crate) fn lint_rule_name(&self, rule: Rule) -> &'static str {
        self.t(match rule {
            Rule::CrowdedOnset => Key::LintNameCrowdedOnset,
            Rule::DenseNotes => Key::LintNameDenseNotes,
            Rule::HarshInterval => Key::LintNameHarshInterval,
            Rule::MuddyLowInterval => Key::LintNameMuddyLowInterval,
            Rule::OutOfKey => Key::LintNameOutOfKey,
            Rule::AvoidNote => Key::LintNameAvoidNote,
            Rule::MissingChord => Key::LintNameMissingChord,
            Rule::SingerOverlap => Key::LintNameSingerOverlap,
            Rule::MissingLyric => Key::LintNameMissingLyric,
            Rule::LongLyricLine => Key::LintNameLongLyricLine,
            Rule::PitchMismatch => Key::LintNamePitchMismatch,
            Rule::Unpitched => Key::LintNameUnpitched,
            Rule::PhaseCancellation => Key::LintNamePhaseCancellation,
            Rule::DuplicateNote => Key::LintNameDuplicateNote,
            Rule::OverlappingClips => Key::LintNameOverlappingClips,
            Rule::InaudibleVelocity => Key::LintNameInaudibleVelocity,
            Rule::ExtremePitch => Key::LintNameExtremePitch,
            Rule::TightStrum => Key::LintNameTightStrum,
            Rule::ImpossibleDrumHit => Key::LintNameImpossibleDrumHit,
            Rule::NoBreath => Key::LintNameNoBreath,
            Rule::UnfrettableChord => Key::LintNameUnfrettableChord,
            Rule::GuitarPositionJump => Key::LintNameGuitarPositionJump,
            Rule::Clipping => Key::LintNameClipping,
            Rule::TooLoud => Key::LintNameTooLoud,
            Rule::TooQuiet => Key::LintNameTooQuiet,
            Rule::OffTargetLoudness => Key::LintNameOffTargetLoudness,
            Rule::SilentTrack => Key::LintNameSilentTrack,
            Rule::SilentNote => Key::LintNameSilentNote,
        })
    }

    fn lint_track_label(&self, track: auris_session::prelude::TrackId) -> String {
        self.project.track(track).map_or_else(
            || self.t(Key::ProblemsDeleted).to_string(),
            |t| t.name.clone(),
        )
    }

    /// Every way of ignoring `diagnostic`, narrowest last within each kind: this rule
    /// everywhere, on its track, in its clip, in its section, then every rule on the same three.
    pub(crate) fn lint_ignore_options(
        &self,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, LintSuppression)> {
        let rule_name = self.lint_rule_name(diagnostic.rule);
        let wire = Some(diagnostic.rule.name().to_string());
        let project = self.project;
        let mut clips: Vec<_> = diagnostic.notes.iter().map(|note| note.clip).collect();
        clips.extend(&diagnostic.clips);
        clips.dedup();
        let clip = (clips.len() == 1).then(|| clips[0]);
        let section = project
            .sections
            .section_at(diagnostic.start)
            .map(|(label, _)| label.to_string());
        let rule = |key: Key| self.t(key).replace("{rule}", rule_name);
        let mut options = vec![(
            rule(Key::ProblemsIgnoreRuleEverywhere),
            LintSuppression {
                rule: wire.clone(),
                scope: LintScope::Song,
                reason: String::new(),
            },
        )];
        let mut wide = Vec::new();
        if let Some(track) = diagnostic.track {
            let name = self.lint_track_label(track);
            options.push((
                rule(Key::ProblemsIgnoreRuleTrack).replace("{track}", &name),
                LintSuppression {
                    rule: wire.clone(),
                    scope: LintScope::Track { track },
                    reason: String::new(),
                },
            ));
            wide.push((
                self.t(Key::ProblemsIgnoreTrack).replace("{track}", &name),
                LintSuppression {
                    rule: None,
                    scope: LintScope::Track { track },
                    reason: String::new(),
                },
            ));
        }
        if let Some(clip) = clip {
            let name = self.lint_clip_label(clip);
            options.push((
                rule(Key::ProblemsIgnoreRuleClip).replace("{clip}", &name),
                LintSuppression {
                    rule: wire.clone(),
                    scope: LintScope::Clip { clip },
                    reason: String::new(),
                },
            ));
            wide.push((
                self.t(Key::ProblemsIgnoreClip).replace("{clip}", &name),
                LintSuppression {
                    rule: None,
                    scope: LintScope::Clip { clip },
                    reason: String::new(),
                },
            ));
        }
        if let Some(label) = section {
            options.push((
                rule(Key::ProblemsIgnoreRuleSection).replace("{section}", &label),
                LintSuppression {
                    rule: wire,
                    scope: LintScope::Section {
                        label: label.clone(),
                    },
                    reason: String::new(),
                },
            ));
            wide.push((
                self.t(Key::ProblemsIgnoreSection)
                    .replace("{section}", &label),
                LintSuppression {
                    rule: None,
                    scope: LintScope::Section { label },
                    reason: String::new(),
                },
            ));
        }
        options.extend(wide);
        options
    }

    /// One ignore rule, said as a row of the list.
    pub(crate) fn lint_suppression_label(&self, suppression: &LintSuppression) -> String {
        let rule = match suppression.rule.as_deref() {
            None => self.t(Key::ProblemsEveryRule).to_string(),
            Some(name) => Rule::ALL
                .iter()
                .find(|rule| rule.name() == name)
                .map_or_else(
                    || name.to_string(),
                    |rule| self.lint_rule_name(*rule).into(),
                ),
        };
        let scope = match &suppression.scope {
            LintScope::Song => self.t(Key::ProblemsScopeSong).to_string(),
            LintScope::Track { track } => self
                .t(Key::ProblemsScopeTrack)
                .replace("{track}", &self.lint_track_label(*track)),
            LintScope::Clip { clip } => self
                .t(Key::ProblemsScopeClip)
                .replace("{clip}", &self.lint_clip_label(*clip)),
            LintScope::Section { label } => self
                .t(Key::ProblemsScopeSection)
                .replace("{section}", label),
        };
        format!("{rule}: {scope}")
    }
}
