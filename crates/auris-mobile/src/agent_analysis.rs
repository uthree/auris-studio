//! Route Android agent renders through the same snapshots used by desktop.
use super::Editor;
use auris_session::{
    audio_audition::{Audition, AuditionClip, ListeningJob, ListeningResult},
    audio_inspection::InspectionJob,
    conversations::ConversationStore,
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

pub(crate) struct PreviewArchive {
    pub(crate) store: ConversationStore,
    pub(crate) conversation: String,
    pub(crate) file: RenderedPreview,
    pub(crate) report: String,
}

pub(crate) struct PreviewReply {
    pub(crate) report: String,
    pub(crate) local: Option<String>,
}

impl PreviewArchive {
    // Only newly rendered output enters the archive. Never capture a path from saved chat.
    fn capture(&self) -> Result<String, String> {
        let path = self
            .file
            .checked_path()
            .ok_or("Unavailable audio preview")?;
        let paths = self
            .store
            .capture_attachments(&self.conversation, &[path.to_owned()])?;
        let archived = paths.first().ok_or("Missing archived preview")?;
        let digest = archived
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .ok_or("Missing preview digest")?;
        let mut detail: Value = serde_json::from_str(&self.report).map_err(|e| e.to_string())?;
        detail["preview_digest"] = Value::String(digest.to_owned());
        Ok(detail.to_string())
    }
}

pub(crate) enum Job {
    ArchivePreview(Box<PreviewArchive>),
    Drums(
        Box<(
            auris_session::DrumMapJob,
            Command,
            auris_session::TimbreMapControl,
        )>,
    ),
    Library(Box<(auris_session::SoundLibraryJob, Command)>),
    Edit(AgentJob),
    Listen(Box<ListeningJob>),
    Inspection(Box<InspectionJob>),
}

pub(crate) enum Output {
    Archived(PreviewReply),
    Library(String),
    Edit(Box<AgentResult>),
    Listen(Box<ListeningResult>),
    Inspection { revision: u64, report: Value },
}

impl Editor {
    pub(crate) fn available_voices(
        &self,
        shelf: Option<&std::path::Path>,
    ) -> Vec<(String, std::path::PathBuf)> {
        let mut entries = self.session.project_voice_banks();
        if let Some(shelf) = shelf {
            entries.extend(auris_session::library::installed_voices_in(&[
                shelf.to_owned()
            ]));
        }
        entries
    }
}

impl Job {
    pub(crate) fn begin_with_shelf(
        editor: &mut Editor,
        command: Command,
        shelf: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        match &command {
            Command::ListVoices { .. }
            | Command::SearchVoices { .. }
            | Command::MeasureVoiceRange { .. } => {
                let voices = editor.available_voices(shelf);
                let job = editor.session.begin_catalog_query(command, voices)?;
                return Ok(Self::Edit(AgentJob::Vocal(Box::new(job))));
            }
            Command::SetSingerVoice { voice, .. } => {
                if !editor
                    .available_voices(shelf)
                    .iter()
                    .any(|(_, path)| path.to_str() == Some(voice.as_str()))
                {
                    return Err("Choose an installed voice returned by list_voices.".into());
                }
            }
            Command::Sing { .. } => {}
            _ => return Self::begin(editor, command),
        }
        if editor.session.is_recording() {
            return Err("Stop recording before changing a singer.".into());
        }
        editor
            .session
            .begin_agent_job(command, auris_session::Settings::default())
            .map(Self::Edit)
    }

    pub(crate) fn begin(editor: &mut Editor, command: Command) -> Result<Self, String> {
        if matches!(command, Command::SearchDrums { .. }) {
            return Ok(Self::Drums(Box::new((
                editor.session.portable_drum_map_job(),
                command,
                Default::default(),
            ))));
        }
        if matches!(
            command,
            Command::SearchInstruments { .. }
                | Command::SearchInstrumentsBatch { .. }
                | Command::InstrumentDiagnostics { .. }
        ) {
            return Ok(Self::Library(Box::new((
                editor.session.portable_sound_library_job(),
                command,
            ))));
        }
        if let Some(request) = command.listening_request() {
            let job = editor.session.begin_listening_request(&request)?;
            Ok(Self::Listen(Box::new(job)))
        } else if let Some(request) = command.inspection_request() {
            let job = editor.session.audio_inspection_job(&request)?;
            Ok(Self::Inspection(Box::new(job)))
        } else {
            editor.begin_agent_job(command).map(Self::Edit)
        }
    }

    pub(crate) fn drum_control(&self) -> Option<auris_session::TimbreMapControl> {
        match self {
            Self::Drums(job) => Some(job.2.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn run(self, cancel: &AtomicBool) -> Result<Output, String> {
        self.run_with_vocal_progress(cancel, |_| {})
    }

    pub(crate) fn run_with_vocal_progress(
        self,
        cancel: &AtomicBool,
        progress: impl FnMut(Option<(usize, usize)>),
    ) -> Result<Output, String> {
        match self {
            Self::ArchivePreview(job) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Preview cancelled".into());
                }
                let local = job.capture().ok();
                #[cfg(target_os = "android")]
                if local.is_none() {
                    log::warn!("Could not retain the rendered preview in conversation history");
                }
                Ok(Output::Archived(PreviewReply {
                    report: job.report,
                    local,
                }))
            }
            Self::Drums(job) => {
                let (scan, command, control) = *job;
                if cancel.load(Ordering::Relaxed) {
                    control.cancel();
                }
                let Command::SearchDrums {
                    name,
                    like,
                    targets,
                    source,
                    library,
                    limit,
                    refresh,
                } = command
                else {
                    unreachable!("only drum requests run on the drum worker")
                };
                scan.search(
                    auris_session::DrumSearchQuery {
                        name: name.as_deref(),
                        like: like.as_deref(),
                        targets,
                        source,
                        library: library.as_deref(),
                        limit,
                        refresh,
                    },
                    &control,
                )
                .map(Output::Library)
            }
            Self::Library(job) => {
                let (library, command) = *job;
                match command {
                    Command::SearchInstruments { request, refresh } => {
                        library.run_cancellable(request, refresh, cancel)
                    }
                    Command::SearchInstrumentsBatch { requests, refresh } => {
                        library.run_batch(requests, refresh, Some(cancel))
                    }
                    Command::InstrumentDiagnostics { offset, limit } => {
                        library.diagnostics(offset, limit)
                    }
                    _ => unreachable!("only library requests run on the sound worker"),
                }
                .map(Output::Library)
            }
            Self::Listen(job) => job.run(cancel).map(Box::new).map(Output::Listen),
            Self::Edit(job) => job
                .run_with_vocal_progress(cancel, progress)
                .map(Box::new)
                .map(Output::Edit),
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
    Archived(PreviewReply),
    Continue(Job),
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
            Self::Archived(reply) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Preview cancelled".into());
                }
                Ok(Reply::Archived(reply))
            }
            Self::Library(text) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Sound search cancelled".into());
                }
                Ok(Reply::Text(text))
            }
            Self::Listen(result) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Listening cancelled".into());
                }
                editor
                    .session
                    .continue_listening(*result)
                    .map(Reply::Audition)
            }
            Self::Edit(result)
                if matches!(*result, AgentResult::Vocal(_) | AgentResult::Normalize(_)) =>
            {
                let result = *result;
                if editor.session.is_recording() {
                    return Err("Agent operation interrupted by recording.".into());
                }
                let before = editor.session.revision();
                let step = editor
                    .session
                    .continue_agent_job_locked(result, lock, cancel)?;
                if editor.session.revision() != before {
                    editor.problems = None;
                }
                match step {
                    auris_session::live_agent::AgentStep::Work(job) => {
                        Ok(Reply::Continue(Job::Edit(job)))
                    }
                    auris_session::live_agent::AgentStep::Done(text) => Ok(Reply::Text(text)),
                }
            }
            Self::Edit(result) => editor
                .finish_agent_job(*result, lock, cancel)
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
#[path = "../../auris-session/src/live_agent/vocals/test_engine.rs"]
mod test_engine;

