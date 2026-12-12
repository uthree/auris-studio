//! A sound check belongs to one editor, even if another song has the same revision.
use super::Editor;
use auris_session::{
    SessionError,
    lint::{AudioLintJob, AudioLintResult},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct State {
    running: Option<(u64, Arc<AtomicBool>)>,
    error: Option<(u64, String)>,
}

impl State {
    pub(super) fn carry(&mut self, before: u64, after: u64) {
        if let Some((revision, _)) = &mut self.running
            && *revision == before
        {
            *revision = after;
        }
    }

    fn cancel(&mut self) {
        if let Some((_, flag)) = self.running.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Editor {
    pub(crate) fn cancel_stale_check(&mut self) {
        if self
            .audio_check
            .running
            .as_ref()
            .is_some_and(|(rev, _)| *rev != self.session.revision())
        {
            self.audio_check.cancel();
        }
    }

    pub(crate) fn check_status(&mut self) -> (bool, Option<String>) {
        self.cancel_stale_check();
        (
            self.audio_check.running.is_some(),
            self.audio_check
                .error
                .as_ref()
                .filter(|(rev, _)| *rev == self.session.revision())
                .map(|(_, message)| message.clone()),
        )
    }

    pub(crate) fn toggle_audio_check(&mut self) -> Option<(AudioLintJob, Arc<AtomicBool>)> {
        if self.audio_check.running.is_some() {
            self.audio_check.cancel();
            return None;
        }
        let job = self.session.audio_lint_job();
        let flag = Arc::new(AtomicBool::new(false));
        self.audio_check.running = Some((job.revision(), flag.clone()));
        self.audio_check.error = None;
        Some((job, flag))
    }

    pub(crate) fn finish_audio_check(
        &mut self,
        flag: &Arc<AtomicBool>,
        result: Result<AudioLintResult, SessionError>,
    ) {
        let Some((revision, ours)) = &self.audio_check.running else {
            return;
        };
        if !Arc::ptr_eq(flag, ours) {
            return;
        }
        let revision = *revision;
        self.audio_check.running = None;
        if revision != self.session.revision() || flag.load(Ordering::Relaxed) {
            return;
        }
        match result {
            Ok(mut result) => {
                // Suppression edits can advance the revision without changing audio.
                result.revision = revision;
                if self.session.accept_audio_lint(result) {
                    self.problems = None;
                }
            }
            Err(err) => self.audio_check.error = Some((revision, err.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{
        SessionOptions,
        lint::{LintScope, LintSuppression, Rule},
        prelude::{ParamTarget, Ticks},
    };

    #[test]
    fn a_silent_track_can_be_found_ignored_restored_and_fixed() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 60)
            .unwrap();
        let track = editor.track();
        editor
            .session
            .set_param(ParamTarget::TrackGain(track), -120.);
        let (job, flag) = editor.toggle_audio_check().unwrap();
        let rule = LintSuppression {
            rule: Some(Rule::SilentTrack.name().into()),
            scope: LintScope::Track { track },
            reason: String::new(),
        };
        editor
            .change_ignore(editor.session.revision(), &rule, true)
            .unwrap();
        editor.finish_audio_check(&flag, job.run(&flag));
        assert!(!editor.check_status().0);
        let report = editor.score_problems().1;
        assert!(report.audio.as_ref().unwrap().integrated_lufs.is_none());
        assert!(report.suppressed > 0);
        editor
            .change_ignore(editor.session.revision(), &rule, false)
            .unwrap();
        let report = editor.score_problems().1;
        let rev = report.revision;
        let id = report
            .diagnostics
            .iter()
            .find(|d| d.rule == Rule::SilentTrack)
            .unwrap()
            .id();
        editor.fix_score(rev, Some(&id)).unwrap();
        assert!(editor.score_problems().1.audio.is_none());
        let (job, flag) = editor.toggle_audio_check().unwrap();
        editor.finish_audio_check(&flag, job.run(&flag));
        assert!(
            editor
                .score_problems()
                .1
                .audio
                .as_ref()
                .unwrap()
                .integrated_lufs
                .is_some()
        );
        editor.undo();
        assert!(editor.score_problems().1.audio.is_none());
    }

    #[test]
    fn quiet_mix_normalization_needs_an_explicit_fix_and_undo_restores_levels() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 60)
            .unwrap();
        let track = editor.track();
        editor
            .session
            .set_param(ParamTarget::TrackGain(track), -20.);
        let before = editor.session.project().clone();
        let (job, flag) = editor.toggle_audio_check().unwrap();
        editor.finish_audio_check(&flag, job.run(&flag));
        let report = editor.score_problems().1;
        let rev = report.revision;
        let id = report
            .diagnostics
            .iter()
            .find(|d| d.rule == Rule::TooQuiet)
            .unwrap()
            .id();
        assert!(editor.fix_score(rev, None).is_err());
        assert_eq!(editor.session.project(), &before);
        editor.fix_score(rev, Some(&id)).unwrap();
        assert!(editor.session.project().track(track).unwrap().mixer.gain_db > -20.);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn cancelled_and_stale_checks_cannot_replace_another_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        let (job, flag) = editor.toggle_audio_check().unwrap();
        let result = job.run(&flag);
        assert!(editor.toggle_audio_check().is_none());
        assert!(flag.load(Ordering::Relaxed));
        let (next, active) = editor.toggle_audio_check().unwrap();
        editor.finish_audio_check(&flag, result);
        assert!(editor.check_status().0);
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 60)
            .unwrap();
        let result = next.run(&active);
        editor.finish_audio_check(&active, result);
        assert!(editor.score_problems().1.audio.is_none());
        let (_, last) = editor.toggle_audio_check().unwrap();
        drop(editor);
        assert!(last.load(Ordering::Relaxed));
    }
}
