//! Analysis progress, draft state and result labels shared by desktop and Android.

use auris_i18n::{Key, Language};
use auris_session::prelude::{TICKS_PER_QUARTER, Ticks};
use auris_session::{AnalysisControl, ChordAnalysisReport, ChordState};

pub(super) const PREVIEW_LIMIT: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum MusicAnalysisOutcome {
    #[default]
    Empty,
    Stale,
    Cancelled,
    Failed(String),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum MusicAnalysisViewState {
    Empty,
    Running,
    Ready,
    Stale,
    Cancelled,
    Failed,
}

pub(super) fn music_analysis_view_state(
    running: bool,
    has_report: bool,
    report_current: bool,
    outcome: &MusicAnalysisOutcome,
) -> MusicAnalysisViewState {
    if running {
        MusicAnalysisViewState::Running
    } else if has_report {
        if report_current {
            MusicAnalysisViewState::Ready
        } else {
            MusicAnalysisViewState::Stale
        }
    } else {
        match outcome {
            MusicAnalysisOutcome::Empty => MusicAnalysisViewState::Empty,
            MusicAnalysisOutcome::Stale => MusicAnalysisViewState::Stale,
            MusicAnalysisOutcome::Cancelled => MusicAnalysisViewState::Cancelled,
            MusicAnalysisOutcome::Failed(_) => MusicAnalysisViewState::Failed,
        }
    }
}

pub(super) fn scored_candidate(label: &str, score_label: &str, score: f32) -> String {
    format!("{label} · {score_label} {score:.2}")
}

/// One active worker and its last result, owned by the frontend.
#[derive(Default)]
pub(crate) struct MusicAnalysisState {
    pub(super) generation: u64,
    pub(super) control: Option<AnalysisControl>,
    /// Current draft, cleared when the document is replaced or the draft is accepted.
    pub(crate) report: Option<ChordAnalysisReport>,
    pub(super) outcome: MusicAnalysisOutcome,
}

impl MusicAnalysisState {
    /// Replaces the previous draft and starts a new worker generation.
    pub(super) fn start(&mut self) -> (u64, AnalysisControl) {
        self.clear();
        let control = AnalysisControl::default();
        self.control = Some(control.clone());
        (self.generation, control)
    }

    /// Retires a worker if this is still its generation.
    pub(super) fn finish(&mut self, generation: u64) -> bool {
        self.generation == generation && self.control.take().is_some()
    }

    /// Cancels pending work and invalidates any completion already queued for the UI.
    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(control) = self.control.take() {
            control.cancel();
        }
    }

    /// Discards presentation state when a new document or analysis replaces it.
    pub(crate) fn clear(&mut self) {
        self.cancel();
        self.report = None;
        self.outcome = MusicAnalysisOutcome::Empty;
    }

    /// Records an explicit user cancellation after invalidating the active worker.
    pub(crate) fn cancel_requested(&mut self) {
        self.cancel();
        self.report = None;
        self.outcome = MusicAnalysisOutcome::Cancelled;
    }

    pub(super) fn fail(&mut self, detail: String) {
        self.cancel();
        self.report = None;
        self.outcome = MusicAnalysisOutcome::Failed(detail);
    }

    pub(super) fn stale(&mut self) {
        self.cancel();
        self.report = None;
        self.outcome = MusicAnalysisOutcome::Stale;
    }
}

pub(super) fn analysis_status(
    language: Language,
    state: MusicAnalysisViewState,
    progress: f32,
) -> String {
    let key = match state {
        MusicAnalysisViewState::Empty => Key::AnalysisMusicEmpty,
        MusicAnalysisViewState::Running => Key::AnalysisMusicRunning,
        MusicAnalysisViewState::Ready => Key::AnalysisMusicReady,
        MusicAnalysisViewState::Stale => Key::AnalysisMusicStale,
        MusicAnalysisViewState::Cancelled => Key::AnalysisMusicCancelled,
        MusicAnalysisViewState::Failed => Key::AnalysisMusicFailed,
    };
    let label = key.get(language);
    if state == MusicAnalysisViewState::Running {
        format!("{label} {:.0}%", progress * 100.0)
    } else {
        label.to_owned()
    }
}

pub(super) fn segment_heading(
    language: Language,
    start: Ticks,
    end: Ticks,
    state: ChordState,
) -> String {
    let rate = TICKS_PER_QUARTER as f64;
    let label = format!(
        "{:.2}–{:.2}",
        start.raw() as f64 / rate,
        end.raw() as f64 / rate
    );
    if state == ChordState::Unknown {
        format!("{label} · {}", Key::AnalysisUnknown.get(language))
    } else {
        label
    }
}