/// A saved conversation may only replay the current project's own preview files.
#[derive(Clone)]
pub(crate) struct RenderedPreview(std::path::PathBuf);

impl RenderedPreview {
    pub(crate) fn from_archive(
        store: &ConversationStore,
        id: &str,
        detail: &str,
    ) -> Option<std::path::PathBuf> {
        let report = serde_json::from_str::<Value>(detail).ok()?;
        let digest = report["preview_digest"].as_str()?;
        if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let path = std::path::Path::new(report["files"][0]["path"].as_str()?);
        let name = Self::file_name(path)?;
        store.archived_attachment_path(
            id,
            &std::path::Path::new("attachments").join(digest).join(name),
        )
    }

    pub(crate) fn from_report(root: &std::path::Path, detail: &str) -> Option<Self> {
        let report = serde_json::from_str::<serde_json::Value>(detail).ok()?;
        let path = std::path::Path::new(report["files"][0]["path"].as_str()?);
        let folder = root.join(".auris-previews");
        if path.parent()? != folder {
            return None;
        }
        Some(Self(folder.join(Self::file_name(path)?)))
    }

    fn file_name(path: &std::path::Path) -> Option<&str> {
        let name = path.file_name()?.to_str()?;
        let (pid, index) = name
            .strip_prefix("preview-")?
            .strip_suffix(".wav")?
            .split_once('-')?;
        if [pid, index]
            .iter()
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        Some(name)
    }

