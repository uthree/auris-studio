//! Route Android agent renders through the same snapshots used by desktop.
use super::Editor;
use auris_session::{
    audio_inspection::InspectionJob,
    live_agent::{AgentJob, AgentResult, Command},
    phase::Lock,
};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) enum Job {
    Edit(AgentJob),
    Inspection(Box<InspectionJob>),
}

pub(crate) enum Output {
    Edit(AgentResult),
    Inspection { revision: u64, report: Value },
}

impl Job {
    pub(crate) fn begin(editor: &mut Editor, command: Command) -> Result<Self, String> {
        if let Some(request) = command.inspection_request() {
            let job = editor.session.audio_inspection_job(&request)?;
            Ok(Self::Inspection(Box::new(job)))
        } else {
            editor.begin_agent_job(command).map(Self::Edit)
        }
    }

    pub(crate) fn run(self, cancel: &AtomicBool) -> Result<Output, String> {
        match self {
            Self::Edit(job) => job.run(cancel).map(Output::Edit),
            Self::Inspection(job) => {
                let report = job.run(cancel)?;
                Ok(Output::Inspection {
                    revision: report.revision,
                    report: serde_json::to_value(report).map_err(|error| error.to_string())?,
                })
            }
        }
    }
}

pub(crate) enum Reply {
    Text(String),
    Inspection(Value),
}

impl Output {
    pub(crate) fn finish(
        self,
        editor: &mut Editor,
        lock: Option<&Lock>,
        cancel: &AtomicBool,
    ) -> Result<Reply, String> {
        match self {
            Self::Edit(result) => editor
                .finish_agent_job(result, lock, cancel)
                .map(Reply::Text),
            Self::Inspection { revision, report } => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Inspection cancelled".into());
                }
                if editor.session.revision() != revision {
                    return Err(
                        "The project changed during audio inspection. Measure it again.".into(),
                    );
                }
                Ok(Reply::Inspection(report))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::prelude::SessionOptions;
    use serde_json::json;

    #[test]
    fn ordinary_analysis_still_returns_text_to_the_agent() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let command = serde_json::from_value(json!({
            "action":"modulation_spectrum", "start_bar":1, "bars":1, "bands":"octave"
        }))
        .unwrap();
        let flag = AtomicBool::new(false);
        let result = Job::begin(&mut editor, command)
            .unwrap()
            .run(&flag)
            .unwrap();
        let Reply::Text(text) = result.finish(&mut editor, None, &flag).unwrap() else {
            panic!("expected a text result");
        };
        let report: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(report["regions"][0]["silent"], false);
    }

    #[test]
    fn inspect_audio_measures_the_requested_score_and_rejects_stale_or_cancelled_results() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let original = editor.session.project().clone();
        let track = editor.track().0;
        let inspect = |bars| {
            serde_json::from_value::<Command>(json!({
                "action":"inspect_audio", "track":track, "start_bar":1, "bars":bars,
                "low_pitch":48, "high_pitch":71, "high_hz":2000.0
            }))
            .unwrap()
        };
        let running = AtomicBool::new(false);
        let stopped = AtomicBool::new(true);
        assert!(Job::begin(&mut editor, inspect(33)).is_err());
        assert!(
            Job::begin(&mut editor, inspect(1))
                .unwrap()
                .run(&stopped)
                .is_err()
        );
        let measure = |editor: &mut Editor| {
            Job::begin(editor, inspect(1))
                .unwrap()
                .run(&running)
                .unwrap()
        };
        assert!(
            measure(&mut editor)
                .finish(&mut editor, None, &stopped)
                .is_err()
        );
        let Reply::Inspection(report) = measure(&mut editor)
            .finish(&mut editor, None, &running)
            .unwrap()
        else {
            panic!("expected an inspection");
        };
        assert_eq!(report["measurements"]["track"], track);
        assert_eq!(report["measurements"]["silent"], false);
        assert_eq!(report["measurements"]["mel_hz_range"][1], 2000.0);
        assert_eq!(
            report["measurements"]["piano_roll_pitches"],
            json!([48, 71])
        );
        assert_eq!(report["notes"][0]["pitch"], 60);
        assert_eq!(report["frequencies"].as_array().unwrap().len(), 64);
        assert_eq!(editor.session.project(), &original);
        let stale = measure(&mut editor);
        editor.toggle(1, 64).unwrap();
        assert!(stale.finish(&mut editor, None, &running).is_err());
    }
}
