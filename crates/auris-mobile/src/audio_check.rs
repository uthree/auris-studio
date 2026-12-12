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

use std::time::Instant;
pub(super) struct State {
    revision: u64,
    wanted: Option<Instant>,
    automatic: bool,
    balance: Option<Arc<std::sync::atomic::AtomicU32>>,
    running: Option<(u64, Arc<AtomicBool>)>,
    error: Option<(u64, String)>,
}

impl State {
    pub(super) fn new(revision: u64) -> Self {
        Self {
            revision,
            wanted: None,
            automatic: false,
            balance: None,
            running: None,
            error: None,
        }
    }

    pub(super) fn carry(&mut self, before: u64, after: u64) {
        if self.revision == before {
            self.revision = after;
        }
        if let Some((revision, _)) = &mut self.running
            && *revision == before
        {
            *revision = after;
        }
    }

    fn cancel(&mut self) {
        self.balance = None;
        self.automatic = false;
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
    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn automatic_check_running(&self) -> bool {
        self.audio_check.automatic
    }

    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn background_due(
        &mut self,
        now: Instant,
        wait: std::time::Duration,
        idle: bool,
    ) -> bool {
        self.observe_audio_edit(now);
        let state = &mut self.audio_check;
        if !state.automatic && state.wanted.is_none() {
            return false;
        }
        if !idle
            || self.session.is_playing()
            || self.session.is_recording()
            || self.session.has_hosted_plugins()
        {
            if state.automatic {
                state.cancel();
                state.wanted = Some(now);
            }
            return false;
        }
        state.running.is_none()
            && state
                .wanted
                .is_some_and(|at| now.saturating_duration_since(at) >= wait)
    }

    pub(crate) fn cancel_stale_check(&mut self) {
        self.observe_audio_edit(Instant::now());
    }

    fn observe_audio_edit(&mut self, now: Instant) {
        if self.audio_check.revision != self.session.revision() {
            self.audio_check.revision = self.session.revision();
            if self.session.is_dirty() {
                self.audio_check.wanted = Some(now);
            }
        }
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

    pub(crate) fn normalization_requested(&self, revision: u64, id: &str) -> bool {
        self.problems
            .as_ref()
            .filter(|r| r.revision == revision)
            .and_then(|r| r.find(id))
            .is_some_and(|d| matches!(d.fix, Some(auris_session::lint::Fix::NormalizeMix)))
    }

    pub(crate) fn balance_progress(&self) -> Option<f32> {
        self.audio_check
            .balance
            .as_ref()
            .map(|v| f32::from_bits(v.load(Ordering::Relaxed)))
    }

    pub(crate) fn cancel_balance(&mut self) {
        if self.audio_check.balance.is_some() {
            self.audio_check.cancel();
        }
    }

    pub(crate) fn begin_balance(
        &mut self,
    ) -> Option<(
        auris_session::ComposeBalanceJob,
        Arc<AtomicBool>,
        Arc<std::sync::atomic::AtomicU32>,
    )> {
        let state = &mut self.audio_check;
        if state.running.is_some() && !state.automatic {
            return None;
        }
        state.cancel();
        let flag = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(std::sync::atomic::AtomicU32::new(0));
        state.running = Some((self.session.revision(), flag.clone()));
        state.balance = Some(progress.clone());
        state.wanted = None;
        state.error = None;
        Some((self.session.begin_balance_levels_job(), flag, progress))
    }

    pub(crate) fn begin_normalization(
        &mut self,
        revision: u64,
    ) -> Result<(auris_session::session::NormalizeJob, Arc<AtomicBool>), SessionError> {
        let job = self.session.begin_lint_normalization(revision)?;
        self.audio_check.cancel();
        let flag = Arc::new(AtomicBool::new(false));
        self.audio_check.running = Some((revision, flag.clone()));
        self.audio_check.wanted = None;
        self.audio_check.error = None;
        Ok((job, flag))
    }

    pub(crate) fn audio_job_session(
        &mut self,
        flag: &Arc<AtomicBool>,
    ) -> Option<&mut auris_session::Session> {
        let (_, ours) = self.audio_check.running.as_ref()?;
        Arc::ptr_eq(ours, flag).then_some(&mut self.session)
    }

    pub(crate) fn end_audio_job(&mut self) {
        self.audio_check.balance = None;
        self.audio_check.running = None;
        self.problems = None;
    }

    pub(crate) fn toggle_audio_check(
        &mut self,
        automatic: bool,
    ) -> Option<(AudioLintJob, Arc<AtomicBool>)> {
        self.cancel_stale_check();
        self.audio_check.wanted = None;
        if self.audio_check.running.is_some() {
            self.audio_check.cancel();
            return None;
        }
        self.audio_check.automatic = automatic;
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
        self.audio_check.automatic = false;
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
    fn balance_owns_its_measurements_and_undo_restores_the_mix() {
        use auris_session::{ComposeBalanceStep, prelude::RenderProgress};
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        for beat in 0..4 {
            editor.toggle(beat * 4, 60).unwrap();
        }
        let track = editor.track();
        editor
            .session
            .set_param(ParamTarget::TrackGain(track), -20.);
        let before = editor.session.project().clone();
        let (stale, old, _) = editor.begin_balance().unwrap();
        let _late = stale.run(&mut RenderProgress::default()).unwrap();
        assert!(editor.begin_balance().is_none());
        editor.cancel_balance();
        assert!(old.load(Ordering::Relaxed));
        let (mut job, current, _) = editor.begin_balance().unwrap();
        assert!(editor.audio_job_session(&old).is_none());
        let other = tempfile::tempdir().unwrap();
        let mut second = Editor::open(other.path(), SessionOptions::headless()).unwrap();
        let _second_job = second.begin_balance().unwrap();
        assert!(second.audio_job_session(&current).is_none());
        loop {
            let data = job.run(&mut RenderProgress::default()).unwrap();
            let live = editor.audio_job_session(&current).unwrap();
            match live.continue_composed_balance(data).unwrap() {
                ComposeBalanceStep::Pending(next) => job = next,
                ComposeBalanceStep::Complete(report) => {
                    assert!(!report.tracks.is_empty());
                    break;
                }
            }
        }
        editor.end_audio_job();
        assert!(editor.balance_progress().is_none());
        assert!(editor.session.project() != &before);
        editor.undo();
        assert!(editor.session.project() == &before);
    }

    #[test]
    fn idle_checks_wait_for_edits_and_yield_to_manual_control() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        let now = Instant::now();
        let wait = std::time::Duration::from_secs(4);
        assert!(!editor.background_due(now, wait, true));
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 60)
            .unwrap();
        assert!(!editor.background_due(now, wait, true));
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 64)
            .unwrap();
        assert!(!editor.background_due(now + wait, wait, true));
        assert!(!editor.background_due(now + wait * 2, wait, false));
        assert!(editor.background_due(now + wait * 2, wait, true));
        let (_, flag) = editor.toggle_audio_check(true).unwrap();
        assert!(!editor.background_due(now + wait * 3, wait, false));
        assert!(!editor.automatic_check_running());
        assert!(flag.load(Ordering::Relaxed));
        assert!(editor.background_due(now + wait * 4, wait, true));
        let (_, manual) = editor.toggle_audio_check(false).unwrap();
        assert!(!editor.background_due(now + wait * 5, wait, false));
        assert!(!manual.load(Ordering::Relaxed));
        assert!(editor.toggle_audio_check(false).is_none());
        assert!(!editor.background_due(now + wait * 6, wait, true));
    }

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
        let (job, flag) = editor.toggle_audio_check(false).unwrap();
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
        let (job, flag) = editor.toggle_audio_check(false).unwrap();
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
        let (job, flag) = editor.toggle_audio_check(false).unwrap();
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
        assert!(editor.normalization_requested(rev, &id));
        let (job, flag) = editor.begin_normalization(rev).unwrap();
        let stale = job.run(&flag).unwrap();
        assert!(editor.toggle_audio_check(false).is_none());
        assert!(editor.audio_job_session(&flag).is_none());
        assert!(
            editor
                .session
                .continue_lint_normalization(stale, &flag)
                .is_err()
        );
        assert_eq!(editor.session.project(), &before);
        let (mut job, flag) = editor.begin_normalization(rev).unwrap();
        loop {
            let measured = job.run(&flag).unwrap();
            let session = editor.audio_job_session(&flag).unwrap();
            let Some(next) = session
                .continue_lint_normalization(measured, &flag)
                .unwrap()
            else {
                break;
            };
            job = next;
        }
        editor.end_audio_job();
        assert!(!editor.check_status().0);
        assert!(editor.session.project().track(track).unwrap().mixer.gain_db > -20.);
        editor.undo();
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn cancelled_and_stale_checks_cannot_replace_another_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        let (job, flag) = editor.toggle_audio_check(false).unwrap();
        let result = job.run(&flag);
        assert!(editor.toggle_audio_check(false).is_none());
        assert!(flag.load(Ordering::Relaxed));
        let (next, active) = editor.toggle_audio_check(false).unwrap();
        editor.finish_audio_check(&flag, result);
        assert!(editor.check_status().0);
        editor
            .toggle_roll_note(Ticks::ZERO, Ticks::QUARTER, 60)
            .unwrap();
        let result = next.run(&active);
        editor.finish_audio_check(&active, result);
        assert!(editor.score_problems().1.audio.is_none());
        let (_, last) = editor.toggle_audio_check(false).unwrap();
        drop(editor);
        assert!(last.load(Ordering::Relaxed));
    }
}