    pub(crate) fn checked_path(&self) -> Option<&std::path::Path> {
        let dir = self.0.parent()?;
        let file = self.0.symlink_metadata().ok()?;
        (dir.symlink_metadata().ok()?.is_dir()
            && file.is_file()
            && file.len() <= 24_000_000
            && dir.canonicalize().ok()?.parent()? == dir.parent()?.canonicalize().ok()?)
        .then_some(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::prelude::SessionOptions;
    use serde_json::json;

    #[test]
    fn rendered_preview_survives_recovery_and_save_as_only_in_its_own_conversation() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("original");
        let new = root.path().join("recovered");
        let history = root.path().join("history");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let store = ConversationStore::for_unsaved_document_in(&old, &history).unwrap();
        let id = store.create().unwrap().info.id;
        let dir = old.join(".auris-previews");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preview-23-1.wav");
        std::fs::write(&path, b"audio").unwrap();
        let report = json!({"files":[{"path":path}]}).to_string();
        let job = || {
            Job::ArchivePreview(Box::new(PreviewArchive {
                store: store.clone(),
                conversation: id.clone(),
                file: RenderedPreview::from_report(&old, &report).unwrap(),
                report: report.clone(),
            }))
        };
        assert!(job().run(&AtomicBool::new(true)).is_err());
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let cancel = AtomicBool::new(false);
        let Reply::Archived(reply) = job()
            .run(&cancel)
            .unwrap()
            .finish(&mut editor, None, &cancel)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(reply.report, report);
        let local = reply.local.unwrap();
        ConversationStore::copy_recovery_identity(&old, &new).unwrap();
        std::fs::remove_file(&path).unwrap();
        let recovered = ConversationStore::for_unsaved_document_in(&new, &history).unwrap();
        let saved = ConversationStore::for_project(&root.path().join("saved"));
        recovered.copy_to(&saved).unwrap();
        for target in [&recovered, &saved] {
            let file = RenderedPreview::from_archive(target, &id, &local).unwrap();
            assert!(target.owns_attachment(&id, &file));
            assert!(!target.owns_attachment("elsewhere", &file));
            assert_eq!(std::fs::read(file).unwrap(), b"audio");
            assert!(RenderedPreview::from_archive(target, "../", &local).is_none());
            assert!(
                RenderedPreview::from_archive(
                    target,
                    &id,
                    &local.replace("preview-23-1.wav", "private.txt")
                )
                .is_none()
            );
            assert!(RenderedPreview::from_archive(target, &id, &report).is_none());
            let mut bad: Value = serde_json::from_str(&local).unwrap();
            bad["preview_digest"] = json!("../elsewhere");
            assert!(RenderedPreview::from_archive(target, &id, &bad.to_string()).is_none());
        }
    }

    #[test]
    fn saved_versions_round_trip_through_the_mobile_agent_worker() {
        assert!(crate::agent_modes::available("checkpoints", false, false));
        assert!(
            auris_toolbox::live_agent::definitions()
                .iter()
                .any(|d| d.name == "checkpoints")
        );
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let document = editor.document.clone();
        let flag = AtomicBool::new(false);
        let prepare = |editor: &mut Editor, args: Value| {
            let cmd = auris_toolbox::live_agent::command("checkpoints", &args)?.unwrap();
            assert!(cmd.needs_worker());
            Job::begin_with_shelf(editor, cmd, None)?.run(&flag)
        };
        let run = |editor: &mut Editor, args| {
            let Reply::Text(reply) = prepare(editor, args)
                .unwrap()
                .finish(editor, None, &flag)
                .unwrap()
            else {
                panic!("Expected checkpoint report")
            };
            serde_json::from_str::<Value>(&reply).unwrap()
        };
        let create = json!({"operation":{"kind":"create","name":"Verse"}});
        let created = run(&mut editor, create.clone());
        assert_eq!(created["created"], "Verse");
        assert!(prepare(&mut editor, create).is_err());
        let list = run(&mut editor, json!({"operation":{"kind":"list"}}));
        assert!(
            list["versions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["version"] == "Verse")
        );
        let track = editor.track();
        editor.rename_track(track, "Other").unwrap();
        let compare = json!({"operation":{"kind":"compare","from":"Verse"}});
        let changed = run(&mut editor, compare.clone());
        assert_eq!(changed["identical"], false);
        let restore = |r: &Value| json!({"operation":{"kind":"restore","version":"Verse"},"expected_revision":r});
        assert!(prepare(&mut editor, restore(&created["revision"])).is_err());
        let stale = prepare(&mut editor, restore(&changed["revision"])).unwrap();
        editor.rename_track(track, "Newer").unwrap();
        assert!(stale.finish(&mut editor, None, &flag).is_err());
        let latest = run(&mut editor, compare.clone());
        let cancelled = prepare(&mut editor, restore(&latest["revision"])).unwrap();
        assert!(
            cancelled
                .finish(&mut editor, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(editor.session.project().track(track).unwrap().name, "Newer");
        let restored = run(&mut editor, restore(&latest["revision"]));
        assert_eq!(restored["changed"], true);
        assert_eq!(run(&mut editor, compare)["identical"], true);
        assert_eq!(editor.document, document);
        editor.undo();
        assert_eq!(editor.session.project().track(track).unwrap().name, "Newer");
    }

    #[test]
    fn agent_approval_expires_on_reopening_the_same_song_and_on_undo() {
        let root = tempfile::tempdir().unwrap();
        let document = Editor::open(root.path(), SessionOptions::headless())
            .unwrap()
            .document
            .clone();
        let first = Editor::open_document(&document, SessionOptions::headless()).unwrap();
        let approved = first.session.agent_document();
        let revision = first.session.revision();
        assert!(approved.matches(&first.session));
        drop(first);
        let mut reopened = Editor::open_document(&document, SessionOptions::headless()).unwrap();
        assert_eq!(reopened.session.revision(), revision);
        assert!(!approved.matches(&reopened.session));
        let fresh = reopened.session.agent_document();
        reopened.session.add_singer_track("New vocal");
        assert!(!fresh.matches(&reopened.session));
        reopened.undo();
        assert!(!fresh.matches(&reopened.session));
    }

    use auris_session::prelude::TrackId;
    fn add_phrase(editor: &mut Editor, track: u64) {
        use auris_session::prelude::{Note, Ticks};
        let clip = editor
            .session
            .add_midi_clip(TrackId(track), "Phrase", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        editor
            .session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let words = serde_json::from_value(
            json!({"action":"write_lyrics","clip":clip.0,"text":"\u{3042}"}),
        )
        .unwrap();
        editor.agent_command(words, None).unwrap();
    }
    fn take_audio(editor: &mut Editor, track: u64) -> Value {
        let result = editor
            .agent_command(
                Command::InspectSinger {
                    track,
                    offset: 0,
                    section_offset: 0,
                },
                None,
            )
            .unwrap();
        serde_json::from_str::<Value>(&result).unwrap()["take_audio"].clone()
    }
    fn assert_saved_take(reopened: &mut Editor, track: u64) -> std::path::PathBuf {
        let metadata = take_audio(reopened, track);
        assert_eq!(metadata["loaded"], true);
        assert!(metadata["seconds"].as_f64().unwrap() > 0.4);
        let project = reopened.session.project();
        let take = project
            .track(TrackId(track))
            .unwrap()
            .kind
            .as_singer()
            .unwrap()
            .take
            .as_ref()
            .unwrap();
        assert_eq!(take.seed, 17);
        let audio = project.audio_sources[&take.source]
            .path
            .resolve(reopened.session.project_folder())
            .unwrap();
        assert!(
            hound::WavReader::open(&audio)
                .unwrap()
                .samples::<i32>()
                .any(|x| x.unwrap() != 0)
        );
        audio
    }

    // Run alone in a disposable Android process with the CORE sample fixture.
    #[cfg(target_os = "android")]
    #[test]
    #[ignore = "requires VOICEVOX CORE libraries and AURIS_VOICEVOX_CORE_DIR"]
    fn offline_core_agent_roundtrip() {
        use auris_session::voice_setup as setup;
        use std::fs;
        let fixture =
            std::path::PathBuf::from(std::env::var_os("AURIS_VOICEVOX_CORE_DIR").unwrap());
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        let staged = folder.join("staged");
        let dict = "open_jtalk_dic";
        fs::create_dir_all(staged.join(dict)).unwrap();
        for entry in fs::read_dir(fixture.join(dict)).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), staged.join(dict).join(entry.file_name())).unwrap();
        }
        fs::copy(fixture.join("sample.vvm"), staged.join("sample.vvm")).unwrap();
        setup::set_voicevox_core_directory(folder.join("installed"));
        setup::install_voicevox_core_models(&staged, false).unwrap();
        let catalog = setup::fetch_voicevox_catalog("voicevox://local").unwrap();
        let (query, decode) = catalog.initial_style_pair().unwrap();
        assert_eq!((query.id, decode.id), (6000, 3000));
        let shelf = folder.join("Voices");
        let path = setup::write_voicevox_connection_in(
            &setup::VoicevoxSetup {
                url: "voicevox://local".into(),
                style_name: decode.label(),
                query_style_id: query.id,
                decode_style_id: decode.id,
                ..Default::default()
            },
            &shelf,
        )
        .unwrap();
        let mut editor = Editor::open(folder, SessionOptions::headless()).unwrap();
        let track = editor.session.add_singer_track("Lead").0;
        add_phrase(&mut editor, track);
        let active = AtomicBool::new(false);

        let run = |editor: &mut Editor, command| {
            let mut job = Job::begin_with_shelf(editor, command, Some(&shelf)).unwrap();
            for _ in 0..3 {
                match job
                    .run(&active)
                    .unwrap()
                    .finish(editor, None, &active)
                    .unwrap()
                {
                    Reply::Continue(next) => job = next,
                    Reply::Text(text) => return text,
                    _ => panic!("unexpected reply"),
                }
            }
            panic!("job did not finish")
        };
        let list = |editor: &mut Editor| {
            serde_json::from_str::<Value>(&run(
                editor,
                Command::ListVoices {
                    offset: 0,
                    speaker_offset: 0,
                },
            ))
            .unwrap()["voices"][0]
                .clone()
        };
        // A replacement VVM can drop one role while other speakers still work.
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for (name, q, d) in [
            ("Old melody", 999991, decode.id),
            ("Old decoder", query.id, 999992),
        ] {
            manifest["styles"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":name,"query_style_id":q,"decode_style_id":d}));
        }
        fs::write(&path, manifest.to_string()).unwrap();
        let before = editor.session.project().clone();
        for name in ["Old melody", "Old decoder"] {
            let command = Command::SetSingerVoice {
                track,
                voice: path.display().to_string(),
                speaker: Some(name.into()),
            };
            let job = Job::begin_with_shelf(&mut editor, command, Some(&shelf)).unwrap();
            let problem = job
                .run(&active)
                .err()
                .expect("missing style must block selection");
            assert!(problem.contains("singing pair"), "{problem}");
            assert_eq!(editor.session.project(), &before);
        }
        // Simulate a project that already references a style missing from the current VVM.
        editor
            .session
            .set_singer_voice(TrackId(track), Some(&path))
            .unwrap();
        editor
            .session
            .set_singer_speaker(TrackId(track), Some("Old decoder"))
            .unwrap();
        let stale = editor.session.project().clone();
        let job = Job::begin_with_shelf(
            &mut editor,
            Command::Sing {
                track,
                seed: Some(17),
            },
            Some(&shelf),
        )
        .unwrap();
        let problem = job
            .run(&active)
            .err()
            .expect("missing saved style must block singing");
        assert!(problem.contains("decode 999992"), "{problem}");
        assert_eq!(editor.session.project(), &stale);
        let voice = list(&mut editor);
        assert_eq!(voice["runtime"], "voicevox_core");
        assert_eq!(voice["automatic_access"], true);
        assert_eq!(voice["voice"], path.to_str().unwrap());
        run(
            &mut editor,
            Command::SetSingerVoice {
                track,
                voice: path.display().to_string(),
                speaker: Some(decode.label()),
            },
        );
        run(
            &mut editor,
            Command::Sing {
                track,
                seed: Some(17),
            },
        );
        let inspect = |editor: &mut Editor| take_audio(editor, track);

        assert_eq!(inspect(&mut editor)["loaded"], true);
        editor.save().unwrap();
        let document = editor.document.clone();
        drop(editor);
        setup::remove_voicevox_core_models().unwrap();
        let mut reopened = Editor::open_document(&document, SessionOptions::headless()).unwrap();
        assert_saved_take(&mut reopened, track);
        let unavailable = list(&mut reopened);
        assert_eq!(unavailable["missing_models"], true);
        assert_eq!(unavailable["automatic_access"], false);
        let before = reopened.session.project().clone();
        for command in [
            Command::SetSingerVoice {
                track,
                voice: path.display().to_string(),
                speaker: Some(decode.label()),
            },
            Command::Sing {
                track,
                seed: Some(18),
            },
        ] {
            let job = Job::begin_with_shelf(&mut reopened, command, Some(&shelf)).unwrap();
            let problem = job
                .run(&active)
                .err()
                .expect("missing models must block direct commands");
            assert_eq!(unavailable["access_problem"], problem);
            assert!(problem.contains("CORE model folder"));
            assert_eq!(reopened.session.project(), &before);
        }
        assert_saved_take(&mut reopened, track);
    }

    #[test]
    fn agent_pages_voicevox_styles_before_selecting_a_voice() {
        let root = tempfile::tempdir().unwrap();
        let folder = if cfg!(target_os = "macos") {
            root.path().canonicalize().unwrap()
        } else {
            root.path().to_owned()
        };
        let shelf = folder.join("Voices");
        std::fs::create_dir(&shelf).unwrap();
        let styles=(0..10).map(|i|json!({"name":format!("Style {i}"),"query_style_id":6000,"decode_style_id":3000+i})).collect::<Vec<_>>();
        std::fs::write(shelf.join("lead.voicevox.json"),json!({"format_version":1,"name":"Lead","url":"http://127.0.0.1:50021","styles":styles}).to_string()).unwrap();
        let mut editor = Editor::open(&folder, SessionOptions::headless()).unwrap();
        let before = editor.session.project().clone();
        let active = AtomicBool::new(false);
        let mut list = |request: Value| {
            let job = Job::begin_with_shelf(
                &mut editor,
                serde_json::from_value(request).unwrap(),
                Some(&shelf),
            )
            .unwrap();
            let Reply::Text(text) = job
                .run(&active)
                .unwrap()
                .finish(&mut editor, None, &active)
                .unwrap()
            else {
                panic!()
            };
            assert!(!text.contains("127.0.0.1"));
            serde_json::from_str::<Value>(&text).unwrap()["voices"][0].clone()
        };
        let first = list(json!({"action":"list_voices"}));
        assert_eq!(first["speaker_count"], 10);
        assert_eq!(first["speakers"].as_array().unwrap().len(), 8);
        assert_eq!(first["next_speaker_offset"], 8);
        let last =
            list(json!({"action":"list_voices","speaker_offset":first["next_speaker_offset"]}));
        assert_eq!(last["speakers"], json!(["Style 8", "Style 9"]));
        assert!(last["next_speaker_offset"].is_null());
        assert_eq!(editor.session.project(), &before);
    }

    #[test]
    fn agent_voice_catalog_and_selection_are_scoped_cancellable_and_undoable() {
        let root = tempfile::tempdir().unwrap();
        let folder = if cfg!(target_os = "macos") {
            root.path().canonicalize().unwrap()
        } else {
            root.path().to_owned()
        };
        let shelf = folder.join("Voices");
        std::fs::create_dir(&shelf).unwrap();
        let mut editor = Editor::open(&folder, SessionOptions::headless()).unwrap();
        let track = editor.session.add_singer_track("Lead").0;
        let path = shelf.join("test.voicevox.json");
        let manifest = |url: &str| {
            json!({"format_version":1,"name":"Singer","url":url,"styles":[{"name":"Default","query_style_id":6001,"decode_style_id":3002},{"name":"First","query_style_id":6000,"decode_style_id":3001}]}).to_string()
        };
        let (url, server) = test_engine::engine();
        std::fs::write(&path, manifest(&url)).unwrap();
        add_phrase(&mut editor, track);
        let active = AtomicBool::new(false);
        let begin =
            |editor: &mut Editor, command| Job::begin_with_shelf(editor, command, Some(&shelf));
        let list = begin(
            &mut editor,
            Command::ListVoices {
                offset: 0,
                speaker_offset: 0,
            },
        )
        .unwrap()
        .run(&active)
        .unwrap();
        let Reply::Text(text) = list.finish(&mut editor, None, &active).unwrap() else {
            panic!()
        };
        let catalog: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(catalog["total"], 1);
        assert_eq!(
            catalog["voices"][0]["speakers"],
            json!(["Default", "First"])
        );
        assert_eq!(catalog["voices"][0]["automatic_access"], true);
        assert_eq!(catalog["voices"][0]["runtime"], "voicevox_engine");
        assert!(!text.contains(&url));
        assert_eq!(catalog["voices"][0]["voice"], path.to_str().unwrap());
        let choose = |file: &std::path::Path| Command::SetSingerVoice {
            track,
            voice: file.display().to_string(),
            speaker: Some(catalog["voices"][0]["speakers"][1].as_str().unwrap().into()),
        };
        let outside = folder.join("outside.voicevox.json");
        std::fs::copy(&path, &outside).unwrap();
        assert!(begin(&mut editor, choose(&outside)).is_err());
        assert!(
            begin(
                &mut editor,
                Command::MeasureVoiceRange {
                    voice: outside.display().to_string(),
                    speakers: None,
                }
            )
            .is_err()
        );
        let query =
            serde_json::from_value(json!({"action":"search_voices", "name":"Singer"})).unwrap();
        let job = begin(&mut editor, query).unwrap();
        assert!(job.run(&AtomicBool::new(true)).is_err());
        let original = editor.session.project().clone();
        let load = begin(&mut editor, choose(&path))
            .unwrap()
            .run(&active)
            .unwrap();
        assert!(
            load.finish(&mut editor, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(editor.session.project(), &original);
        let load = begin(&mut editor, choose(&path))
            .unwrap()
            .run(&active)
            .unwrap();
        let Reply::Text(text) = load.finish(&mut editor, None, &active).unwrap() else {
            panic!()
        };
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap()["voice"]["speaker"],
            "First"
        );
        let inspect = |editor: &mut Editor| take_audio(editor, track);
        assert!(inspect(&mut editor).is_null());
        let selected = editor.session.project().clone();
        let sing = Command::Sing {
            track,
            seed: Some(17),
        };
        // Stop at the first progress event, before the Engine sees the score.
        let stopped = AtomicBool::new(false);
        let ready = begin(
            &mut editor,
            Command::Sing {
                track,
                seed: Some(17),
            },
        )
        .unwrap()
        .run(&stopped)
        .unwrap();
        let Reply::Continue(cancel_render) = ready.finish(&mut editor, None, &stopped).unwrap()
        else {
            panic!("missing render stage")
        };
        let interrupted = cancel_render.run_with_vocal_progress(&stopped, |event| {
            if event == Some((0, 2)) {
                stopped.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        assert!(stopped.load(std::sync::atomic::Ordering::Relaxed));
        assert!(interrupted.is_err());
        assert_eq!(editor.session.project(), &selected);

        let mut events = Vec::new();
        let loaded = begin(&mut editor, sing)
            .unwrap()
            .run_with_vocal_progress(&active, |event| events.push(event))
            .unwrap();
        assert_eq!(events, [None]);
        let Reply::Continue(render) = loaded.finish(&mut editor, None, &active).unwrap() else {
            panic!("missing render stage")
        };
        let rendered = render
            .run_with_vocal_progress(&active, |event| events.push(event))
            .unwrap();
        assert!(events.contains(&Some((1, 2))));
        assert_eq!(events.last(), Some(&Some((2, 2))));
        let Reply::Text(reply) = rendered.finish(&mut editor, None, &active).unwrap() else {
            panic!("missing take")
        };
        assert!(
            serde_json::from_str::<Value>(&reply).unwrap()["seconds"]
                .as_f64()
                .unwrap()
                > 0.4
        );
        assert_eq!(
            server.join().unwrap(),
            [
                "/sing_frame_audio_query?speaker=6000",
                "/frame_synthesis?speaker=3001"
            ]
        );
        assert_eq!(
            editor.session.singer_take_state(TrackId(track)).unwrap(),
            auris_session::SingerTakeState::Current
        );
        editor.save().unwrap();
        editor.undo();
        assert_eq!(editor.session.project(), &selected);
        editor.undo();
        assert_eq!(editor.session.project(), &original);
        let invalid = shelf.join("invalid.voicevox.json");
        std::fs::write(&invalid, r#"{"format_version":"private-invalid-value"}"#).unwrap();
        let remote = shelf.join("remote.voicevox.json");
        std::fs::write(&remote, manifest("http://192.0.2.1:50021")).unwrap();
        let list = begin(
            &mut editor,
            Command::ListVoices {
                offset: 0,
                speaker_offset: 0,
            },
        )
        .unwrap()
        .run(&active)
        .unwrap();
        let Reply::Text(text) = list.finish(&mut editor, None, &active).unwrap() else {
            panic!()
        };
        assert!(!text.contains("192.0.2.1"));
        assert!(!text.contains("private-invalid-value"));
        let catalog: Value = serde_json::from_str(&text).unwrap();
        let blocked = catalog["voices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["voice"] == remote.to_str().unwrap())
            .unwrap();
        assert_eq!(blocked["automatic_access"], false);
        assert!(blocked.get("speakers").is_none());
        for (file, hint) in [(&remote, "Sound panel"), (&invalid, "voice files")] {
            let entry = catalog["voices"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["voice"] == file.to_str().unwrap())
                .unwrap();
            let problem = begin(&mut editor, choose(file))
                .unwrap()
                .run(&active)
                .err()
                .unwrap();
            assert!(problem.contains(hint), "{problem}");
            assert_eq!(entry["access_problem"], problem);
        }
        assert_eq!(editor.session.project(), &original);
        let document = editor.document.clone();
        drop(editor);
        let mut reopened = Editor::open_document(&document, SessionOptions::headless()).unwrap();
        let audio = assert_saved_take(&mut reopened, track);
        drop(reopened);
        std::fs::remove_file(audio).unwrap();
        let mut missing = Editor::open_document(&document, SessionOptions::headless()).unwrap();
        assert_eq!(inspect(&mut missing)["loaded"], false);
    }

    #[test]
    fn listening_is_bound_to_the_score_and_conversation_and_preserves_the_baseline() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let mut heard = Auditions::default();
        heard.bind(&mut editor, "one");
        editor.toggle(0, 60).unwrap();
        let original = editor.session.project().clone();
        let command = |compare_to| Command::Listen {
            section: None,
            instance: None,
            tracks: vec![],
            include_tail: false,
            start_bar: Some(1),
            bars: Some(1),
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
    fn normalization_is_verified_before_commit_and_undoes_as_one_edit() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let original = editor.session.project().clone();
        let command = |target| Command::NormalizeMix {
            target_lufs: Some(target),
            ceiling_db: Some(-2.5),
        };
        assert!(command(-20.).needs_worker());
        assert!(Job::begin(&mut editor, command(-1.)).is_err());
        let running = AtomicBool::new(false);
        let first = Job::begin(&mut editor, command(-20.))
            .unwrap()
            .run(&running)
            .unwrap();
        assert!(
            first
                .finish(&mut editor, None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(editor.session.project(), &original);
        let mut job = Job::begin_with_shelf(&mut editor, command(-20.), None).unwrap();
        let mut passes = 0;
        loop {
            passes += 1;
            assert!(passes <= 3);
            let result = job.run(&running).unwrap();
            assert_eq!(editor.session.project(), &original);
            match result.finish(&mut editor, None, &running).unwrap() {
                Reply::Continue(next) => job = next,
                Reply::Text(text) => {
                    assert!(
                        text.contains("Target -20.0 LUFS, ceiling -2.5 dBTP"),
                        "{text}"
                    );
                    break;
                }
                _ => panic!("expected a measurement or a normalization report"),
            }
        }
        assert!(passes >= 2);
        assert_ne!(editor.session.project(), &original);
        editor.undo();
        assert_eq!(editor.session.project(), &original);
        let stale = Job::begin(&mut editor, command(-20.))
            .unwrap()
            .run(&running)
            .unwrap();
        editor.toggle(1, 64).unwrap();
        let edited = editor.session.project().clone();
        assert!(stale.finish(&mut editor, None, &running).is_err());
        assert_eq!(editor.session.project(), &edited);
    }

    #[test]
    fn portable_batches_keep_order_and_handles_and_honour_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let before = editor.session.project().clone();
        let run = |editor: &mut Editor, requests: Value, cancel: bool| {
            let command = auris_toolbox::live_agent::command(
                "search_instruments_batch",
                &json!({"requests":requests,"refresh":true}),
            )
            .unwrap()
            .unwrap();
            let flag = AtomicBool::new(cancel);
            Job::begin_with_shelf(editor, command, None)?
                .run(&flag)?
                .finish(editor, None, &flag)
        };
        let requests = json!([{"name":"auris.synth.sfx","source":"builtin","limit":1},{"name":"definitely_missing_987654"}]);
        assert!(run(&mut editor, requests.clone(), true).is_err());
        assert!(run(&mut editor, json!([]), false).is_err());
        assert!(run(&mut editor, json!(vec![json!({}); 9]), false).is_err());
        let Reply::Text(text) = run(&mut editor, requests, false).unwrap() else {
            panic!()
        };
        let reply: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(reply["count"], 2);
        let id = reply["results"][0]["sounds"][0]["id"].as_str().unwrap();
        assert!(editor.session.portable_sound_label(id).is_ok());
        assert_eq!(reply["results"][1]["sounds"], json!([]));
        assert_eq!(&before, editor.session.project());
    }

    #[test]
    fn portable_instrument_handles_are_scoped_selectable_and_expire_on_refresh() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        let other_root = tempfile::tempdir().unwrap();
        let other = Editor::open(other_root.path(), SessionOptions::headless()).unwrap();
        let active = AtomicBool::new(false);
        let search = |editor: &mut Editor, refresh: bool| {
            let command=serde_json::from_value(json!({"action":"search_instruments","request":{"name":"auris.synth.sfx","source":"builtin","limit":50},"refresh":refresh})).unwrap();
            let output = Job::begin_with_shelf(editor, command, None)
                .unwrap()
                .run(&active)
                .unwrap();
            let Reply::Text(text) = output.finish(editor, None, &active).unwrap() else {
                panic!()
            };
            serde_json::from_str::<Value>(&text).unwrap()
        };
        let result = search(&mut editor, false);
        let sounds = result["sounds"].as_array().unwrap();
        assert_eq!(sounds.len(), 1, "{result}");
        assert_eq!(result["libraries"][0]["source"], "builtin");
        let track = editor.track().0;
        let original = editor.session.project().clone();
        let sound = &sounds[0];
        let id = sound["id"].as_str().unwrap();
        assert!(
            editor
                .session
                .portable_sound_label(id)
                .unwrap()
                .contains(sound["name"].as_str().unwrap())
        );
        assert!(other.session.portable_sound_label(id).is_err());
        let select = |id: &str| Command::SetInstrument {
            track,
            instrument: id.into(),
        };
        assert!(editor.agent_command(select("clap:unknown"), None).is_err());
        editor.agent_command(select(id), None).unwrap();
        assert_eq!(editor.current_instrument(), Some("auris.synth.sfx"));
        assert_ne!(editor.session.project(), &original);
        editor.undo();
        assert_eq!(editor.session.project(), &original);
        search(&mut editor, true);
        assert!(editor.agent_command(select(id), None).is_err());
        let job = Job::begin(
            &mut editor,
            Command::SearchInstruments {
                request: Default::default(),
                refresh: false,
            },
        )
        .unwrap();
        assert!(job.run(&AtomicBool::new(true)).is_err());
    }

    #[test]
    fn portable_drum_search_is_cancellable_and_returns_selectable_kits() {
        use auris_session::agent_policy::{Decision, Operation, Policy};
        let root = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(root.path(), SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let args = json!({"source":"builtin","limit":1,"targets":{"brightness":0.5}});
        let request = || {
            auris_toolbox::live_agent::command("search_drums", &args)
                .unwrap()
                .unwrap()
        };
        let op = Operation::parse("edit_project", &json!({"command":request()})).unwrap();
        assert!(!op.mutating);
        assert!(crate::agent_modes::visible_rule(&op.name));
        let mut policy = Policy::default();
        policy.set_rule(&op.name, Some(false)).unwrap();
        assert!(matches!(policy.decide(&op), Decision::Deny(_)));
        let flag = AtomicBool::new(false);
        let stopped = Job::begin(&mut editor, request()).unwrap();
        stopped.drum_control().unwrap().cancel();
        assert!(stopped.run(&flag).is_err());
        let result = Job::begin(&mut editor, request())
            .unwrap()
            .run(&flag)
            .unwrap();
        let Reply::Text(text) = result.finish(&mut editor, None, &flag).unwrap() else {
            panic!()
        };
        let report: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(report["results"].as_array().unwrap().len(), 1);
        let kit = &report["results"][0];
        assert_eq!(kit["source"], "builtin");
        assert!(kit["distance"].is_number());
        editor
            .agent_command(
                Command::SetInstrument {
                    track: editor.track().0,
                    instrument: kit["id"].as_str().unwrap().into(),
                },
                None,
            )
            .unwrap();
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
