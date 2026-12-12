//! Display labels and acoustic summaries used by the analysis panels.

use auris_i18n::{Key, Language};
use auris_session::{DrumKitAnalysis, prelude::DrumRole};

use super::state::Outcome;

/// The shared label for a measured sound or an independent kit writer.
pub(crate) fn role_key(role: DrumRole) -> Key {
    match role {
        DrumRole::Kick => Key::RoleKick,
        DrumRole::Snare => Key::RoleSnare,
        DrumRole::ClosedHat => Key::DrumClosedHat,
        DrumRole::OpenHat => Key::DrumOpenHat,
        DrumRole::Crash => Key::RoleCrash,
        DrumRole::Tom => Key::DrumTom,
    }
}

pub(super) fn analysis_controls(outcome: Option<&Outcome>) -> (Key, Key, bool) {
    match outcome {
        Some(Outcome::Running) => (Key::DrumAnalysisRunning, Key::MenuCancelDrumAnalysis, true),
        Some(Outcome::Ready(_)) => (Key::DrumAnalysisReady, Key::MenuAnalyzeDrums, false),
        Some(Outcome::Failed(_)) => (Key::DrumAnalysisFailed, Key::MenuRetryDrumAnalysis, false),
        Some(Outcome::Cancelled) => (
            Key::DrumAnalysisCancelled,
            Key::MenuRetryDrumAnalysis,
            false,
        ),
        Some(Outcome::Pending) => (Key::DrumAnalysisQueued, Key::MenuCancelDrumAnalysis, true),
        None => (Key::DrumAnalysisNotStarted, Key::MenuAnalyzeDrums, false),
    }
}

pub(super) fn measured_roles(
    report: &DrumKitAnalysis,
    language: Language,
) -> impl Iterator<Item = (Key, String)> + '_ {
    DrumRole::ALL.into_iter().map(move |role| {
        let detail = report
            .proposed_map
            .voices
            .get(&role)
            .and_then(|note| report.voices.iter().find(|voice| voice.note == *note))
            .map(|voice| {
                let count = voice.samples.len().max(1) as f64;
                let centroid = voice
                    .samples
                    .iter()
                    .map(|sample| sample.acoustics.spectrum.centroid_hz)
                    .sum::<f64>()
                    / count;
                let duration = voice
                    .samples
                    .iter()
                    .map(|sample| sample.acoustics.energy_duration_seconds)
                    .sum::<f64>()
                    * 1000.0
                    / count;
                format!(
                    "{} · {} {:.2} · {:.0} Hz · {:.0} ms",
                    voice.note,
                    Key::DrumFit.get(language),
                    voice.fitness.get(&role).copied().unwrap_or(0.0),
                    centroid,
                    duration
                )
            })
            .unwrap_or_else(|| Key::DrumNoMatch.get(language).to_owned());
        (role_key(role), detail)
    })
}
