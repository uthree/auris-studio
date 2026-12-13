//! Route Android agent renders through the same snapshots used by desktop.
use super::Editor;
use auris_session::{
    audio_audition::{Audition, AuditionClip, ListeningJob, ListeningResult},
    audio_inspection::InspectionJob,
    live_agent::{AgentJob, AgentResult, Command},
    phase::Lock,
};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{collections::VecDeque, sync::Arc};

/// Keep the exact delivered clips in memory only. Never resolve playback from model-supplied paths.
#[derive(Default)]
pub(crate) struct Auditions {
    conversation: Option<String>,
    recordings: VecDeque<(u64, Vec<Arc<AuditionClip>>)>,
}

impl Auditions {
    pub(crate) fn bind(&mut self, editor: &mut Editor, conversation: &str) {
        if self.conversation.as_deref() != Some(conversation) {
            self.conversation = Some(conversation.to_owned());
            self.recordings.clear();
            editor
                .session
                .swap_listening_context(&mut Default::default());
        }
    }

    pub(crate) fn remember(&mut self, message: u64, clips: Vec<AuditionClip>) {
        self.recordings
            .push_back((message, clips.into_iter().map(Arc::new).collect()));
        // Bound duplicate wire data independently of the session's raw A/B baselines.
        while self.recordings.len() > 1
            && (self.recordings.len() > 4
                || self
                    .recordings
                    .iter()
                    .flat_map(|(_, clips)| clips)
                    .map(|clip| clip.wav_base64.len())
                    .sum::<usize>()
                    > 32 * 1024 * 1024)
        {
            self.recordings.pop_front();
        }
    }

    pub(crate) fn clips(&self, conversation: &str, message: u64) -> &[Arc<AuditionClip>] {
        if self.conversation.as_deref() != Some(conversation) {
            return &[];
        }
        self.recordings
            .iter()
            .find(|(id, _)| *id == message)
            .map_or(&[], |(_, clips)| clips.as_slice())
    }
}

pub(crate) enum Job {
    Edit(AgentJob),
    Listen(Box<ListeningJob>),
    Inspection(Box<InspectionJob>),
}

pub(crate) enum Output {
    Edit(AgentResult),
    Listen(Box<ListeningResult>),
    Inspection { revision: u64, report: Value },
}

impl Job {
    pub(crate) fn begin(editor: &mut Editor, command: Command) -> Result<Self, String> {
        if let Command::Listen {
            start_bar,
            bars,
            compare_to,
        } = &command
        {
            let job = editor
                .session
                .begin_listening(*start_bar, *bars, compare_to.as_deref())?;
            Ok(Self::Listen(Box::new(job)))
        } else if let Some(request) = command.inspection_request() {
            let job = editor.session.audio_inspection_job(&request)?;
            Ok(Self::Inspection(Box::new(job)))
        } else {
            editor.begin_agent_job(command).map(Self::Edit)
        }
    }

    pub(crate) fn run(self, cancel: &AtomicBool) -> Result<Output, String> {
        match self {
            Self::Listen(job) => job.run(cancel).map(Box::new).map(Output::Listen),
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
    Audition(Audition),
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
            Self::Listen(result) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Listening cancelled".into());
                }
                editor
                    .session
                    .continue_listening(*result)
                    .map(Reply::Audition)
            }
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
    fn listening_is_bound_to_the_score_and_conversation_and_preserves_the_baseline() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let mut heard = Auditions::default();
        heard.bind(&mut editor, "one");
        editor.toggle(0, 60).unwrap();
        let original = editor.session.project().clone();
        let command = |compare_to| Command::Listen {
            start_bar: 1,
            bars: 1,
            compare_to,
        };
        let flag = AtomicBool::new(false);
        let cancel = AtomicBool::new(true);
        let run =
            |editor: &mut Editor, id| Job::begin(editor, command(id)).unwrap().run(&flag).unwrap();
        assert!(
            run(&mut editor, None)
                .finish(&mut editor, None, &cancel)
                .is_err()
        );
        let Reply::Audition(first) = run(&mut editor, None)
            .finish(&mut editor, None, &flag)
            .unwrap()
        else {
            panic!()
        };
        let id = first.report["audition_id"].as_str().unwrap().to_owned();
        assert_eq!(editor.session.project(), &original);
        assert_eq!(first.clips[0].seconds().unwrap(), 2.);
        heard.remember(3, first.clips);
        assert!(heard.clips("other", 3).is_empty());
        let stale = run(&mut editor, None);
        editor.toggle(1, 67).unwrap();
        assert!(stale.finish(&mut editor, None, &flag).is_err());
        heard.bind(&mut editor, "one");
        let Reply::Audition(pair) = run(&mut editor, Some(id.clone()))
            .finish(&mut editor, None, &flag)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(pair.clips.len(), 2);
        assert_eq!(pair.clips[0].label, "before");
        assert_eq!(pair.clips[1].label, "after");
        assert_ne!(pair.clips[0].wav_base64, pair.clips[1].wav_base64);
        assert_eq!(heard.clips("one", 3)[0].label, "excerpt");
        heard.bind(&mut editor, "other");
        assert!(heard.clips("one", 3).is_empty());
        assert!(Job::begin(&mut editor, command(Some(id))).is_err());
    }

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
