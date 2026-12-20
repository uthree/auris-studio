//! Conversational song director and bounded, independently cancellable composers.

use auris_session::workshop::{
    CHECKPOINT_DOCUMENT, Candidate, Direction, Document, InputProject, Message, Preferences, Round,
    Selection, Store,
};
use auris_session::{AgentPreferences, Session, SessionOptions, Settings, SongCandidate, SongIdea};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

mod composer_log;
mod digest;
mod preview;
#[cfg(test)]
mod scenario_tests;
mod timing;
pub use timing::LiveTiming;

/// An immutable audition of an unfinished candidate, separate from adoptable music.
#[derive(Clone)]
pub struct Preview {
    /// Content revision captured before rendering.
    pub revision: u64,
    /// Rendered audio; never mutated while the user is listening.
    pub audio: Arc<auris_session::prelude::AudioBuffer>,
    /// Waveform and score sections captured for the same content revision.
    pub timeline: Arc<auris_session::AuditionTimeline>,
}

/// Automatic restarts allowed per candidate and explicit recovery request.
pub const AUTO_RECOVERY_LIMIT: u32 = 3;

/// A validated model operation with credentials confined to its original endpoint.
/// This envelope never enters the transcript, settings or model inputs.
pub struct RelayCommand {
    command: Box<Command>,
    route: Route,
}

#[derive(Clone, Default)]
pub(crate) enum Route {
    #[default]
    Configured,
    Relay {
        endpoint: String,
        credential: Option<rig_core::wire::Secret>,
    },
    ChatGpt(rig_core::wire::Secret),
}

impl Route {
    pub(crate) fn worker(
        &self,
        prefs: AgentPreferences,
        workshop_epoch: Option<Instant>,
    ) -> Result<crate::Worker, String> {
        match self {
            Self::Configured => crate::Worker::spawn_isolated(prefs, workshop_epoch),
            Self::Relay {
                endpoint,
                credential,
            } if prefs.provider == "openai" && endpoint == &prefs.url => {
                crate::Worker::spawn_isolated_relay(
                    prefs,
                    credential.as_ref().map(|secret| secret.expose().to_owned()),
                    workshop_epoch,
                )
            }
            Self::Relay { .. } => Err("Workshop relay endpoint changed".into()),
            Self::ChatGpt(token) if prefs.provider == "chatgpt" => {
                crate::Worker::spawn_isolated_relay(
                    prefs,
                    Some(token.expose().to_owned()),
                    workshop_epoch,
                )
            }
            Self::ChatGpt(_) => Err("Workshop ChatGPT connection changed.".into()),
        }
    }
    fn summary(
        &self,
        prefs: AgentPreferences,
        instructions: String,
        input: String,
        max_tokens: u64,
        timeout: Duration,
    ) -> Result<crate::completion::CompletionJob, String> {
        match self {
            Self::Configured => {
                crate::completion::start(prefs, instructions, input, max_tokens, timeout)
            }
            Self::Relay {
                endpoint,
                credential,
            } if prefs.provider == "openai" && endpoint == &prefs.url => {
                crate::completion::start_relay(
                    prefs,
                    credential.as_ref().map(|secret| secret.expose().to_owned()),
                    instructions,
                    input,
                    max_tokens,
                    timeout,
                )
            }
            Self::Relay { .. } => Err("Workshop relay endpoint changed".into()),
            Self::ChatGpt(token) if prefs.provider == "chatgpt" => crate::completion::start_relay(
                prefs,
                Some(token.expose().to_owned()),
                instructions,
                input,
                max_tokens,
                timeout,
            ),
            Self::ChatGpt(_) => Err("Workshop ChatGPT connection changed.".into()),
        }
    }
}

impl Command {
    /// Bind a generation request and its follow-up jobs to a specific relay.
    /// Even an anonymous relay must bypass ambient provider credentials.
    pub fn via_relay(self, credential: Option<String>) -> Result<Self, String> {
        let prefs = self.model_preferences()?;
        crate::backends::Backend::relay_options(prefs, credential.clone(), false)?;
        let route = Route::Relay {
            endpoint: prefs.url.clone(),
            credential: credential.map(rig_core::wire::Secret::from),
        };
        Ok(self.with_connection(route))
    }

    /// Bind a generation request and its follow-up jobs to a signed-in ChatGPT connection.
    pub fn via_chatgpt(self, access_token: String) -> Result<Self, String> {
        crate::backends::Backend::for_chatgpt(self.model_preferences()?, access_token.clone())?;
        Ok(self.with_connection(Route::ChatGpt(access_token.into())))
    }

    fn model_preferences(&self) -> Result<&AgentPreferences, String> {
        match self {
            Self::Send(_, prefs, _)
            | Self::AnswerChoice(_, _, _, prefs)
            | Self::SendTo(_, _, prefs, _)
            | Self::QueuedTo(_, _, prefs, _)
            | Self::Select(_, prefs, _)
            | Self::Recover(_, prefs)
            | Self::Retry(_, prefs) => Ok(prefs),
            _ => Err("Expected a Workshop model request".into()),
        }
    }

    fn with_connection(self, route: Route) -> Self {
        Self::ViaRelay(RelayCommand {
            command: Box::new(self),
            route,
        })
    }
}

/// A message waiting for the workshop to finish the current round.
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedBrief {
    /// The user's instruction, independent of any later draft.
    pub text: String,
    /// References chosen when the message was queued.
    pub attachments: Vec<PathBuf>,
}

impl QueuedBrief {
    /// Move an existing message to the front without disturbing the order of the others.
    pub fn prioritize(queue: &mut std::collections::VecDeque<Self>, index: usize) -> bool {
        let Some(message) = queue.remove(index) else {
            return false;
        };
        queue.push_front(message);
        true
    }
}

/// Commands accepted by the background workshop owner.
pub enum Command {
    /// A request bound by [Command::via_relay] or [Command::via_chatgpt].
    ViaRelay(RelayCommand),
    /// Create an independent song conversation. Work in the one being left carries on.
    NewThread,
    /// Read local failure details for a candidate in this conversation.
    ToolFailures(String, u64),
    /// Open a conversation by its host-assigned identity. Work in the one being left carries on.
    OpenThread(String),
    /// Rename an exact conversation.
    RenameThread(String, String),
    /// Archive or restore an exact conversation without deleting its artifacts.
    ArchiveThread(String, bool),
    /// Permanently delete an exact conversation and its generated songs.
    DeleteThread(String),
    /// Record explicit human feedback for one finished candidate without starting model work.
    Feedback(String, u64, auris_session::workshop::Feedback),
    /// Submit one natural-language message with model settings captured at submission.
    Send(String, Box<AgentPreferences>, Vec<PathBuf>),
    /// [`Command::Send`] aimed at an exact conversation, which need not be the open one: a
    /// message queued in a conversation the user has left goes out once that one is idle.
    SendTo(String, String, Box<AgentPreferences>, Vec<PathBuf>),
    /// Deliver a waiting brief without replacing a newer draft. The receipt reports
    /// whether the owner accepted the message into this conversation's history.
    QueuedTo(
        String,
        QueuedBrief,
        Box<AgentPreferences>,
        mpsc::Sender<bool>,
    ),
    /// Answer the latest director question without consuming the typed draft or its files.
    AnswerChoice(String, usize, Vec<usize>, Box<AgentPreferences>),
    /// Choose an exact completed candidate without closing the conversation.
    Select(u64, Box<AgentPreferences>, String),
    /// Retry only this candidate in a new artifact directory.
    Retry(u64, Box<AgentPreferences>),
    /// Continue an unfinished candidate from its checkpoint with a fresh recovery budget.
    Recover(u64, Box<AgentPreferences>),
    /// Load a comparison's auditions alongside previously loaded rounds.
    View(usize),
    /// Stop one candidate, or all work when absent.
    Stop(Option<u64>),
    /// Persist a draft only if its captured conversation is still active.
    ThreadDraft(String, String, Vec<PathBuf>),
    /// Enable or disable cross-project preference evidence.
    Memory(bool),
    /// Refresh preferences edited in another application surface.
    ReloadPreferences,
    /// Forget all recorded preferences.
    Forget,
    /// Remove one incorrect or no-longer-relevant preference observation.
    ForgetChoice(String, u64),
}

/// Live production across the open and parked conversations.
#[derive(Default)]
pub struct CompositionProgress {
    /// Number of conversations with an active director.
    pub planning: usize,
    /// Number of active candidates in each host stage.
    pub stages: BTreeMap<String, usize>,
    /// Terminal failures in this worker's lifetime. Restored errors and manual stops do not count.
    pub failures: u64,
    /// Latest bounded terminal diagnostic, including parked threads. Never display it
    /// verbatim in notifications. Use only to select a fixed localized message.
    pub last_failure: Option<Arc<str>>,
    /// Thread that failed, including when it was parked during generation.
    pub last_failure_thread: Option<Arc<str>>,
}

/// Full UI snapshot, containing immutable shared audition buffers.
pub struct Snapshot {
    /// Project-local conversations available to the sidebar, including the archive.
    pub threads: Vec<auris_session::workshop::ThreadInfo>,
    /// Durable conversation and comparison history.
    pub document: Document,
    /// Completed candidates currently available for preview or adoption.
    pub candidates: BTreeMap<u64, Arc<SongCandidate>>,
    /// Checkpoint projects available to open or save once the candidate stops.
    pub checkpoints: BTreeMap<u64, PathBuf>,
    /// Latest in-progress auditions, which cannot be selected or saved as finished songs.
    pub previews: BTreeMap<u64, Preview>,
    /// Nonfatal audition failures; cleared after the next successful audition.
    pub preview_errors: BTreeMap<u64, String>,
    /// Real current stages; absence means the job is not running.
    pub progress: BTreeMap<u64, String>,
    /// When each running job was launched, so a card can count its production time up live on
    /// top of [`auris_session::workshop::Production::seconds`].
    pub running_since: BTreeMap<u64, std::time::Instant>,
    /// Timing intervals that are still open in the current production jobs.
    pub live_timings: BTreeMap<u64, LiveTiming>,
    /// The composer's own latest account of what it is doing, from its report_status calls.
    /// Shown only while its stage is the composer's; see [`Snapshot::status_line`].
    pub status: BTreeMap<u64, String>,
    /// Latest failed result per candidate and tool. Local UI only, never model context.
    /// Absent until inspected. Empty when no local reason was recorded.
    pub tool_failures: BTreeMap<u64, BTreeMap<String, Arc<str>>>,
    /// The director is responding.
    pub planning: bool,
    /// Preference evidence the user may inspect or clear.
    pub preferences: Preferences,
    /// Storage/provider/runtime failure, never silently swallowed.
    pub error: Option<String>,
    /// Conversations whose director or composers are at work, the open one included. A
    /// conversation left while busy keeps working in the background until it is done.
    pub working: BTreeSet<String>,
    /// Window-wide composition state, including activity in parked conversations.
    pub composition: CompositionProgress,
    /// How many commands the owner had handled when this snapshot was taken, to compare with
    /// [`Workshop::sent`]: a snapshot that has caught up has seen the effect of every send.
    pub handled: u64,
}

/// One background owner; dropping it cancels all child workers.
pub struct Workshop {
    sender: mpsc::Sender<Command>,
    receiver: mpsc::Receiver<Snapshot>,
    stopped: Arc<AtomicBool>,
    sent: std::sync::atomic::AtomicU64,
}

impl Snapshot {
    /// The line a running candidate shows: the composer's own words while it is composing,
    /// `None` when the host's stage should be shown instead.
    ///
    /// Planning, rendering, stopping and recovery are the host's work, which the composer cannot
    /// see, so its last line would be stale there; those stages always show the host's label.
    pub fn status_line(&self, id: u64) -> Option<&str> {
        let composing = matches!(
            self.progress.get(&id).map(String::as_str),
            Some("harmony" | "melody" | "sing" | "compose" | "arrange")
        );
        composing
            .then(|| self.status.get(&id))
            .flatten()
            .map(String::as_str)
    }
}

impl Workshop {
    /// Restore the library's last conversation off the UI thread, normally from
    /// [`Store::library`]. When another window already has that conversation open, this window
    /// starts a new one rather than failing, so a second window still reaches the history.
    pub fn start(library: Store, settings: Settings) -> Result<Self, String> {
        let (sender, commands) = mpsc::channel();
        let (events, receiver) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let cancelled = stopped.clone();
        std::thread::Builder::new()
            .name("auris-workshop".into())
            .spawn(move || {
                let result = (|| {
                    let mut store = library.active_thread()?;
                    let lease = match store.lease() {
                        Ok(lease) => lease,
                        Err(_) => {
                            store = library.create_thread()?;
                            store.lease()?
                        }
                    };
                    // Do not overwrite an unreadable history with a fresh default.
                    store.load()?;
                    let mut owner = Owner::new(store, settings, events.clone());
                    owner.lease = Some(lease);
                    owner.run(commands, cancelled);
                    Ok::<(), String>(())
                })();
                if let Err(error) = result {
                    let _ = events.send(Snapshot {
                        threads: Vec::new(),
                        document: Document::default(),
                        candidates: BTreeMap::new(),
                        checkpoints: BTreeMap::new(),
                        previews: BTreeMap::new(),
                        preview_errors: BTreeMap::new(),
                        progress: BTreeMap::new(),
                        running_since: BTreeMap::new(),
                        live_timings: BTreeMap::new(),
                        status: BTreeMap::new(),
                        tool_failures: BTreeMap::new(),
                        planning: false,
                        preferences: Preferences::default(),
                        error: Some(error),
                        working: BTreeSet::new(),
                        composition: CompositionProgress::default(),
                        handled: 0,
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            sender,
            receiver,
            stopped,
            sent: Default::default(),
        })
    }
    /// Queue a command without blocking the window.
    pub fn send(&self, command: Command) -> bool {
        let sent = self.sender.send(command).is_ok();
        if sent {
            self.sent.fetch_add(1, Ordering::AcqRel);
        }
        sent
    }
    /// How many commands this window has handed over; see [`Snapshot::handled`].
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Acquire)
    }
    /// Drain available snapshots; callers should keep the newest.
    pub fn poll(&self) -> Option<Snapshot> {
        self.receiver.try_iter().last()
    }
    /// A workshop with no owner thread: the caller receives its commands and supplies its
    /// snapshots. For a host's tests, which need to see what the window sent and to answer it
    /// without a model behind it.
    pub fn loopback() -> (Self, mpsc::Receiver<Command>, mpsc::Sender<Snapshot>) {
        let (sender, commands) = mpsc::channel();
        let (snapshots, receiver) = mpsc::channel();
        let workshop = Self {
            sender,
            receiver,
            stopped: Arc::new(AtomicBool::new(false)),
            sent: Default::default(),
        };
        (workshop, commands, snapshots)
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// Create an editor conversation with the workshop's readable history and bounded model memory.
/// Run on a storage worker; the returned store and ID are ready for normal conversation navigation.
pub fn handoff(
    folder: PathBuf,
    unsaved: bool,
    library: Store,
    document: Document,
) -> Result<(auris_session::conversations::ConversationStore, String), String> {
    use auris_session::conversations::ConversationStore;
    let store = if unsaved {
        ConversationStore::for_unsaved_document(&folder)?
    } else {
        ConversationStore::for_project(&folder)
    };
    let id = handoff_into(&store, library, document)?;
    Ok((store, id))
}

/// Create a fresh chat in the editor's current store, including app-private recovery stores.
/// This only writes local history. No request is dispatched to a provider.
pub fn handoff_into(
    store: &auris_session::conversations::ConversationStore,
    library: Store,
    document: Document,
) -> Result<String, String> {
    use auris_session::conversations::{ConversationContent, ConversationMessage};
    let mut conversation = store.create()?;
    let mut memory = crate::memory::Memory::default();
    let mut pending = String::new();
    for (index, message) in document.messages.iter().enumerate() {
        conversation.transcript.messages.push(ConversationMessage {
            id: index as u64,
            model: String::new(),
            content: if message.user {
                if !pending.is_empty() {
                    pending.push('\n');
                }
                pending.push_str(&message.text);
                for reference in &message.references {
                    pending.push('\n');
                    pending.push_str(&reference.text);
                }
                ConversationContent::User {
                    text: message.text.clone(),
                    attachments: store.capture_attachments(
                        &conversation.info.id,
                        &library
                            .thread(if document.thread_id.is_empty() {
                                "default"
                            } else {
                                &document.thread_id
                            })?
                            .owned_attachments(&message.attachments),
                    )?,
                }
            } else {
                memory.push(&pending, &message.text);
                pending.clear();
                ConversationContent::Assistant {
                    text: message.text.clone(),
                }
            },
        });
    }
    if !pending.is_empty() {
        memory.push(&pending, "");
    }
    if let Some(selected) = document
        .rounds
        .iter()
        .flat_map(|r| &r.candidates)
        .find(|c| Some(c.id) == document.selected)
    {
        memory.summary = format!(
            "The user selected this exact song and opened it in the editor. Continue against the current score; do not recreate it. Selection: {}. {}. Assignment: {}",
            selected.direction.title,
            selected.direction.description,
            selected.direction.instructions
        );
    }
    let feedback = feedback_context(&document);
    if !feedback.is_empty() {
        memory.summary.push_str("\nUser-authored song feedback: ");
        memory.summary.push_str(&json!(feedback).to_string());
    }
    conversation.transcript.draft = document.draft;
    conversation.transcript.attachments = document.draft_attachments;
    store.save(&conversation.info.id, &conversation.transcript)?;
    memory.save(&store.memory_path(&conversation.info.id)?)?;
    Ok(conversation.info.id)
}

/// The most projects one conversation may have attached over its whole life.
pub const MAX_CONVERSATION_INPUTS: usize = 12;

/// Whether an attached file is an Auris project, to be kept as an input of a medley or mashup.
pub fn is_project_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("auris"))
}

/// What the director reads, in the conversation, about a project attached to a message: the
/// reference the message carries in place of the file.
pub fn input_reference(input: &InputProject) -> auris_session::workshop::Reference {
    let missing = match input.missing.is_empty() {
        true => String::new(),
        false => format!(" Missing assets: {}.", input.missing.join(", ")),
    };
    auris_session::workshop::Reference {
        path: input.origin.clone(),
        text: format!(
            "Input project {} \"{}\": another Auris song attached for a medley or mashup. Name it by this ID in inputs.{missing} Outline: {}",
            input.id, input.title, input.outline
        ),
        snapshot: None,
    }
}

/// Decode explicitly attached symbolic references once, on the background owner.
fn capture_references(
    paths: &[PathBuf],
) -> Result<Vec<auris_session::workshop::Reference>, String> {
    if paths.len() > crate::ATTACHMENT_COUNT_LIMIT {
        return Err("Too many music references".into());
    }
    let paths: Vec<_> = paths
        .iter()
        .filter(|path| {
            matches!(
                crate::attachment_kind(path),
                Some(crate::AttachmentKind::Midi | crate::AttachmentKind::Text)
            )
        })
        .collect();
    let names: Vec<_> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let decoded = crate::attachments::read_references(
        &names,
        crate::ATTACHMENT_TOTAL_CEILING,
        crate::ATTACHMENT_COUNT_LIMIT,
    )?;
    paths
        .iter()
        .zip(decoded)
        .map(|(path, reference)| match reference {
            crate::attachments::Reference::Text(text) => Ok(auris_session::workshop::Reference {
                path: (*path).clone(),
                text,
                snapshot: None,
            }),
            _ => Err("Expected a symbolic music reference".into()),
        })
        .collect()
}

fn composition_assignment(candidate: &Candidate, document: &Document) -> String {
    let inputs: Vec<_> = document
        .inputs
        .iter()
        .filter(|input| candidate.direction.inputs.contains(&input.id))
        .map(|input| {
            json!({"source": input.id, "title": input.title,
                "outline": serde_json::from_str::<serde_json::Value>(&input.outline).unwrap_or_default(),
                "missing_assets": input.missing})
        })
        .collect();
    json!({"assignment":candidate.direction.instructions,
        "input_projects":(!inputs.is_empty()).then_some(inputs),
        "conversation_summary":conversation_summary(document),
        "conversation":document.model_messages(),
        "user_feedback":feedback_context(document)})
    .to_string()
}

/// The summary standing in for messages no longer passed verbatim, or null when there is none.
fn conversation_summary(document: &Document) -> serde_json::Value {
    if document.digest.is_empty() {
        serde_json::Value::Null
    } else {
        json!(document.digest)
    }
}

fn feedback_context(document: &Document) -> Vec<serde_json::Value> {
    document
        .rounds
        .iter()
        .rev()
        .flat_map(|r| r.candidates.iter().rev())
        .filter_map(|c| {
            c.feedback.as_ref().map(|feedback| {
                json!({
                    "candidate":c.id, "title":c.direction.title,
                    "description":c.direction.description, "rating":feedback.rating,
                    "comment":feedback.comment, "source":"user"
                })
            })
        })
        .take(16)
        .collect()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    reply: String,
    directions: Vec<Direction>,
    #[serde(default)]
    choices: Option<auris_session::choices::ChoiceCard>,
}

fn decision(text: &str) -> Result<Decision, String> {
    if text.len() > 100_000 {
        return Err("Director response is too large".into());
    }
    let text = crate::json_reply::body(text);
    if text.is_empty() {
        return Err("Empty director response".into());
    }
    // Serde data errors can echo arbitrary fields from the model reply.
    let value: Decision = serde_json::from_str(text).map_err(|e| match e.classify() {
        serde_json::error::Category::Eof => "Incomplete director response",
        serde_json::error::Category::Data => "Invalid director fields",
        _ => "Invalid director response",
    })?;
    if value.reply.trim().is_empty()
        || value.reply.chars().count() > 4000
        || value.directions.len() > 3
        || value.directions.iter().any(|d| {
            d.title.trim().is_empty()
                || d.title.chars().count() > 80
                || d.description.chars().count() > 400
                || d.instructions.trim().is_empty()
                || d.instructions.chars().count() > 16000
        })
    {
        return Err("Invalid or oversized composition assignments".into());
    }
    if let Some(choices) = &value.choices {
        choices
            .validate()
            .map_err(|e| format!("Invalid director choices: {e}"))?;
    }
    Ok(value)
}

/// Lift the first run of two to eight numbered lines out of a reply into a multiple-choice card.
///
/// Returns the reply without those lines, and the card; the question is the reply's last
/// remaining line that asks one, or else its last line. `None` when there is no such list, or
/// the list would not make a card a person could answer.
fn numbered_choices(reply: &str) -> Option<(String, auris_session::choices::ChoiceCard)> {
    use auris_session::choices::{ChoiceCard, ChoiceOption, MAX_OPTIONS};
    fn item(line: &str) -> Option<&str> {
        let line = line.trim_start();
        let digits = line
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_digit() || ('０'..='９').contains(c))
            .last()
            .map(|(at, c)| at + c.len_utf8())?;
        let rest = &line[digits..];
        let mark = rest.chars().next()?;
        ['.', ')', '．', '）', '、']
            .contains(&mark)
            .then(|| rest[mark.len_utf8()..].trim())
            .filter(|text| !text.is_empty())
    }
    fn clip(text: &str, limit: usize) -> String {
        text.chars()
            .take(limit)
            .collect::<String>()
            .trim()
            .to_owned()
    }
    let lines: Vec<&str> = reply.lines().collect();
    let start = lines.iter().position(|line| item(line).is_some())?;
    let end = start
        + lines[start..]
            .iter()
            .take_while(|line| item(line).is_some())
            .count();
    if !(2..=MAX_OPTIONS).contains(&(end - start)) {
        return None;
    }
    let options = lines[start..end]
        .iter()
        .filter_map(|line| item(line))
        .map(|text| {
            let text = text.replace("**", "");
            let split = ["：", ": ", " — ", " - "]
                .iter()
                .filter_map(|separator| text.find(separator).map(|at| (at, separator.len())))
                .min();
            let (label, detail) = match split {
                Some((at, width)) if at > 0 => (&text[..at], Some(text[at + width..].trim())),
                _ => (text.as_str(), None),
            };
            ChoiceOption {
                label: clip(label, 80),
                detail: detail.filter(|d| !d.is_empty()).map(|d| clip(d, 200)),
            }
        })
        .collect();
    let rest: Vec<&str> = lines[..start]
        .iter()
        .chain(&lines[end..])
        .copied()
        .collect();
    let spoken: Vec<&str> = rest
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect();
    let question = spoken
        .iter()
        .rev()
        .find(|line| line.ends_with('?') || line.ends_with('？'))
        .or(spoken.last())?;
    let card = ChoiceCard {
        question: clip(question, 200),
        options,
        multiple: true,
    };
    card.validate().ok()?;
    Some((rest.join("\n").trim().to_owned(), card))
}

enum JobEvent {
    Tool(u64, String, Option<Result<(), String>>, ToolObservation),
    ModelWait(u64, Instant, bool),
    /// Input and output tokens one model turn reported.
    Tokens(u64, u64, u64),
    Progress(u64, String),
    Status(u64, String),
    Issue(u64, auris_session::workshop::ProductionIssue),
    Preview(u64, Result<Preview, String>),
    Recovering(u64, u32, String),
    Done(u64, Result<Arc<SongCandidate>, String>),
}

struct ToolObservation {
    call_id: String,
    at: Instant,
}

/// The input and output tokens a worker event reports, if it reports any.
///
/// The CLI backends close each turn with a `usage` event of their own shape; the in-process
/// client puts the turn's totals on its `answer` instead. No backend sends both.
fn turn_tokens(event: &serde_json::Value) -> Option<(u64, u64)> {
    let count = |key: &str| event[key].as_u64().unwrap_or(0);
    let tokens = match event["event"].as_str()? {
        "usage" => (count("input"), count("output")),
        "answer" => (count("total_input_tokens"), count("output_tokens")),
        _ => return None,
    };
    (tokens != (0, 0)).then_some(tokens)
}

// Backends can repeat call notifications while streaming. Count each invocation once,
// and keep IDs local to a request because backends may reuse them.
fn observe_tool_event(
    candidate: u64,
    event: &serde_json::Value,
    at: Instant,
    calls: &mut BTreeMap<String, bool>,
    sender: &mpsc::Sender<JobEvent>,
) {
    let kind = event["event"].as_str().unwrap_or_default();
    if !matches!(kind, "call" | "result") {
        return;
    }
    let name = event["tool"].as_str().unwrap_or_default();
    if name.is_empty() {
        return;
    }
    let id = event["call_id"].as_str().unwrap_or(name).to_owned();
    if let std::collections::btree_map::Entry::Vacant(entry) = calls.entry(id.clone()) {
        entry.insert(false);
        let _ = sender.send(JobEvent::Tool(
            candidate,
            name.into(),
            None,
            ToolObservation {
                call_id: id.clone(),
                at,
            },
        ));
    }
    if kind == "result" && calls.get(&id) == Some(&false) {
        calls.insert(id.clone(), true);
        let _ = sender.send(JobEvent::Tool(
            candidate,
            name.into(),
            Some(if event["ok"] == true {
                Ok(())
            } else {
                Err(composer_log::failure_text(event))
            }),
            ToolObservation { call_id: id, at },
        ));
    }
}
struct Owner {
    lease: Option<std::fs::File>,
    store: Store,
    settings: Settings,
    snapshot: Snapshot,
    events: mpsc::Sender<Snapshot>,
    planner: Option<crate::song_ideas::SongPlanner>,
    conversation_digest: Option<digest::ConversationDigest>,
    preference_digest: Option<digest::PreferenceDigest>,
    /// The furthest summary that failed, so it is not retried until it would cover more.
    conversation_digest_failed: usize,
    preference_digest_failed: usize,
    planned_parent: Option<u64>,
    selection_followup: bool,
    route: Route,
    prefs: AgentPreferences,
    jobs: BTreeMap<u64, Arc<AtomicBool>>,
    waiting: std::collections::VecDeque<(Candidate, AgentPreferences)>,
    job_sender: mpsc::Sender<JobEvent>,
    job_receiver: mpsc::Receiver<JobEvent>,
    handles: Vec<std::thread::JoinHandle<()>>,
    /// Conversations left while their director or composers were still at work, by thread id.
    /// Each keeps its own lease and workers, and is let go once it is idle. Only the open
    /// conversation's map is used; a parked owner's own is always empty.
    parked: BTreeMap<String, Owner>,
    /// Set on a parked owner: it saves what happens, but the window is not looking at it.
    is_parked: bool,
    /// A parked owner saved a change the sidebar may want to show.
    parked_changed: bool,
    /// Commands handled by this window's owner so far; carried across conversation changes.
    handled: u64,
    /// Shared by all the conversation owners in this window, including short-lived parked owners.
    failures: Arc<std::sync::Mutex<FailureState>>,
}

#[derive(Default)]
struct FailureState {
    thread: Option<Arc<str>>,
    count: u64,
    latest: Option<Arc<str>>,
}

impl Drop for Owner {
    /// Cancel and wait for this conversation's workers, so its lease and files are free after.
    fn drop(&mut self) {
        for cancel in self.jobs.values() {
            cancel.store(true, Ordering::Release);
        }
        self.planner = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Owner {
    /// This conversation's own copies of the projects attached to the message being sent,
    /// numbered after its last id. Run here, on the owner's thread, because each is a whole
    /// project opened and saved again.
    fn capture_inputs(&self, paths: &[PathBuf]) -> Result<Vec<InputProject>, String> {
        let held = self.snapshot.document.inputs.len();
        if held + paths.len() > MAX_CONVERSATION_INPUTS {
            return Err(format!(
                "A conversation holds at most {MAX_CONVERSATION_INPUTS} attached projects"
            ));
        }
        let message = self.snapshot.document.messages.len();
        paths
            .iter()
            .zip(self.snapshot.document.next_id + 1..)
            .map(|(path, id)| {
                self.store
                    .capture_input(id, message, path, candidate_options(&self.settings))
            })
            .collect()
    }

    fn new(store: Store, settings: Settings, events: mpsc::Sender<Snapshot>) -> Self {
        let (job_sender, job_receiver) = mpsc::channel();
        let mut error = None;
        let mut document = store.load().unwrap_or_else(|e| {
            error = Some(e);
            Document::default()
        });
        let threads = store.threads().unwrap_or_else(|e| {
            error.get_or_insert(e);
            Vec::new()
        });
        for candidate in document.rounds.iter_mut().flat_map(|r| &mut r.candidates) {
            for usage in candidate.tools.values_mut() {
                usage.interrupt();
            }
            if !candidate.ready && candidate.error.is_none() {
                candidate.error = Some("Production was interrupted; retry this candidate".into());
            }
        }
        let preferences = auris_session::workshop::load_preferences().unwrap_or_else(|e| {
            error = Some(e);
            Preferences::default()
        });
        let mut candidates = BTreeMap::new();
        let baseline = document.continuation_candidate().map(|c| c.id);
        for candidate in document
            .rounds
            .iter()
            .flat_map(|r| &r.candidates)
            .filter(|c| {
                c.ready
                    && (Some(c.id) == baseline
                        || document
                            .rounds
                            .last()
                            .is_some_and(|r| r.candidates.iter().any(|last| last.id == c.id)))
            })
        {
            match SongCandidate::load_workshop(
                &store.candidate_path(candidate.id),
                idea(&candidate.direction),
            ) {
                Ok(song) => {
                    candidates.insert(candidate.id, Arc::new(song));
                }
                Err(e) => error = Some(e),
            }
        }
        let checkpoints = document
            .rounds
            .iter()
            .flat_map(|round| &round.candidates)
            .filter(|candidate| !candidate.ready)
            .filter_map(|candidate| {
                let path = store.candidate_path(candidate.id).join(CHECKPOINT_DOCUMENT);
                path.is_file().then_some((candidate.id, path))
            })
            .collect();
        Self {
            lease: None,
            route: Route::Configured,
            prefs: settings.agent.clone(),
            store,
            settings,
            events,
            planner: None,
            conversation_digest: None,
            preference_digest: None,
            conversation_digest_failed: 0,
            preference_digest_failed: 0,
            planned_parent: None,
            selection_followup: false,
            jobs: BTreeMap::new(),
            waiting: Default::default(),
            job_sender,
            job_receiver,
            handles: Vec::new(),
            parked: BTreeMap::new(),
            is_parked: false,
            parked_changed: false,
            handled: 0,
            failures: Default::default(),
            snapshot: Snapshot {
                threads,
                document,
                candidates,
                checkpoints,
                previews: BTreeMap::new(),
                preview_errors: BTreeMap::new(),
                progress: BTreeMap::new(),
                running_since: BTreeMap::new(),
                live_timings: BTreeMap::new(),
                status: BTreeMap::new(),
                tool_failures: BTreeMap::new(),
                planning: false,
                preferences,
                error,
                working: BTreeSet::new(),
                composition: CompositionProgress::default(),
                handled: 0,
            },
        }
    }
    fn thread_id(&self) -> &str {
        &self.snapshot.document.thread_id
    }
    /// Whether the director or a composer of this conversation is at work.
    fn busy(&self) -> bool {
        self.planner.is_some() || !self.jobs.is_empty()
    }
    fn publish(&mut self, save: bool) {
        if save && let Err(e) = self.store.save(&self.snapshot.document) {
            self.snapshot.error = Some(e);
        }
        if self.is_parked {
            self.parked_changed |= save;
            return;
        }
        let shown = std::iter::once(&self.snapshot.document)
            .chain(self.parked.values().map(|owner| &owner.snapshot.document));
        for document in shown {
            if let Some(thread) = self
                .snapshot
                .threads
                .iter_mut()
                .find(|t| t.id == document.thread_id)
            {
                thread.title = document.sidebar_title();
                thread.archived = document.archived;
            }
        }
        let mut working: BTreeSet<String> = self.parked.keys().cloned().collect();
        if self.busy() {
            working.insert(self.thread_id().to_owned());
        }
        let mut composition = {
            let failures = self.failures.lock().unwrap_or_else(|e| e.into_inner());
            CompositionProgress {
                failures: failures.count,
                last_failure: failures.latest.clone(),
                last_failure_thread: failures.thread.clone(),
                ..Default::default()
            }
        };
        for owner in std::iter::once(&*self).chain(self.parked.values()) {
            composition.planning += usize::from(owner.planner.is_some());
            for stage in owner.snapshot.progress.values() {
                *composition.stages.entry(stage.clone()).or_default() += 1;
            }
        }
        let _ = self.events.send(Snapshot {
            threads: self.snapshot.threads.clone(),
            document: self.snapshot.document.clone(),
            candidates: self.snapshot.candidates.clone(),
            checkpoints: self.snapshot.checkpoints.clone(),
            previews: self.snapshot.previews.clone(),
            preview_errors: self.snapshot.preview_errors.clone(),
            progress: self.snapshot.progress.clone(),
            running_since: self.snapshot.running_since.clone(),
            live_timings: self.snapshot.live_timings.clone(),
            status: self.snapshot.status.clone(),
            tool_failures: self.snapshot.tool_failures.clone(),
            planning: self.planner.is_some(),
            preferences: self.snapshot.preferences.clone(),
            error: self.snapshot.error.clone(),
            working,
            composition,
            handled: self.handled,
        });
    }
    fn run(&mut self, commands: mpsc::Receiver<Command>, stopped: Arc<AtomicBool>) {
        self.publish(false);
        while !stopped.load(Ordering::Acquire) {
            match commands.recv_timeout(Duration::from_millis(25)) {
                Ok(command) => {
                    self.handled += 1;
                    let save = !matches!(command, Command::ToolFailures(..));
                    self.command(command);
                    self.publish(save);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            self.tick();
            self.digest();
            self.tick_parked();
        }
        self.halt();
        // Persist accepted storage-only commands even when the window closes immediately.
        for command in commands.try_iter() {
            if matches!(
                command,
                Command::ThreadDraft(..)
                    | Command::Feedback(..)
                    | Command::NewThread
                    | Command::OpenThread(_)
                    | Command::RenameThread(..)
                    | Command::ArchiveThread(..)
                    | Command::DeleteThread(_)
            ) {
                self.command(command);
            }
        }
        for mut owner in std::mem::take(&mut self.parked).into_values() {
            owner.halt();
            owner.publish(true);
        }
        self.publish(true);
    }
    /// Cancel this conversation's work and wait for its workers to stop.
    fn halt(&mut self) {
        for cancel in self.jobs.values() {
            cancel.store(true, Ordering::Release);
        }
        self.jobs.clear();
        self.waiting.clear();
        self.snapshot.progress.clear();
        self.planner = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
        for usage in self
            .snapshot
            .document
            .rounds
            .iter_mut()
            .flat_map(|r| &mut r.candidates)
            .flat_map(|c| c.tools.values_mut())
        {
            usage.interrupt();
        }
    }
    /// Advance the conversations left at work, and let go of the ones that have finished.
    fn tick_parked(&mut self) {
        if self.parked.is_empty() {
            return;
        }
        let mut changed = false;
        self.parked.retain(|_, owner| {
            owner.tick();
            changed |= std::mem::take(&mut owner.parked_changed);
            let busy = owner.busy();
            changed |= !busy;
            busy
        });
        if changed {
            self.publish(false);
        }
    }
    fn record_failure(&self, error: &str) {
        let mut failures = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        failures.count += 1;
        failures.thread = Some(Arc::from(self.thread_id()));
        // Never keep an unbounded provider response or match a truncated prefix.
        failures.latest = (error.len() <= 1024).then(|| Arc::from(error));
    }

    fn failed_composition(&mut self, error: String) {
        self.record_failure(&error);
        self.snapshot.error = Some(error);
    }

    /// Take in the director's answer and the composers' events for this conversation.
    fn tick(&mut self) {
        if !self.waiting.is_empty() {
            self.start_waiting();
        }
        {
            if let Some(answer) = self.planner.as_mut().and_then(|p| p.poll_text()) {
                self.planner = None;
                match answer.and_then(|text| decision(&text)) {
                    Err(e) => self.failed_composition(e),
                    Ok(mut answer) => {
                        // After "Continue with this song" the suggestions are always a card,
                        // even from a model that wrote them as a numbered list anyway.
                        if self.selection_followup
                            && answer.choices.is_none()
                            && let Some((reply, card)) = numbered_choices(&answer.reply)
                        {
                            answer.reply = reply;
                            answer.choices = Some(card);
                        }
                        self.snapshot.document.messages.push(Message {
                            choices: answer.choices,
                            references: vec![],
                            attachments: Vec::new(),
                            user: false,
                            text: answer.reply,
                        });
                        if !self.selection_followup && !answer.directions.is_empty() {
                            let mut candidates = Vec::new();
                            for mut direction in answer.directions {
                                direction.sources =
                                    usable_sources(&direction.sources, self.planned_parent, |id| {
                                        self.snapshot.candidates.contains_key(&id)
                                    });
                                direction.inputs =
                                    usable_inputs(&direction.inputs, &self.snapshot.document);
                                self.snapshot.document.next_id += 1;
                                candidates.push(Candidate {
                                    id: self.snapshot.document.next_id,
                                    parent: self.planned_parent,
                                    direction,
                                    ready: false,
                                    error: None,
                                    issues: Vec::new(),
                                    recoveries: 0,
                                    tools: Default::default(),
                                    feedback: None,
                                    production: Default::default(),
                                });
                            }
                            self.snapshot.document.rounds.push(Round {
                                after_message: self.snapshot.document.messages.len(),
                                candidates: candidates.clone(),
                            });
                            for candidate in candidates {
                                self.launch(candidate);
                            }
                        }
                    }
                }
                self.publish(true);
            }
            while let Ok(event) = self.job_receiver.try_recv() {
                match event {
                    JobEvent::Tool(id, name, result, observed) if self.jobs.contains_key(&id) => {
                        if let Some(candidate) = self
                            .snapshot
                            .document
                            .rounds
                            .iter_mut()
                            .flat_map(|r| &mut r.candidates)
                            .find(|c| c.id == id)
                        {
                            let elapsed_us =
                                match (self.snapshot.live_timings.get_mut(&id), &result) {
                                    (Some(timing), None) => {
                                        timing.tool_started(
                                            &mut candidate.production.timing,
                                            observed.at,
                                            observed.call_id,
                                            name.clone(),
                                        );
                                        0
                                    }
                                    (Some(timing), Some(_)) => timing.tool_finished(
                                        &mut candidate.production.timing,
                                        observed.at,
                                        &observed.call_id,
                                    ),
                                    (None, _) => 0,
                                };
                            let usage = candidate.tools.entry(name.clone()).or_default();
                            usage.elapsed_us = usage.elapsed_us.saturating_add(elapsed_us);
                            match result {
                                None => usage.total += 1,
                                Some(Ok(())) => usage.succeeded += 1,
                                Some(Err(reason)) => {
                                    usage.failed += 1;
                                    self.snapshot
                                        .tool_failures
                                        .entry(id)
                                        .or_default()
                                        .insert(name, reason.into());
                                }
                            }
                        }
                        self.publish(true);
                    }
                    JobEvent::ModelWait(id, at, waiting) if self.jobs.contains_key(&id) => {
                        if let Some(timing) = self.snapshot.live_timings.get_mut(&id)
                            && let Some(candidate) = self
                                .snapshot
                                .document
                                .rounds
                                .iter_mut()
                                .flat_map(|r| &mut r.candidates)
                                .find(|c| c.id == id)
                        {
                            if waiting {
                                timing.model_wait(&mut candidate.production.timing, at, true);
                            } else {
                                timing.end_attempt(
                                    &mut candidate.production.timing,
                                    &mut candidate.tools,
                                    at,
                                );
                            }
                            self.publish(true);
                        }
                    }
                    JobEvent::Tokens(id, input, output) if self.jobs.contains_key(&id) => {
                        if let Some(candidate) = self
                            .snapshot
                            .document
                            .rounds
                            .iter_mut()
                            .flat_map(|r| &mut r.candidates)
                            .find(|c| c.id == id)
                        {
                            let production = &mut candidate.production;
                            production.input_tokens += input;
                            production.output_tokens += output;
                        }
                        self.publish(true);
                    }
                    JobEvent::Preview(id, result)
                        if self
                            .jobs
                            .get(&id)
                            .is_some_and(|c| !c.load(Ordering::Acquire)) =>
                    {
                        match result {
                            Ok(preview) => {
                                self.snapshot.preview_errors.remove(&id);
                                self.snapshot.previews.insert(id, preview);
                            }
                            Err(error) => {
                                self.snapshot.preview_errors.insert(id, error);
                            }
                        }
                        self.publish(false);
                    }
                    JobEvent::Recovering(id, count, error) if self.jobs.contains_key(&id) => {
                        if let Some(candidate) = self
                            .snapshot
                            .document
                            .rounds
                            .iter_mut()
                            .flat_map(|r| &mut r.candidates)
                            .find(|c| c.id == id)
                        {
                            candidate.recoveries = count;
                            if let Some(timing) = self.snapshot.live_timings.get_mut(&id) {
                                timing.end_attempt(
                                    &mut candidate.production.timing,
                                    &mut candidate.tools,
                                    Instant::now(),
                                );
                            }
                            for usage in candidate.tools.values_mut() {
                                usage.interrupt();
                            }
                            candidate.error = Some(error);
                        }
                        if !self.jobs[&id].load(Ordering::Acquire) {
                            self.snapshot.progress.insert(id, "recovering".into());
                        }
                        // A new attempt has not said what it is doing yet.
                        self.snapshot.status.remove(&id);
                        self.publish(true);
                    }
                    JobEvent::Progress(id, stage) if self.jobs.contains_key(&id) => {
                        if stage == "planning" {
                            self.snapshot.status.remove(&id);
                        }
                        if !self.jobs[&id].load(Ordering::Acquire) {
                            self.snapshot.progress.insert(id, stage);
                            self.parked_changed |= self.is_parked;
                            self.publish(false);
                        }
                    }
                    JobEvent::Issue(id, issue) if self.jobs.contains_key(&id) => {
                        if let Some(candidate) = self
                            .snapshot
                            .document
                            .rounds
                            .iter_mut()
                            .flat_map(|r| &mut r.candidates)
                            .find(|c| c.id == id)
                        {
                            candidate.record_issue(issue);
                            self.publish(true);
                        }
                    }
                    JobEvent::Status(id, status) if self.jobs.contains_key(&id) => {
                        self.snapshot.status.insert(id, status);
                        self.publish(false);
                    }
                    JobEvent::Done(id, result) => {
                        let cancelled = self
                            .jobs
                            .remove(&id)
                            .is_none_or(|c| c.load(Ordering::Acquire));
                        if !cancelled && let Err(error) = &result {
                            self.record_failure(error);
                        }
                        self.snapshot.progress.remove(&id);
                        self.snapshot.status.remove(&id);
                        let started = self.snapshot.running_since.remove(&id);
                        let timing = self.snapshot.live_timings.remove(&id);
                        // A single completed edit advances the selected song. Comparisons,
                        // older recovery jobs and a selection changed during production do not.
                        let advance_selection = !cancelled
                            && result.is_ok()
                            && self.snapshot.document.selected.is_some()
                            && self.snapshot.document.rounds.last().is_some_and(|round| {
                                matches!(round.candidates.as_slice(), [candidate]
                                    if candidate.id == id
                                        && candidate.parent == self.snapshot.document.selected)
                            });
                        {
                            let result = if cancelled {
                                Err("Composition stopped".into())
                            } else {
                                result
                            };
                            let entry = self
                                .snapshot
                                .document
                                .rounds
                                .iter_mut()
                                .flat_map(|r| &mut r.candidates)
                                .find(|c| c.id == id);
                            if let Some(entry) = entry {
                                if let Some(mut timing) = timing {
                                    timing.end_attempt(
                                        &mut entry.production.timing,
                                        &mut entry.tools,
                                        Instant::now(),
                                    );
                                }
                                for usage in entry.tools.values_mut() {
                                    usage.interrupt();
                                }
                                if let Some(started) = started {
                                    entry.production.seconds += started.elapsed().as_secs_f64();
                                }
                                match result {
                                    Ok(candidate) => {
                                        entry.ready = true;
                                        entry.error = None;
                                        self.snapshot.checkpoints.remove(&id);
                                        self.snapshot.previews.remove(&id);
                                        self.snapshot.preview_errors.remove(&id);
                                        self.snapshot.candidates.insert(id, candidate);
                                    }
                                    Err(e) => {
                                        let path =
                                            self.store.candidate_path(id).join(CHECKPOINT_DOCUMENT);
                                        if path.is_file() {
                                            self.snapshot.checkpoints.insert(id, path);
                                        }
                                        entry.error = Some(e);
                                    }
                                }
                            }
                        }
                        if advance_selection {
                            self.snapshot.document.selected = Some(id);
                        }
                        self.publish(true);
                    }
                    _ => {}
                }
            }
        }
    }
    /// The conversation a command is addressed to, when it names one.
    fn addressee(command: &Command) -> Option<&str> {
        match command {
            Command::ThreadDraft(thread, ..)
            | Command::Feedback(thread, ..)
            | Command::QueuedTo(thread, ..)
            | Command::SendTo(thread, ..) => Some(thread),
            _ => None,
        }
    }
    fn command(&mut self, command: Command) {
        match command {
            Command::ViaRelay(request) => self.dispatch(*request.command, request.route),
            other => self.dispatch(other, Route::Configured),
        }
    }
    fn submit_brief(
        &mut self,
        text: String,
        prefs: AgentPreferences,
        attachments: Vec<PathBuf>,
        route: Route,
        preserve_draft: bool,
    ) {
        if text.trim().is_empty() || text.chars().count() > 16000 {
            self.failed_composition("Enter 1..16000 characters".into());
            return;
        }
        if !preserve_draft {
            self.snapshot.document.draft = text.clone();
            self.snapshot.document.draft_attachments = attachments.clone();
        }
        self.route = route;
        self.prefs = prefs;
        // The conversation keeps its own copies of project attachments for composers to use.
        let (projects, attachments): (Vec<_>, Vec<_>) = attachments
            .into_iter()
            .partition(|path| is_project_file(path));
        let attachments = match crate::validate_attachments(&self.prefs, &attachments)
            .and_then(|()| self.store.capture_attachments(&attachments))
        {
            Ok(paths) => paths,
            Err(error) => {
                self.failed_composition(error);
                return;
            }
        };
        let mut references = match capture_references(&attachments) {
            Ok(references) => references,
            Err(error) => {
                self.failed_composition(error);
                return;
            }
        };
        self.selection_followup = false;
        self.planned_parent = self
            .snapshot
            .document
            .continuation_candidate()
            .map(|c| c.id);
        self.snapshot.error = None;
        match auris_session::workshop::load_preferences() {
            Ok(preferences) => self.snapshot.preferences = preferences,
            Err(e) => {
                self.failed_composition(e);
                return;
            }
        }
        let inputs = match self.capture_inputs(&projects) {
            Ok(inputs) => inputs,
            Err(error) => {
                self.failed_composition(error);
                return;
            }
        };
        references.extend(inputs.iter().map(input_reference));
        self.snapshot.document.next_id += inputs.len() as u64;
        self.snapshot.document.inputs.extend(inputs);
        if !preserve_draft {
            self.snapshot.document.draft.clear();
            self.snapshot.document.draft_attachments.clear();
        }
        self.snapshot.document.messages.push(Message {
            choices: None,
            user: true,
            text,
            references,
            attachments,
        });
        let selected = self.snapshot.document.continuation_candidate();
        let voices = auris_session::library::voices_with_settings(&self.settings);
        let candidate_history: Vec<_> = self.snapshot.document.rounds.iter().enumerate().map(|(round_index, round)| {
                    json!({"after_message": round.after_message, "candidates": round.candidates.iter().enumerate().map(|(position, candidate)| {
                        json!({"id": candidate.id, "label": auris_session::workshop::candidate_label(round_index, position), "parent": candidate.parent,
                            "title": candidate.direction.title, "description": candidate.direction.description,
                            "feedback": candidate.feedback})
                    }).collect::<Vec<_>>()})
                }).collect();
        let prompt = json!({"conversation_summary": conversation_summary(&self.snapshot.document),
                    "conversation": self.snapshot.document.model_messages(), "selected": selected, "selected_score":self.planned_parent.and_then(|id| self.snapshot.candidates.get(&id)).map(|c| c.workshop_outline()),
                    "candidate_history": candidate_history,
                    "input_projects": input_projects(&self.snapshot.document),
                    "preference_evidence": self.snapshot.preferences.context(), "installed_voices": voices}).to_string();
        let references = self
            .snapshot
            .document
            .messages
            .iter()
            .rev()
            .find(|message| !message.attachments.is_empty())
            .map(|message| message.attachments.as_slice())
            .unwrap_or_default();
        let references = self.store.owned_attachments(references);
        match crate::song_ideas::SongPlanner::conversation_with_attachments(
            self.prefs.clone(),
            prompt,
            &references,
            &self.route,
        ) {
            Ok(planner) => self.planner = Some(planner),
            Err(e) => self.failed_composition(e),
        }
    }

    fn dispatch(&mut self, command: Command, route: Route) {
        if let Some(thread) = Self::addressee(&command)
            && thread != self.thread_id()
            && !self.is_parked
        {
            let thread = thread.to_owned();
            if matches!(command, Command::SendTo(..) | Command::QueuedTo(..))
                && !self.parked.contains_key(&thread)
                && let Err(error) = self.park(&thread)
            {
                self.failed_composition(error);
                return;
            }
            if let Some(owner) = self.parked.get_mut(&thread) {
                owner.dispatch(command, route);
                owner.publish(true);
                return;
            }
        }
        if let Command::QueuedTo(thread, brief, prefs, receipt) = command {
            if thread != self.thread_id() || self.busy() || self.snapshot.document.archived {
                let _ = receipt.send(false);
                return;
            }
            let before = self.snapshot.document.messages.len();
            self.submit_brief(brief.text, *prefs, brief.attachments, route, true);
            let _ = receipt.send(self.snapshot.document.messages.len() > before);
            return;
        }
        let answering = matches!(command, Command::AnswerChoice(..));
        let command = match command {
            Command::AnswerChoice(thread, index, picked, prefs) => {
                let doc = &self.snapshot.document;
                if thread != doc.thread_id || index.checked_add(1) != Some(doc.messages.len()) {
                    return;
                }
                let message = &doc.messages[index];
                let Some(answer) = message
                    .choices
                    .as_ref()
                    .filter(|_| !message.user)
                    .and_then(|card| card.answer(&picked))
                else {
                    return;
                };
                Command::Send(answer, prefs, Vec::new())
            }
            Command::SendTo(_, text, prefs, attachments) => Command::Send(text, prefs, attachments),
            command => command,
        };
        match command {
            Command::ToolFailures(thread, id) => {
                if thread != self.thread_id() {
                    return;
                }
                let Some(candidate) = self
                    .snapshot
                    .document
                    .rounds
                    .iter()
                    .flat_map(|r| &r.candidates)
                    .find(|c| c.id == id)
                else {
                    return;
                };
                let current = self.snapshot.tool_failures.entry(id).or_default();
                if candidate.tools.iter().any(|(name, usage)| {
                    usage.failed > 0 && current.get(name).is_none_or(|text| text.is_empty())
                }) {
                    let mut saved = composer_log::failures(&self.store.candidate_path(id));
                    for (name, usage) in &candidate.tools {
                        if usage.failed > 0 && current.get(name).is_none_or(|text| text.is_empty())
                        {
                            current.insert(name.clone(), saved.remove(name).unwrap_or_default());
                        }
                    }
                }
            }
            Command::NewThread => {
                if let Err(error) = self.change_thread(None) {
                    self.snapshot.error = Some(error);
                }
            }
            Command::OpenThread(id) => {
                if id == self.snapshot.document.thread_id {
                    return;
                }
                if let Err(error) = self.change_thread(Some(&id)) {
                    self.snapshot.error = Some(error);
                }
            }
            Command::RenameThread(id, title) => {
                if let Err(error) = self.update_thread(&id, |document| document.rename(&title)) {
                    self.snapshot.error = Some(error);
                }
            }
            Command::ArchiveThread(id, archived) => {
                if let Err(error) = self.update_thread(&id, |document| {
                    document.archived = archived;
                    Ok(())
                }) {
                    self.snapshot.error = Some(error);
                    return;
                }
                if archived
                    && id == self.snapshot.document.thread_id
                    && let Err(error) = self.leave(&id)
                {
                    self.snapshot.error = Some(error);
                }
            }
            Command::DeleteThread(id) => {
                if id == self.snapshot.document.thread_id
                    && let Err(error) = self.leave(&id)
                {
                    self.snapshot.error = Some(error);
                    return;
                }
                // Deleting a conversation stops its work first: its workers write into it.
                drop(self.parked.remove(&id));
                let deleted = self
                    .store
                    .delete_thread(&id)
                    .and_then(|()| self.store.threads());
                match deleted {
                    Ok(threads) => self.snapshot.threads = threads,
                    Err(error) => self.snapshot.error = Some(error),
                }
            }
            Command::ThreadDraft(thread, text, attachments) => {
                if thread == self.snapshot.document.thread_id {
                    self.snapshot.document.draft = text;
                    self.snapshot.document.draft_attachments = attachments;
                }
            }
            Command::Feedback(thread, id, feedback) => {
                if thread != self.snapshot.document.thread_id {
                    self.snapshot.error = Some("Feedback belongs to another conversation".into());
                    return;
                }
                if let Err(error) = self.snapshot.document.record_feedback(id, feedback) {
                    self.snapshot.error = Some(error);
                }
            }
            Command::Send(text, prefs, attachments)
                if self.planner.is_none() && self.jobs.is_empty() =>
            {
                self.submit_brief(text, *prefs, attachments, route, answering);
            }
            Command::Select(id, prefs, message) if self.snapshot.candidates.contains_key(&id) => {
                if self.selection_followup
                    && self.planner.is_some()
                    && self.snapshot.document.selected == Some(id)
                {
                    return;
                }
                self.planner = None;
                self.snapshot.error = None;
                self.snapshot.document.selected = Some(id);
                if let Some(round) = self
                    .snapshot
                    .document
                    .rounds
                    .iter()
                    .find(|r| r.candidates.iter().any(|c| c.id == id))
                {
                    let chosen = round
                        .candidates
                        .iter()
                        .position(|c| c.id == id)
                        .unwrap_or(0);
                    let selection = Selection {
                        conversation: self.store.identity(),
                        candidate: id,
                        round: round.candidates.first().map_or(id, |c| c.id),
                        context: self
                            .snapshot
                            .document
                            .messages
                            .iter()
                            .take(round.after_message)
                            .filter(|m| m.user)
                            .map(|m| m.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                            .chars()
                            .take(2000)
                            .collect(),
                        alternatives: round
                            .candidates
                            .iter()
                            .map(|c| c.direction.clone())
                            .collect(),
                        chosen,
                    };
                    match auris_session::workshop::update_preferences(|p| p.record(selection)) {
                        Ok(p) => self.snapshot.preferences = p,
                        Err(e) => self.snapshot.error = Some(e),
                    }
                }
                self.route = route;
                self.prefs = *prefs;
                self.selection_followup = true;
                self.planned_parent = Some(id);
                self.snapshot.document.messages.push(Message {
                    choices: None,
                    references: vec![],
                    attachments: Vec::new(),
                    user: true,
                    text: message,
                });
                let selected = self
                    .snapshot
                    .document
                    .rounds
                    .iter()
                    .flat_map(|r| &r.candidates)
                    .find(|c| c.id == id);
                let recorded = self.snapshot.preferences.enabled && self.snapshot.error.is_none();
                let prompt = json!({
                    "event":"candidate_selected",
                    "conversation_summary":conversation_summary(&self.snapshot.document),
                    "conversation":self.snapshot.document.model_messages(),
                    "selected":selected,
                    "selected_score":self.snapshot.candidates[&id].workshop_outline(),
                    "user_feedback":feedback_context(&self.snapshot.document),
                    "preference_recorded":recorded,
                    "instruction":"Acknowledge the selected song and propose 3 to 5 concrete, distinct arrangement or improvement options as a choices card with multiple true, so several can be combined, grounded in this song and the conversation. Ask which to pursue in its question and invite a custom request in reply; do not list the options in reply. Mention preference recording only if preference_recorded is true. Return an empty directions array; selection requests suggestions, not another production batch. Do not claim to have listened."
                }).to_string();
                match crate::song_ideas::SongPlanner::conversation_with_attachments(
                    self.prefs.clone(),
                    prompt,
                    &[],
                    &self.route,
                ) {
                    Ok(planner) => self.planner = Some(planner),
                    Err(e) => self.failed_composition(e),
                }
            }
            Command::Recover(id, prefs)
                if self.jobs.len() < 3
                    && !self.jobs.contains_key(&id)
                    && self.planner.is_none() =>
            {
                let candidate = self
                    .snapshot
                    .document
                    .rounds
                    .iter_mut()
                    .flat_map(|r| &mut r.candidates)
                    .find(|c| c.id == id && !c.ready);
                if let Some(candidate) = candidate {
                    candidate.recoveries = 0;
                    let candidate = candidate.clone();
                    self.route = route;
                    self.prefs = *prefs;
                    self.launch(candidate);
                }
            }
            Command::Retry(id, prefs)
                if self.jobs.len() < 3
                    && !self.jobs.contains_key(&id)
                    && self.planner.is_none() =>
            {
                let candidate = self
                    .snapshot
                    .document
                    .rounds
                    .iter()
                    .flat_map(|r| &r.candidates)
                    .find(|c| c.id == id)
                    .cloned();
                if let Some(mut candidate) = candidate {
                    self.route = route;
                    self.prefs = *prefs;
                    self.snapshot.document.next_id += 1;
                    candidate.id = self.snapshot.document.next_id;
                    candidate.tools.clear();
                    candidate.feedback = None;
                    candidate.ready = false;
                    candidate.error = None;
                    candidate.recoveries = 0;
                    self.snapshot.document.rounds.push(Round {
                        after_message: self.snapshot.document.messages.len(),
                        candidates: vec![candidate.clone()],
                    });
                    self.launch(candidate);
                }
            }
            Command::Stop(id) => {
                if id.is_none() {
                    self.planner = None;
                }
                for (&job, cancel) in &self.jobs {
                    if id.is_none_or(|id| job == id) {
                        cancel.store(true, Ordering::Release);
                        self.snapshot.progress.insert(job, "stopping".into());
                    }
                }
            }
            Command::View(index) => {
                if let Some(round) = self.snapshot.document.rounds.get(index) {
                    for candidate in &round.candidates {
                        if candidate.ready && !self.snapshot.candidates.contains_key(&candidate.id)
                        {
                            match SongCandidate::load_workshop(
                                &self.store.candidate_path(candidate.id),
                                idea(&candidate.direction),
                            ) {
                                Ok(song) => {
                                    self.snapshot
                                        .candidates
                                        .insert(candidate.id, Arc::new(song));
                                }
                                Err(e) => self.snapshot.error = Some(e),
                            }
                        }
                    }
                }
            }
            Command::ReloadPreferences => match auris_session::workshop::load_preferences() {
                Ok(p) => self.snapshot.preferences = p,
                Err(e) => self.snapshot.error = Some(e),
            },
            Command::Memory(enabled) => {
                match auris_session::workshop::update_preferences(|p| p.enabled = enabled) {
                    Ok(p) => self.snapshot.preferences = p,
                    Err(e) => self.snapshot.error = Some(e),
                }
            }
            Command::Forget => {
                self.preference_digest = None;
                self.preference_digest_failed = 0;
                match auris_session::workshop::forget_preferences() {
                    Ok(p) => self.snapshot.preferences = p,
                    Err(e) => self.snapshot.error = Some(e),
                }
            }
            Command::ForgetChoice(conversation, candidate) => {
                match auris_session::workshop::update_preferences(|p| {
                    p.selections
                        .retain(|s| s.conversation != conversation || s.candidate != candidate)
                }) {
                    Ok(p) => self.snapshot.preferences = p,
                    Err(e) => self.snapshot.error = Some(e),
                }
            }
            _ => {}
        }
    }
    /// Apply finished summaries, then start any that have become due while the director is idle.
    fn digest(&mut self) {
        if let Some(job) = &self.conversation_digest
            && let Some(result) = job.poll(&mut self.snapshot.document)
        {
            let to = job.to();
            self.conversation_digest = None;
            match result {
                Ok(()) => self.publish(true),
                Err(e) => {
                    log::warn!("conversation summary discarded: {e}");
                    self.conversation_digest_failed = to;
                }
            }
        }
        if let Some(job) = &self.preference_digest
            && let Some(result) = job.poll()
        {
            let folded = job.folded();
            self.preference_digest = None;
            match result {
                Ok(preferences) => {
                    self.snapshot.preferences = preferences;
                    self.publish(false);
                }
                Err(e) => {
                    log::warn!("preference summary discarded: {e}");
                    self.preference_digest_failed = folded;
                }
            }
        }
        if self.planner.is_some() || !self.prefs.is_configured() {
            return;
        }
        if self.conversation_digest.is_none()
            && let Some(to) = self.snapshot.document.digest_due()
            && to > self.conversation_digest_failed
        {
            self.conversation_digest = digest::ConversationDigest::start(
                &self.route,
                &self.prefs,
                &self.snapshot.document,
            );
            if self.conversation_digest.is_none() {
                self.conversation_digest_failed = to;
            }
        }
        if self.preference_digest.is_none()
            && let Some(folded) = self.snapshot.preferences.digest_due().map(<[_]>::len)
            && folded > self.preference_digest_failed
        {
            self.preference_digest = digest::PreferenceDigest::start(
                &self.route,
                &self.prefs,
                &self.snapshot.preferences,
            );
            if self.preference_digest.is_none() {
                self.preference_digest_failed = folded;
            }
        }
    }
    /// Move off the open conversation `id` to another unarchived one, or to a new one.
    fn leave(&mut self, id: &str) -> Result<(), String> {
        let next = self
            .snapshot
            .threads
            .iter()
            .find(|t| !t.archived && t.id != id)
            .map(|t| t.id.clone());
        self.change_thread(next.as_deref())
    }
    /// Load a conversation that is not open as a parked owner, holding its lease.
    fn park(&mut self, id: &str) -> Result<(), String> {
        let store = self.store.thread(id)?;
        let lease = store.lease()?;
        store.load()?;
        let mut owner = Self::new(store, self.settings.clone(), self.events.clone());
        owner.lease = Some(lease);
        owner.failures = self.failures.clone();
        owner.is_parked = true;
        self.parked.insert(id.to_owned(), owner);
        Ok(())
    }
    /// Open conversation `id`, or a new one when absent. A conversation still at work is parked
    /// rather than stopped, and one parked earlier is picked up where it is.
    fn change_thread(&mut self, id: Option<&str>) -> Result<(), String> {
        let mut next = match id.and_then(|id| self.parked.remove(id)) {
            Some(mut owner) => {
                if let Err(error) = owner.store.set_active_thread() {
                    self.parked.insert(owner.thread_id().to_owned(), owner);
                    return Err(error);
                }
                owner.is_parked = false;
                owner.parked_changed = false;
                if let Ok(preferences) = auris_session::workshop::load_preferences() {
                    owner.snapshot.preferences = preferences;
                }
                owner
            }
            None => {
                let store = match id {
                    Some(id) => self.store.thread(id)?,
                    None => self.store.create_thread()?,
                };
                store.load()?;
                let lease = store.lease()?;
                store.load()?;
                let mut next = Self::new(store, self.settings.clone(), self.events.clone());
                next.store.set_active_thread()?;
                next.lease = Some(lease);
                next
            }
        };
        self.store.save(&self.snapshot.document)?;
        next.parked = std::mem::take(&mut self.parked);
        next.handled = self.handled;
        next.failures = self.failures.clone();
        let mut previous = std::mem::replace(self, next);
        if let Ok(threads) = self.store.threads() {
            self.snapshot.threads = threads;
        }
        if previous.busy() {
            previous.is_parked = true;
            self.parked
                .insert(previous.thread_id().to_owned(), previous);
        }
        Ok(())
    }
    fn update_thread(
        &mut self,
        id: &str,
        update: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        if id == self.snapshot.document.thread_id {
            update(&mut self.snapshot.document)?;
            self.store.save(&self.snapshot.document)?;
        } else if let Some(owner) = self.parked.get_mut(id) {
            update(&mut owner.snapshot.document)?;
            owner.store.save(&owner.snapshot.document)?;
        } else {
            let store = self.store.thread(id)?;
            let _lease = store.lease()?;
            let mut document = store.load()?;
            update(&mut document)?;
            store.save(&document)?;
        }
        self.snapshot.threads = self.store.threads()?;
        Ok(())
    }
    fn launch(&mut self, candidate: Candidate) {
        if crate::uses_ollama(&self.prefs) {
            self.jobs
                .insert(candidate.id, Arc::new(AtomicBool::new(false)));
            self.snapshot.progress.insert(candidate.id, "queued".into());
            self.waiting.push_back((candidate, self.prefs.clone()));
            self.start_waiting();
        } else {
            self.start_candidate(candidate, self.prefs.clone(), None);
        }
    }

    fn start_waiting(&mut self) {
        self.waiting.retain(|(candidate, _)| {
            if self.jobs[&candidate.id].load(Ordering::Acquire) {
                let _ = self.job_sender.send(JobEvent::Done(
                    candidate.id,
                    Err("Composition stopped".into()),
                ));
                return false;
            }
            true
        });
        while let Some((_, prefs)) = self.waiting.front() {
            let Some(slot) = OllamaSlot::acquire(prefs.ollama.bounded().parallel) else {
                break;
            };
            let (candidate, prefs) = self.waiting.pop_front().unwrap();
            self.start_candidate(candidate, prefs, Some(slot));
            self.publish(false);
        }
    }

    fn start_candidate(
        &mut self,
        mut candidate: Candidate,
        prefs: AgentPreferences,
        slot: Option<OllamaSlot>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.insert(candidate.id, cancel.clone());
        self.snapshot
            .progress
            .insert(candidate.id, "planning".into());
        let started = Instant::now();
        self.snapshot.running_since.insert(candidate.id, started);
        self.snapshot
            .live_timings
            .insert(candidate.id, LiveTiming::new(started));
        let settings = self.settings.clone();
        let route = self.route.clone();
        let sender = self.job_sender.clone();
        let folder = self.store.candidate_path(candidate.id);
        let parent = candidate
            .parent
            .map(|id| self.store.candidate_path(id).join("song/song.auris"));
        let id = candidate.id;
        let after_message = self
            .snapshot
            .document
            .rounds
            .iter()
            .find(|round| round.candidates.iter().any(|c| c.id == id))
            .map_or(self.snapshot.document.messages.len(), |round| {
                round.after_message
            });
        let references = self
            .snapshot
            .document
            .messages
            .iter()
            .take(after_message)
            .rev()
            .find(|message| !message.attachments.is_empty())
            .map(|message| self.store.owned_attachments(&message.attachments))
            .unwrap_or_default();
        candidate.direction.instructions =
            composition_assignment(&candidate, &self.snapshot.document);
        match std::thread::Builder::new()
            .name(format!("auris-composer-{id}"))
            .spawn(move || {
                let _slot = slot;
                let result = recover_candidate(
                    &candidate,
                    &cancel,
                    &sender,
                    wait_for_recovery,
                    |candidate| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            compose_guided(
                                candidate,
                                prefs.clone(),
                                settings.clone(),
                                folder.clone(),
                                parent.clone(),
                                &cancel,
                                &sender,
                                &references,
                                Guidance::Full,
                                &route,
                            )
                        }))
                        .unwrap_or_else(|_| Err(AttemptError::permanent("Candidate worker failed")))
                    },
                )
                .map(Arc::new);
                let _ = sender.send(JobEvent::Done(id, result));
            }) {
            Ok(handle) => self.handles.push(handle),
            Err(e) => {
                self.jobs.remove(&id);
                self.snapshot.progress.remove(&id);
                self.snapshot.running_since.remove(&id);
                self.snapshot.live_timings.remove(&id);
                self.failed_composition(e.to_string());
            }
        }
    }
}

// Parked conversations share the same local inference capacity. A permit lives
// on the composer thread, so cancellation and unwinding also release it.
static OLLAMA_RUNNING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
struct OllamaSlot;

impl OllamaSlot {
    fn acquire(limit: u32) -> Option<Self> {
        OLLAMA_RUNNING
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < limit).then_some(count + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for OllamaSlot {
    fn drop(&mut self) {
        OLLAMA_RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug)]
struct AttemptError {
    message: String,
    retryable: bool,
}

impl AttemptError {
    fn from_event(event: &serde_json::Value) -> Self {
        let message = event["message"].as_str().unwrap_or("Candidate failed");
        // Older workers omit the retry hint. Preserve their recovery behavior,
        // including the independent limit on automatic tool calls.
        if event["retryable"] == false || crate::tool_calls::limit_from_error(message).is_some() {
            Self::permanent(message)
        } else {
            message.into()
        }
    }

    fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
        }
    }
}

impl From<String> for AttemptError {
    fn from(message: String) -> Self {
        Self {
            message,
            retryable: true,
        }
    }
}

impl From<&str> for AttemptError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

fn recover_candidate<T>(
    candidate: &Candidate,
    cancel: &AtomicBool,
    sender: &mpsc::Sender<JobEvent>,
    mut wait: impl FnMut(u32, &AtomicBool) -> bool,
    mut attempt: impl FnMut(&Candidate) -> Result<T, AttemptError>,
) -> Result<T, String> {
    let mut candidate = candidate.clone();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Composition stopped".into());
        }
        match attempt(&candidate) {
            Ok(value) => return Ok(value),
            Err(error) => {
                if cancel.load(Ordering::Acquire)
                    || !error.retryable
                    || candidate.recoveries >= AUTO_RECOVERY_LIMIT
                {
                    return Err(error.message);
                }
                candidate.recoveries += 1;
                candidate.error = Some(error.message.clone());
                let _ = sender.send(JobEvent::Recovering(
                    candidate.id,
                    candidate.recoveries,
                    error.message,
                ));
                if !wait(candidate.recoveries, cancel) {
                    return Err("Composition stopped".into());
                }
            }
        }
    }
}

fn wait_for_recovery(count: u32, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1 << count.min(3));
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    !cancel.load(Ordering::Acquire)
}

/// A finished candidate's production record, beside its song, which `workshop_trial` reads.
const RECORD: &str = "production.json";
/// The record as of the latest checkpoint, which a recovery resumes.
const CHECKPOINT_RECORD: &str = "checkpoint/production.json";

fn read_record(
    path: &std::path::Path,
) -> Result<auris_session::production_record::Record, AttemptError> {
    // Under the lock `keep_record`'s rename takes, since on Windows that rename fails for as long
    // as another thread has the file open. The limit is the ceiling `keep_record` writes under.
    let bytes = auris_session::settings::read_published_file(path, 8 * 1024 * 1024)
        .map_err(|e| AttemptError::permanent(e.to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| AttemptError::permanent(format!("Production record is unreadable: {e}")))
}

/// Sends `message`, or says why the worker could not take it.
///
/// A worker that ended while the host was busy with a long tool leaves its reason queued
/// behind the reply; the bare send error ("The agent worker stopped") would hide it, and the
/// recovery would be told nothing it could act on.
fn reply(
    worker: &crate::Worker,
    log: &mut composer_log::Log,
    message: &str,
) -> Result<(), AttemptError> {
    let Err(stopped) = worker.send(message) else {
        return Ok(());
    };
    let mut reason = None;
    while let Ok(event) = worker.try_recv() {
        log.observe(&event);
        if event["event"] == "error" {
            reason = event["message"].as_str().map(str::to_owned);
        }
    }
    Err(match reason {
        Some(reason) => format!("{reason} ({stopped})"),
        None => stopped,
    }
    .into())
}

fn keep_record(worker: &crate::Worker, path: &std::path::Path) -> Result<(), AttemptError> {
    let record = worker.production_record()?;
    keep_record_value(&record, path)
}

fn keep_record_value(
    record: &auris_session::production_record::Record,
    path: &std::path::Path,
) -> Result<(), AttemptError> {
    let bytes = serde_json::to_vec(record).map_err(|e| AttemptError::permanent(e.to_string()))?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| AttemptError::permanent(e.to_string()))?;
    }
    auris_session::settings::write_config_bytes(path, &bytes)
        .map_err(|e| AttemptError::permanent(e.to_string()))
}

fn save_checkpoint(session: &mut Session, folder: &std::path::Path) -> Result<(), AttemptError> {
    let path = folder.join(CHECKPOINT_DOCUMENT);
    if session.path() == Some(path.as_path()) {
        session
            .save(&path)
            .map_err(|e| AttemptError::permanent(format!("Checkpoint save failed: {e}")))?;
    } else {
        std::fs::create_dir_all(folder).map_err(|e| AttemptError::permanent(e.to_string()))?;
        let report = session
            .save_as(&folder.join("checkpoint.auris"))
            .map_err(|e| AttemptError::permanent(format!("Checkpoint save failed: {e}")))?;
        if !report.uncollected.is_empty() {
            return Err(AttemptError::permanent(
                "Checkpoint assets could not be collected",
            ));
        }
    }
    Ok(())
}

fn idea(direction: &Direction) -> SongIdea {
    SongIdea {
        title: direction.title.clone(),
        description: direction.description.clone(),
        tempo: 120.0,
        key: "C major".into(),
        density: 0.5,
        lead: "piano".into(),
    }
}

/// The private session one composer works in: the sounds the window has, and nothing more.
///
/// A composer is asked for "the Yamaha Grand Piano out of Fluid R3" in the user's words, and the
/// only place it can look is `search_instruments` on this session. A headless session has no
/// SoundFonts at all, so without the shipped fonts and the user's library here a composer could
/// only answer every such request with a built-in synthesiser and an apologetic track name.
/// Tests leave both out for the reason [`SessionOptions::shipped_fonts`] gives.
/// The earlier candidates a direction may restore from: saved ones, other than the parent,
/// each once, at most [`auris_session::source_material::MAX_SOURCES`]. A model's guess at an
/// ID that names nothing is dropped rather than failing the whole assignment.
fn usable_sources(requested: &[u64], parent: Option<u64>, saved: impl Fn(u64) -> bool) -> Vec<u64> {
    let mut sources = Vec::new();
    for &id in requested {
        if Some(id) != parent && saved(id) && !sources.contains(&id) {
            sources.push(id);
        }
    }
    sources.truncate(auris_session::source_material::MAX_SOURCES);
    sources
}

/// The input projects a direction may place bars of: ones this conversation holds, each once, at
/// most [`auris_session::source_material::MAX_INPUTS`]. As with sources, a guessed ID is dropped
/// rather than failing the assignment.
fn usable_inputs(requested: &[u64], document: &Document) -> Vec<u64> {
    let mut inputs = Vec::new();
    for &id in requested {
        if document.inputs.iter().any(|input| input.id == id) && !inputs.contains(&id) {
            inputs.push(id);
        }
    }
    inputs.truncate(auris_session::source_material::MAX_INPUTS);
    inputs
}

/// The input projects the director may name, without their outlines: those travel in the
/// conversation, on the message each was attached to.
fn input_projects(document: &Document) -> Vec<serde_json::Value> {
    document
        .inputs
        .iter()
        .map(|input| {
            json!({"id": input.id, "title": input.title, "attached_with_message": input.message,
                "missing_assets": input.missing})
        })
        .collect()
}

type LibraryOptions = Box<dyn Fn(SessionOptions) -> SessionOptions + Send + Sync>;
static LIBRARY_OPTIONS: std::sync::OnceLock<LibraryOptions> = std::sync::OnceLock::new();

/// Bind the process's app-private library locations before starting any workshops.
/// Resolve mutable preferences on each candidate and input capture, including retakes.
pub fn configure_workshop_libraries(
    resolve: impl Fn(SessionOptions) -> SessionOptions + Send + Sync + 'static,
) {
    LIBRARY_OPTIONS.get_or_init(|| Box::new(resolve));
}

fn candidate_options(settings: &Settings) -> SessionOptions {
    let installed = !cfg!(test);
    let mut options = SessionOptions::headless()
        .with_shipped_fonts(installed)
        // An empty dictionary setting means the shipped one, as it does in the window; a
        // headless session would otherwise read kanji lyrics with nothing at all.
        .with_shipped_dictionary(installed)
        .with_plugin_paths(settings.plugin_paths.clone());
    if installed {
        options = options
            // The window's new document carries a master limiter, and a candidate is one. Without
            // it every composer's first normalize_mix stopped at the loudest peak and asked for a
            // limiter, costing each song a whole-mix render and two model turns.
            .with_master_limiter(true)
            .with_soundfont_library(auris_session::config_dir().join("soundfonts.json"))
            .with_performance_presets(
                auris_session::performance_presets::PerformancePresetBook::path(),
            )
            .with_voice_ranges(auris_session::voice_ranges::VoiceRangeBook::path())
            .with_voice_timbres(auris_session::voice_timbres::VoiceTimbreBook::path());
    }
    if let Some(resolve) = LIBRARY_OPTIONS.get() {
        options = resolve(options);
    }
    options
}

/// Asks the director again for the round a logged conversation held, headless, so its
/// assignments can be compared with the logged ones and composed with [`compose_trial`].
///
/// The request carries what the window sends for a new song: the conversation as `document`
/// holds it, its summary and the installed voices, with no selection, candidate history or
/// preference evidence. It is not part of the application: nothing in the window calls it.
pub fn direct_trial(
    document: &Document,
    prefs: AgentPreferences,
    settings: &Settings,
) -> Result<Vec<Direction>, String> {
    let voices = auris_session::library::voices_with_settings(settings);
    let prompt = json!({"conversation_summary": conversation_summary(document),
        "conversation": document.model_messages(), "selected": null, "selected_score": null,
        "candidate_history": [], "input_projects": input_projects(document),
        "preference_evidence": null, "installed_voices": voices})
    .to_string();
    let mut planner = crate::song_ideas::SongPlanner::conversation(prefs, prompt)?;
    loop {
        if let Some(answer) = planner.poll_text() {
            return Ok(decision(&answer?)?.directions);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How much of Auris's musical guidance a [`compose_trial`] composer receives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Guidance {
    /// Everything the workshop gives: the director's assignment, the phases and their
    /// instructions, the technique documentation and the send-backs on lint and structure.
    #[default]
    Full,
    /// The user's own words and how to work the tools, nothing else: the baseline that says
    /// whether the guidance helps at all. The composer gets [`auris_toolbox::workshop::BARE_COMPOSER`]
    /// for its system prompt and the user's messages for its assignment; the production record
    /// and the documentation are denied, so no phase instructions reach it; a song reported
    /// finished is taken as it is, with what lint and the structure checks find only logged.
    Bare,
}

/// Composes one candidate from a direction, outside any conversation: development tooling for
/// repeating a theme already in the workshop logs after a prompt or tool change.
///
/// The candidate is made exactly as the workshop makes it — the assignment carrying `document`'s
/// conversation, the same isolated session and composer, the same automatic recovery from the
/// checkpoint, the same log in `folder` — so a trial's `composer-log.jsonl` compares line for
/// line with a logged one. Pass the conversation as it stood when the candidate was planned.
/// `parent` continues an earlier song; `progress` hears each stage, tool result and status line
/// as it happens. `guidance` chooses between the workshop's composer and the [`Guidance::Bare`]
/// baseline. It is not part of the application: nothing in the window calls it.
#[expect(
    clippy::too_many_arguments,
    reason = "a trial names every input the workshop would supply"
)]
pub fn compose_trial(
    direction: Direction,
    guidance: Guidance,
    document: &Document,
    prefs: AgentPreferences,
    settings: Settings,
    folder: PathBuf,
    parent: Option<PathBuf>,
    mut progress: impl FnMut(String),
) -> Result<SongCandidate, String> {
    let mut candidate = Candidate {
        id: 1,
        parent: None,
        direction,
        ready: false,
        error: None,
        issues: Vec::new(),
        recoveries: 0,
        tools: Default::default(),
        feedback: None,
        production: Default::default(),
    };
    candidate.direction.instructions = match guidance {
        Guidance::Full => composition_assignment(&candidate, document),
        Guidance::Bare => bare_assignment(document),
    };
    let (sender, receiver) = mpsc::channel();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            recover_candidate(
                &candidate,
                &cancel,
                &sender,
                wait_for_recovery,
                |candidate| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        compose_guided(
                            candidate,
                            prefs.clone(),
                            settings.clone(),
                            folder.clone(),
                            parent.clone(),
                            &cancel,
                            &sender,
                            &[],
                            guidance,
                            &Route::Configured,
                        )
                    }))
                    .unwrap_or_else(|_| Err(AttemptError::permanent("Candidate worker failed")))
                },
            )
        });
        while !worker.is_finished() {
            while let Ok(event) = receiver.try_recv() {
                match event {
                    JobEvent::Progress(_, stage) => progress(format!("stage {stage}")),
                    JobEvent::Status(_, status) => progress(format!("status {status}")),
                    JobEvent::Tool(_, name, Some(ok), _) => progress(format!(
                        "tool {name} {}",
                        if ok.is_ok() { "ok" } else { "FAILED" }
                    )),
                    JobEvent::Recovering(_, count, error) => {
                        progress(format!("recovering ({count}): {error}"))
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        worker
            .join()
            .map_err(|_| "The composer panicked".to_owned())?
    })
}

// Render and voice inference share a conservative process-wide gate; model turns remain parallel.
static AUDIO_WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());
// Foreground audio tools increment this while waiting for or holding AUDIO_WORK so background
// draft previews yield immediately instead of blocking composition.
static FOREGROUND_AUDIO_WAITERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Minimum interval between routine checkpoint writes during editing; milestone tools and phase
/// boundaries still checkpoint immediately, and errors flush any pending dirty state.
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(15);

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "isolated candidate inputs and worker channels"
)]
fn compose(
    candidate: &Candidate,
    prefs: AgentPreferences,
    settings: Settings,
    folder: PathBuf,
    parent: Option<PathBuf>,
    cancel: &AtomicBool,
    sender: &mpsc::Sender<JobEvent>,
    references: &[PathBuf],
) -> Result<SongCandidate, AttemptError> {
    compose_guided(
        candidate,
        prefs,
        settings,
        folder,
        parent,
        cancel,
        sender,
        references,
        Guidance::Full,
        &Route::Configured,
    )
}

/// The user's messages, alone, as a [`Guidance::Bare`] composer's assignment.
fn bare_assignment(document: &Document) -> String {
    let request: Vec<&str> = document
        .model_messages()
        .iter()
        .filter(|message| message.user)
        .map(|message| message.text.as_str())
        .collect();
    json!({"assignment": request, "conversation_summary": conversation_summary(document)})
        .to_string()
}

#[expect(
    clippy::too_many_arguments,
    reason = "isolated candidate inputs and worker channels"
)]
fn compose_guided(
    candidate: &Candidate,
    mut prefs: AgentPreferences,
    settings: Settings,
    folder: PathBuf,
    parent: Option<PathBuf>,
    cancel: &AtomicBool,
    sender: &mpsc::Sender<JobEvent>,
    references: &[PathBuf],
    guidance: Guidance,
    route: &Route,
) -> Result<SongCandidate, AttemptError> {
    if cancel.load(Ordering::Acquire) {
        return Err("Cancelled".into());
    }
    let mut session = Session::new(candidate_options(&settings)).map_err(|e| e.to_string())?;
    if let Some(dictionary) = &settings.japanese_dictionary {
        session
            .set_japanese_dictionary(Some(dictionary))
            .map_err(|e| e.to_string())?;
    }
    if let Some(parent) = &parent {
        let missing = session.open(parent).map_err(|e| e.to_string())?;
        if !missing.is_empty() {
            return Err(AttemptError::permanent(
                "Parent candidate has missing assets",
            ));
        }
    }
    // The original parent remains the reference for protected material and completion.
    let before = session.project().clone();
    let validate_protected = |session: &Session| -> Result<(), AttemptError> {
        for id in &candidate.direction.protected_tracks {
            let original = before
                .tracks
                .iter()
                .find(|t| t.id.0 == *id)
                .and_then(|t| t.kind.note_clips());
            let current = session
                .project()
                .tracks
                .iter()
                .find(|t| t.id.0 == *id)
                .and_then(|t| t.kind.note_clips());
            if original != current {
                return Err(AttemptError::permanent(format!(
                    "The composer changed protected notes on track {id}"
                )));
            }
        }
        Ok(())
    };
    let checkpoint = folder.join(CHECKPOINT_DOCUMENT);
    let checkpoint_exists = checkpoint
        .try_exists()
        .map_err(|e| AttemptError::permanent(e.to_string()))?;
    if checkpoint_exists {
        let missing = session
            .open(&checkpoint)
            .map_err(|e| AttemptError::permanent(e.to_string()))?;
        if !missing.is_empty() {
            return Err(AttemptError::permanent(
                "Checkpoint has missing assets; restore them before recovering",
            ));
        }
    }
    // Only the rig OpenAI-compatible backend and audio-capable Codex models can deliver audio
    // input to the model. Codex probes `inputModalities` at startup and withholds `listen`
    // itself for non-audio models; for every other backend, deny and withhold `listen` here.
    let may_hear = (matches!(prefs.backend.as_str(), "" | "rig")
        && prefs.provider.trim() == "openai")
        || prefs.backend.trim() == "codex";
    let mut deny: Vec<String> = [
        "search_internet",
        "read_web_page",
        "cli_command",
        "cli_file_change",
        "cli_file_read",
    ]
    .into_iter()
    .map(String::from)
    .chain(
        CANDIDATE_NO_EFFECT
            .iter()
            .map(|tool| candidate_operation(tool)),
    )
    .collect();
    if !may_hear {
        deny.push("edit_project.listen".into());
    }
    prefs.policy = auris_session::agent_policy::Policy {
        mode: auris_session::agent_policy::Mode::Edit,
        allow: vec![],
        // Denying the shell outright starts CLI runtimes without their own shell and file
        // tools, so a composer is never offered one only to have it refused.
        deny,
    };
    prefs.system_prompt = match guidance {
        Guidance::Full => format!(
            "{}\n{}",
            crate::system_prompt(&prefs),
            auris_toolbox::workshop::COMPOSER
        ),
        Guidance::Bare => {
            prefs.policy.deny.extend([
                auris_toolbox::live_agent::production_record::NAME.into(),
                auris_toolbox::search_documentation::NAME.into(),
            ]);
            auris_toolbox::workshop::BARE_COMPOSER.into()
        }
    };
    let kept = folder.join(CHECKPOINT_RECORD);
    let mut carried_record = if checkpoint_exists && kept.is_file() {
        // A recovery resumes the record its checkpoint was saved with, phase and roles included.
        Some(read_record(&kept)?)
    } else {
        None
    };
    let mut previews = preview::Renderer::start(candidate.id, sender.clone())?;
    if candidate.direction.protected_tracks.len() > 128
        || candidate
            .direction
            .protected_tracks
            .iter()
            .any(|id| !before.tracks.iter().any(|t| t.id.0 == *id))
    {
        return Err("Protected track is not present in the parent candidate".into());
    }
    session.begin_agent_request(&candidate.direction.instructions);
    let _ = sender.send(JobEvent::Progress(candidate.id, "planning".into()));
    let has_inputs = !candidate.direction.inputs.is_empty();
    let has_sources = !candidate.direction.sources.is_empty() || has_inputs;
    let base_assignment = json!({"assignment":candidate.direction.instructions,
    "budget":budget_brief(prefs.tool_call_limit()),
    "production_report":"When a requested instrument, voice, effect, technique or other requirement is unavailable, substituted, approximated or omitted, include issue:{requested,actual,reason,unmet} in report_status. Use the user language and short single lines. Set unmet true for missing requirements. Include the part in requested. Repeat the same requested key to update after recovery. Do not include logs, paths or secrets.",
    "status":"The user watches this candidate's card and sees only your report_status lines while you work. Always batch report_status in the same tool turn alongside your actual editing calls (never spend a turn calling report_status alone), with one short line in the assignment's language naming the concrete musical work.",
    "sources":(!candidate.direction.sources.is_empty()).then(|| json!({
        "candidates":candidate.direction.sources,
        "instruction":"These earlier versions are loaded read-only. To bring material back, call source_material list, then restore the named clips exactly; never rewrite remembered notes. Re-sing restored singer clips."
    })),
    "input_projects":has_inputs.then(|| json!({
        "sources":candidate.direction.inputs,
        "instruction":auris_toolbox::workshop::INPUT_PROJECTS,
    })),
    "recovery":candidate.error.as_ref().map(|error| json!({
        "last_error":error,
        "instruction":"Inspect the restored score and current resources. Continue only unfinished work; do not duplicate successful edits. Correct the cause of the last failure before completing."
    }))});
    // Earlier versions named by the director, beside this candidate's own folder.
    for &source in &candidate.direction.sources {
        let path = folder
            .parent()
            .unwrap_or(&folder)
            .join(source.to_string())
            .join("song/song.auris");
        session
            .add_source_project(source, &format!("candidate {source}"), &path)
            .map_err(|e| {
                AttemptError::permanent(format!("Source candidate {source} could not be read: {e}"))
            })?;
    }
    // Songs the user attached, in the conversation's own copies beside the candidates.
    for &input in &candidate.direction.inputs {
        let path = folder
            .parent()
            .unwrap_or(&folder)
            .join("inputs")
            .join(input.to_string())
            .join(auris_session::workshop::INPUT_DOCUMENT);
        session
            .add_input_project(input, &format!("input project {input}"), &path)
            .map_err(|e| {
                AttemptError::permanent(format!("Input project {input} could not be read: {e}"))
            })?;
    }
    let mut log = composer_log::Log::open(&folder);
    log.note(
        "assignment",
        json!({"message":base_assignment,"backend":prefs.backend,"model":prefs.model}),
    );
    let mut deadline = ComposerDeadline::for_preferences(Instant::now(), &prefs);
    let mut denials = 0;
    let mut last_failure = String::new();
    let mut tool_calls = BTreeMap::new();
    // The voice's own answer to the last `sing`, kept until a later one succeeds: any
    // successful read clears `last_failure`, and a singer left without a take is otherwise
    // reported only as the absence, not as the engine that refused.
    let mut sing_failure: Option<String> = None;

    // A brand-new full-guidance song runs Score, Arrangement and Mix in three separate fresh
    // sessions with phase-scoped tools, so context stays small instead of growing quadratically
    // across phases. Edits to an existing parent candidate and Bare baseline trials keep one
    // worker.
    let phase_plan: Vec<Option<auris_session::production_record::Phase>> =
        if guidance == Guidance::Full && parent.is_none() {
            use auris_session::production_record::Phase;
            match carried_record
                .as_ref()
                .and_then(|record| record.phase.as_ref())
                .map(|state| state.phase)
            {
                Some(Phase::Mix) => vec![Some(Phase::Mix)],
                Some(Phase::Arrangement) => vec![Some(Phase::Arrangement), Some(Phase::Mix)],
                _ => vec![
                    Some(Phase::Score),
                    Some(Phase::Arrangement),
                    Some(Phase::Mix),
                ],
            }
        } else {
            vec![None]
        };
    let mut completion = String::new();
    let mut last_checkpoint_at: Option<Instant> = None;
    let mut checkpoint_dirty = false;
    for (step_index, phase_scope) in phase_plan.iter().copied().enumerate() {
        use auris_session::production_record::{Operation, Phase};
        let mut phase_prefs = prefs.clone();
        phase_prefs.withheld_tools = match phase_scope {
            Some(phase) => phase_withheld(phase, &prefs.policy.deny, has_sources),
            None => candidate_withheld(&prefs.policy.deny),
        };
        let epoch = Instant::now();
        let worker = route.worker(phase_prefs.clone(), Some(epoch))?;
        wait_for_worker_ready(&worker, cancel, &mut deadline, &mut log)?;
        let hearing = worker.hearing();
        let mut opening = base_assignment.clone();
        let mut score_engaged = false;
        const HOST_SCORE_REASON: &str = "Starting score phase for a new song.";
        match phase_scope {
            Some(Phase::Score) => {
                let mut record = carried_record.take().unwrap_or_default();
                score_engaged = record.roles.is_some()
                    || !record.entries.is_empty()
                    || record
                        .phase
                        .as_ref()
                        .is_some_and(|state| state.phase > Phase::Score)
                    || record
                        .transitions
                        .iter()
                        .any(|transition| transition.reason != HOST_SCORE_REASON);
                let mut inspect_doc = live_inspect_snapshot(&mut session)?;
                if record.phase.as_ref().map(|state| state.phase) != Some(Phase::Score) {
                    record
                        .update_with_document(
                            Operation::EnterPhase {
                                phase: Phase::Score,
                                reason: HOST_SCORE_REASON.into(),
                                writing_order: None,
                            },
                            &inspect_doc,
                        )
                        .map_err(AttemptError::permanent)?;
                }
                worker.seed_production_record(record.clone())?;
                worker.seed_phase_context(
                    inspect_doc.clone(),
                    Some(Phase::Score),
                    Some(Phase::Score),
                )?;
                if let Some(facts) = inspect_doc["phase_facts"].as_object_mut() {
                    facts.remove("score_bars");
                }
                inspect_doc["production_record"] = record.view(&inspect_doc);
                opening["phase_instructions"] = crate::worker::production::phase_instructions_text(
                    Phase::Score,
                    record.phase.as_ref().and_then(|state| state.writing_order),
                    &inspect_doc["style"],
                    hearing,
                    true,
                )
                .into();
                opening["current_project"] = inspect_doc;
                if let Ok(voices) = live_voices_snapshot(&mut session, &settings)
                    && voices["voices"]
                        .as_array()
                        .is_some_and(|list| !list.is_empty())
                {
                    opening["installed_voices"] = voices;
                }
                opening["phase_scope"] = if hearing {
                    json!(
                        "SCORE PHASE ONLY. production_record is already in the score phase, and current_project, phase_instructions, and installed_voices are supplied above (no need to call inspect_project, production_record read/enter_phase, or list_voices first). Complete ONLY the score phase (set style/tempo/meter in one edit_timeline set_style call, write all sections/key/chords in one set_harmony call, create foreground and plain guide tracks with setup_tracks, write melody/lyrics, synthesize vocals if vocal, register roles with production_record set_roles, run melody_shape with score:true clean, then call listen on full representative sections — 4 to 8 bars or named sections such as Verse and Chorus, not 1-2 bar snippets — fix any awkward contour, rhythm or sung diction by ear, and verify edits with compare_to). Do NOT arrange backing tracks or mix — stop and reply briefly once the score phase is complete, and the host will immediately launch dedicated Arrangement and Mix workers in fresh sessions."
                    )
                } else {
                    json!(
                        "SCORE PHASE ONLY. production_record is already in the score phase, and current_project, phase_instructions, and installed_voices are supplied above (no need to call inspect_project, production_record read/enter_phase, or list_voices first). Complete ONLY the score phase (set style/tempo/meter in one edit_timeline set_style call, write all sections/key/chords in one set_harmony call, create foreground and plain guide tracks with setup_tracks, write melody/lyrics, synthesize vocals if vocal, register roles with production_record set_roles, and run melody_shape with score:true clean). Do NOT arrange backing tracks or mix — stop and reply briefly once the score phase is complete, and the host will immediately launch dedicated Arrangement and Mix workers in fresh sessions."
                    )
                };
            }
            Some(phase @ (Phase::Arrangement | Phase::Mix)) => {
                let mut record = carried_record.take().unwrap_or_default();
                let mut inspect_doc = live_inspect_snapshot(&mut session)?;
                ensure_roles_for_handoff(&mut record, &session, &inspect_doc);
                if record.phase.as_ref().map(|state| state.phase) != Some(phase) {
                    let reason = match phase {
                        Phase::Arrangement => {
                            "Score phase complete; host handing off to arrangement phase."
                        }
                        Phase::Mix => "Arrangement phase complete; host handing off to mix phase.",
                        Phase::Score => unreachable!(),
                    };
                    record
                        .update_with_document(
                            Operation::EnterPhase {
                                phase,
                                reason: reason.into(),
                                writing_order: None,
                            },
                            &inspect_doc,
                        )
                        .map_err(AttemptError::permanent)?;
                }
                worker.seed_production_record(record.clone())?;
                worker.seed_phase_context(inspect_doc.clone(), Some(phase), Some(phase))?;
                if let Some(facts) = inspect_doc["phase_facts"].as_object_mut() {
                    facts.remove("score_bars");
                }
                inspect_doc["production_record"] = record.view(&inspect_doc);
                opening["phase_instructions"] = crate::worker::production::phase_instructions_text(
                    phase,
                    None,
                    &inspect_doc["style"],
                    hearing,
                    phase == Phase::Arrangement,
                )
                .into();
                opening["current_project"] = inspect_doc;
                opening["phase_scope"] = match phase {
                    Phase::Arrangement => {
                        let mut by_family = serde_json::Map::new();
                        for listed in session.performance_presets() {
                            by_family
                                .entry(listed.preset.family.name().to_owned())
                                .or_insert_with(|| json!([]))
                                .as_array_mut()
                                .unwrap()
                                .push(json!(listed.preset.name));
                        }
                        opening["performance_presets"] = serde_json::Value::Object(by_family);
                        if hearing {
                            json!(
                                "ARRANGEMENT PHASE ONLY. The score is complete and locked, and production_record is already in the arrangement phase (current_project and performance_presets are supplied above; no need to call inspect_project or enter_phase again). Complete ONLY the arrangement phase (delete the guide track, choose instruments, write section-by-section backing and drums, apply performance presets across tracks in ONE set_performance batch with edits:[{track,preset,...}], add sound-completing inserts like guitar_amp, check arrangement_shape and lint_project, then call listen on full contrasting sections — 4 to 8 bars: a quiet section, the chorus/drop transition, and the ending with include_tail:true — using tracks solo when diagnosing groove or clashes, fixing what sounds weak or harsh, and verifying with compare_to; no separate inspect_audio is needed on ranges listen already covers). Do NOT mix or call normalize_mix; finish with a short summary once the arrangement is complete so the host can hand off immediately to a fresh Mix worker."
                            )
                        } else {
                            json!(
                                "ARRANGEMENT PHASE ONLY. The score is complete and locked, and production_record is already in the arrangement phase (current_project and performance_presets are supplied above; no need to call inspect_project or enter_phase again). Complete ONLY the arrangement phase (delete the guide track, choose instruments, write section-by-section backing and drums, apply performance presets across tracks in ONE set_performance batch with edits:[{track,preset,...}], add sound-completing inserts like guitar_amp, check arrangement_shape and lint_project). Do NOT mix or call normalize_mix; finish with a short summary once the arrangement is complete so the host can hand off immediately to a fresh Mix worker."
                            )
                        }
                    }
                    Phase::Mix => {
                        if let Ok(mixer) = live_mixer_snapshot(&mut session) {
                            opening["current_mixer_graph"] = mixer;
                        }
                        if hearing {
                            json!(
                                "MIX PHASE ONLY. The score and arrangement are complete and locked, and production_record is already in the mix phase (current_project and current_mixer_graph are supplied above; no need to call inspect_project, enter_phase or mixer_graph read first). Balance levels and panning, add style effects and shared reverb/delay return buses, run mix_balance and resolve warnings, run normalize_mix and lint_project with audio true, then call listen on full representative sections (the loudest chorus/drop 4 to 8 bars, a quieter section, and the ending with include_tail:true — not 1-2 bar snippets) to catch and fix balance, masking, harshness or space issues by ear, using tracks solo to isolate clashes, re-running normalize_mix after mix edits, and verifying improvements with compare_to (listen also records full-mix measurement coverage, so no duplicate inspect_audio is needed on ranges listen covers). Finish with a short description in the user's language."
                            )
                        } else {
                            json!(
                                "MIX PHASE ONLY. The score and arrangement are complete and locked, and production_record is already in the mix phase (current_project and current_mixer_graph are supplied above; no need to call inspect_project, enter_phase or mixer_graph read first). Balance levels and panning, add style effects and shared reverb/delay return buses, run mix_balance and resolve warnings, finish with normalize_mix, run lint_project with audio true, and measure the final mix with inspect_audio. Finish with a short description in the user's language."
                            )
                        }
                    }
                    Phase::Score => unreachable!(),
                };
            }
            None => {
                if let Some(record) = carried_record.take() {
                    worker.seed_production_record(record)?;
                }
            }
        }
        if step_index > 0 {
            tool_calls.clear();
            log.begin_request();
        }
        let step_attachments = if step_index == 0 { references } else { &[] };
        let requested_at = Instant::now();
        reply(
            &worker,
            &mut log,
            &json!({"say": opening.to_string(),"policy":phase_prefs.policy,"attachments":step_attachments})
                .to_string(),
        )?;
        let _ = sender.send(JobEvent::ModelWait(candidate.id, requested_at, true));
        let mut lint_sends = 0;
        let mut normalized_in_phase = false;
        let phase_completion = loop {
            if cancel.load(Ordering::Acquire) {
                if checkpoint_dirty {
                    let _ = save_checkpoint(&mut session, &folder);
                    let _ = keep_record(&worker, &folder.join(CHECKPOINT_RECORD));
                }
                log.note("cancelled", json!(null));
                return Err("Cancelled".into());
            }
            if deadline.expired(Instant::now()) {
                if checkpoint_dirty {
                    let _ = save_checkpoint(&mut session, &folder);
                    let _ = keep_record(&worker, &folder.join(CHECKPOINT_RECORD));
                }
                log.note("timed_out", json!(null));
                let reason = if Instant::now().duration_since(deadline.started) > deadline.limit {
                    format!(
                        "Candidate production timed out after {} minutes",
                        deadline.limit.as_secs() / 60
                    )
                } else {
                    format!(
                        "Candidate production timed out after {} seconds without progress",
                        deadline.quiet.as_secs()
                    )
                };
                return Err(reason.into());
            }
            // Capturing is cheap; rendering happens separately while the model keeps composing.
            previews.capture(&mut session);
            let event = match worker.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                Err(_) => return Err("Candidate worker stopped".into()),
            };
            let now = Instant::now();
            let at = event["workshop_elapsed_us"]
                .as_u64()
                .and_then(|elapsed| epoch.checked_add(Duration::from_micros(elapsed)))
                .unwrap_or(now);
            deadline.heard(now);
            observe_tool_event(candidate.id, &event, at, &mut tool_calls, sender);
            if matches!(event["event"].as_str(), Some("answer" | "error" | "ended")) {
                let _ = sender.send(JobEvent::ModelWait(candidate.id, at, false));
            }
            if let Some((input, output)) = turn_tokens(&event) {
                let _ = sender.send(JobEvent::Tokens(candidate.id, input, output));
            }
            log.observe(&event);
            match event["event"].as_str().unwrap_or_default() {
                "permission" => {
                    let allowed = auris_session::agent_policy::Operation::parse(
                        event["tool"].as_str().unwrap_or_default(),
                        &event["args"],
                    )
                    .is_ok_and(|op| {
                        op.name.starts_with("edit_project.")
                            || matches!(
                                op.name.as_str(),
                                "search_instruments"
                                    | "instrument_diagnostics"
                                    | "production_record"
                            )
                            || auris_toolbox::runtime::live_references()
                                .iter()
                                .any(|t| t.name == op.name)
                    });
                    if allowed && event["tool"] == "production_record" {
                        score_engaged = true;
                    }
                    // A refusal is an answer the composer can act on: CLI runtimes reach for their
                    // own shell and file tools (Claude Code reads oversized tool output back from a
                    // file), and one such reach should not discard the whole candidate.
                    log.permission(event["tool"].as_str().unwrap_or_default(), allowed);
                    reply(&worker, &mut log, &json!({"event":"permission_result","id":event["id"],"ok":allowed,
                        "reason":"Isolated candidate: only Auris music tools are available. Do not use shell or file tools; continue with the Auris tools."}).to_string())?;
                    if !allowed {
                        denials += 1;
                        if denials > 8 {
                            return Err(AttemptError::permanent(format!(
                                "Candidate operation was denied: {}",
                                event["tool"].as_str().unwrap_or_default()
                            )));
                        }
                    }
                }
                "edit" if event["command"]["action"] == "report_status" => {
                    // The composer's own words replace the stage guessed from its tool calls.
                    let result = auris_session::live_agent::report_status(
                        event["command"]["status"].as_str().unwrap_or_default(),
                    );
                    let result = result.and_then(|status| {
                        if let Some(value) = event["command"].get("issue").filter(|v| !v.is_null())
                        {
                            let issue: auris_session::workshop::ProductionIssue =
                                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                            issue.validate()?;
                            sender
                                .send(JobEvent::Issue(candidate.id, issue))
                                .map_err(|e| e.to_string())?;
                        }
                        Ok(status)
                    });
                    if let Ok(status) = &result {
                        let _ = sender.send(JobEvent::Status(candidate.id, status.clone()));
                    }
                    let answer = match result {
                        Ok(status) => {
                            json!({"event":"edit_result","ok":true,"text":json!({"shown":status}).to_string()})
                        }
                        Err(error) => json!({"event":"edit_result","ok":false,"text":error}),
                    };
                    reply(&worker, &mut log, &answer.to_string())?;
                }
                "edit" => {
                    let action = event["command"]["action"].as_str().unwrap_or_default();
                    if matches!(
                        action,
                        "set_harmony"
                            | "edit_harmony"
                            | "edit_timeline"
                            | "setup_tracks"
                            | "melody_shape"
                    ) {
                        score_engaged = true;
                    }
                    let stage = match action {
                        "edit_harmony" | "set_harmony" | "suggest_harmony" => "harmony",
                        "edit_notes" | "generate_phrase" | "generate_phrases" => "melody",
                        "sing" | "set_singer_voice" => "sing",
                        "add_track" | "setup_tracks" => "compose",
                        _ => "arrange",
                    };
                    let _ = sender.send(JobEvent::Progress(candidate.id, stage.into()));
                    let lock = match event.get("lock") {
                        Some(lock) => Some(
                            serde_json::from_value::<auris_session::phase::Lock>(lock.clone())
                                .map_err(|e| e.to_string())?,
                        ),
                        None => None,
                    };
                    sync_score_guide_tracks(&mut session, phase_scope, &worker);
                    let result = execute(
                        &mut session,
                        event["command"].clone(),
                        lock.as_ref(),
                        &settings,
                        cancel,
                    );
                    // The tool ran here, holding the loop; its time is work, not silence.
                    deadline.heard(Instant::now());
                    if action == "sing" {
                        sing_failure = result.as_ref().err().cloned();
                    }
                    if action == "normalize_mix" && result.is_ok() {
                        normalized_in_phase = true;
                    }
                    if result.is_ok() && session.is_dirty() {
                        validate_protected(&session)?;
                        checkpoint_dirty = true;
                        let milestone = matches!(
                            action,
                            "sing"
                                | "normalize_mix"
                                | "set_harmony"
                                | "setup_tracks"
                                | "generate_phrases"
                        );
                        let due =
                            last_checkpoint_at.is_none_or(|at| at.elapsed() >= CHECKPOINT_INTERVAL);
                        if milestone || due {
                            save_checkpoint(&mut session, &folder)?;
                            keep_record(&worker, &folder.join(CHECKPOINT_RECORD))?;
                            last_checkpoint_at = Some(Instant::now());
                            checkpoint_dirty = false;
                        }
                    }
                    let answer = match result {
                        Ok(text) if action == "inspect_audio" => {
                            json!({"event":"edit_result","ok":true,"inspection":serde_json::from_str::<serde_json::Value>(&text).map_err(|e|e.to_string())?})
                        }
                        Ok(text) if action == "listen" => {
                            json!({"event":"edit_result","ok":true,"audition":serde_json::from_str::<serde_json::Value>(&text).map_err(|e|e.to_string())?})
                        }
                        result => {
                            json!({"event":"edit_result","ok":result.is_ok(),"text":result.unwrap_or_else(|e|e)})
                        }
                    };
                    reply(&worker, &mut log, &answer.to_string())?;
                }
                "result" if event["ok"] == false => {
                    last_failure = event["text"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(1000)
                        .collect();
                }
                "result" if event["ok"] == true => last_failure.clear(),
                "answer" => {
                    // A composer that reports done with warnings left, or with a song short of
                    // what its phases require, is sent back to them a bounded number of times:
                    // instructions alone are skipped by models that finish fast. What still remains
                    // after that is logged, not refused.
                    let record = worker.production_record()?;
                    let mut structure = match phase_scope {
                        Some(Phase::Score) if !score_engaged => vec![],
                        Some(phase) if record.phase.is_some() => {
                            auris_session::production_record::unmet_structure_through(
                                &record, &session, phase,
                            )
                        }
                        Some(_) => vec![],
                        None => unmet_structure(&record, &session),
                    };
                    if phase_scope == Some(Phase::Mix) && !normalized_in_phase {
                        structure.push(json!({
                            "check": "normalize_mix",
                            "phase": "mix",
                            "unmet": ["call normalize_mix after the final sound, note or fader change"]
                        }));
                    }
                    sync_score_guide_tracks(&mut session, phase_scope, &worker);
                    let lint = session.unresolved_lint(LINT_SEND_BACK_FINDINGS);
                    if lint.is_some() || !structure.is_empty() {
                        let unresolved = json!({"lint":lint,"structure":structure});
                        if guidance == Guidance::Full && lint_sends < SEND_BACKS {
                            lint_sends += 1;
                            log.note("send_back", unresolved.clone());
                            let _ = sender.send(JobEvent::Progress(candidate.id, "arrange".into()));
                            deadline.sent_back();
                            tool_calls.clear();
                            log.begin_request();
                            let requested_at = Instant::now();
                            reply(&worker, &mut log, &json!({"say": send_back(&unresolved).to_string(),"policy":phase_prefs.policy})
                                    .to_string(),)?;
                            let _ =
                                sender.send(JobEvent::ModelWait(candidate.id, requested_at, true));
                            continue;
                        }
                        log.note("unresolved", unresolved);
                    }
                    break event["text"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(2000)
                        .collect::<String>();
                }
                "error" => {
                    if checkpoint_dirty {
                        let _ = save_checkpoint(&mut session, &folder);
                        let _ = keep_record(&worker, &folder.join(CHECKPOINT_RECORD));
                    }
                    return Err(AttemptError::from_event(&event));
                }
                "ended" => {
                    if checkpoint_dirty {
                        let _ = save_checkpoint(&mut session, &folder);
                        let _ = keep_record(&worker, &folder.join(CHECKPOINT_RECORD));
                    }
                    return Err("Candidate ended without completing".into());
                }
                _ => {}
            }
        };
        completion = phase_completion;
        let finished_record = worker.production_record()?;
        drop(worker);
        carried_record = Some(finished_record);
        if let Some(record) = &carried_record {
            keep_record_value(record, &folder.join(CHECKPOINT_RECORD))?;
        }
        // If a Score worker never engaged the phased workflow (e.g. a minimal scripted mock test),
        // finish without launching Arrangement or Mix workers.
        if phase_scope == Some(Phase::Score)
            && (!score_engaged
                || carried_record
                    .as_ref()
                    .is_none_or(|record| record.phase.is_none()))
        {
            break;
        }
        if let Some(Some(next_phase)) = phase_plan.get(step_index + 1) {
            save_checkpoint(&mut session, &folder)?;
            last_checkpoint_at = Some(Instant::now());
            checkpoint_dirty = false;
            log.note(
                "phase_split",
                json!({"from": phase_scope, "to": next_phase}),
            );
        }
    }
    // Join before publishing a finished candidate so no late draft can replace its audition.
    drop(previews);
    session.end_agent_request();
    // The composer was given the voice's refusal and could not get past it, so another attempt
    // would only spend the same minutes reaching the same answer: say what refused, and stop.
    if let Some(error) = &sing_failure
        && let Some(track) = session.project().tracks.iter().find(|track| {
            track.kind.is_singer()
                && session.singer_take_state(track.id).ok()
                    != Some(auris_session::SingerTakeState::Current)
        })
    {
        return Err(AttemptError::permanent(format!(
            "Singer {} has no current synthesized take; the voice could not sing: {error}",
            track.name
        )));
    }
    validate_protected(&session)?;
    if let Some(record) = &carried_record {
        keep_record_value(record, &folder.join(RECORD))?;
    }
    if session.project() == &before {
        log.note("unchanged", json!(null));
        return Err(format!(
            "The composer did not make the requested music changes. {completion} {last_failure}"
        )
        .into());
    }
    if !last_failure.is_empty() {
        log.note("unresolved_failure", json!(last_failure));
        return Err(format!("The last tool failure remains unresolved: {last_failure}").into());
    }
    log.note("finished", json!(null));
    drop(log);
    let _ = sender.send(JobEvent::Progress(candidate.id, "render_wait".into()));
    let _gate = audio_gate(cancel)?;
    let _ = sender.send(JobEvent::Progress(candidate.id, "render".into()));
    session
        .finish_workshop_candidate(&folder, idea(&candidate.direction), cancel)
        .map_err(Into::into)
}

/// Waits for a freshly spawned worker's startup preflight (`ready` event) so `worker.hearing()`
/// reflects the model's real audio capability before opening phase instructions are assembled.
fn wait_for_worker_ready(
    worker: &crate::Worker,
    cancel: &AtomicBool,
    deadline: &mut ComposerDeadline,
    log: &mut composer_log::Log,
) -> Result<(), AttemptError> {
    loop {
        if cancel.load(Ordering::Acquire) {
            log.note("cancelled", json!(null));
            return Err("Cancelled".into());
        }
        if deadline.expired(Instant::now()) {
            log.note("timed_out", json!(null));
            return Err("Candidate worker timed out before becoming ready".into());
        }
        match worker.try_recv() {
            Ok(event) => {
                deadline.heard(Instant::now());
                log.observe(&event);
                match event["event"].as_str().unwrap_or_default() {
                    "ready" => return Ok(()),
                    "error" => {
                        let message = event["message"]
                            .as_str()
                            .unwrap_or("Candidate failed")
                            .to_owned();
                        return Err(if crate::tool_calls::limit_from_error(&message).is_some() {
                            AttemptError::permanent(message)
                        } else {
                            message.into()
                        });
                    }
                    "ended" => return Err("Candidate ended before becoming ready".into()),
                    _ => {}
                }
            }
            Err(mpsc::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return Err("Candidate worker stopped".into()),
        }
    }
}

/// The tool allowance as the composer is told it with its assignment.
///
/// A composer that scripts its calls cannot feel them being spent, and one rewrote a song's
/// harmony bar by bar after setting it section by section: the limit has to be known before the
/// plan is made, together with the way of working that keeps well inside it. The tool host adds
/// what is left to every result once it runs low.
fn budget_brief(limit: usize) -> serde_json::Value {
    json!({"tool_calls":limit,
        "rule":"Every Auris tool call counts, reads included, and the candidate stops when the \
            allowance runs out. Work in whole sections and batch aggressively to minimize turns: \
            use set_harmony for all sections in one call, search_instruments_batch for all needed \
            sounds in one call, setup_tracks for all tracks + sound_ids + initial clips in one \
            call, edit_notes across multiple clips in one call (no read_notes needed on empty \
            clips), write_lyrics_batch for multiple vocal clips in one call, generate_phrases for \
            multiple backing/drum sections in one call, and edit_clips for batch clip edits. Do \
            not redo work that already succeeded."})
}

/// How many times a composer is sent back to an unfinished song before it is taken as it is.
const SEND_BACKS: usize = 2;

/// When a composer is given up on and recovered from its last checkpoint.
///
/// A composer that has gone quiet is stuck, and one that has run for very long is costing more
/// than a recovery would. A wall-clock limit alone confused the two: at 900 seconds it cut 45 of
/// 261 logged songs, every one of them mid-work (a median of four seconds since its last
/// event), and each recovery started a new conversation that cost a median 261 seconds and
/// about two million input tokens, while the cut attempt's usage was never reported.
#[derive(Debug, Clone, Copy)]
struct ComposerDeadline {
    quiet: Duration,
    fixed_limit: bool,
    started: Instant,
    heard: Instant,
    limit: Duration,
}

impl ComposerDeadline {
    /// Silence after which a composer is taken to be stuck. A model turn usually takes seconds,
    /// but a planning turn has been seen thinking for 387 seconds before its first call; a tool
    /// run inside this loop holds it, so a long render never counts as silence.
    const QUIET: Duration = Duration::from_secs(600);
    /// The longest a composer runs before it is recovered regardless.
    const LIMIT: Duration = Duration::from_secs(1800);
    /// What a send-back adds to the limit, for the work it asks for.
    const SEND_BACK: Duration = Duration::from_secs(300);

    fn new(now: Instant) -> Self {
        Self {
            started: now,
            heard: now,
            limit: Self::LIMIT,
            quiet: Self::QUIET,
            fixed_limit: false,
        }
    }

    fn for_preferences(now: Instant, prefs: &AgentPreferences) -> Self {
        let mut deadline = Self::new(now);
        if crate::uses_ollama(prefs) {
            let settings = prefs.ollama.bounded();
            deadline.quiet = settings.idle_timeout() + Duration::from_secs(30);
            deadline.limit = Duration::from_secs(u64::from(settings.candidate_minutes) * 60);
            deadline.fixed_limit = true;
        }
        deadline
    }

    /// The composer said something.
    fn heard(&mut self, now: Instant) {
        self.heard = now;
    }

    /// The composer was sent back to its song.
    fn sent_back(&mut self) {
        if !self.fixed_limit {
            self.limit += Self::SEND_BACK;
        }
    }

    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.heard) > self.quiet
            || now.saturating_duration_since(self.started) > self.limit
    }
}

/// How many lint findings a send-back lists; the counts by rule cover the rest.
const LINT_SEND_BACK_FINDINGS: usize = 12;

/// What a song reported finished still lacks: the unmet structural checks of every phase its
/// record reached, and the mix phase itself.
fn unmet_structure(
    record: &auris_session::production_record::Record,
    session: &Session,
) -> Vec<serde_json::Value> {
    use auris_session::production_record::Phase;
    let mut unmet = auris_session::production_record::unmet_structure(record, session);
    if record
        .phase
        .as_ref()
        .is_some_and(|state| state.reached < Phase::Mix)
    {
        unmet.push(json!({"check":"mix_reached","unmet":["the song was not arranged and mixed: enter the arrangement and mix phases"]}));
    }
    unmet
}

/// The message that sends a composer back to what its finished song still lacks.
fn send_back(unresolved: &serde_json::Value) -> serde_json::Value {
    json!({
        "host_check": "The host checked the song you reported finished and found it incomplete: lint warnings or errors that remain, structural phase checks that are unmet, or both. Complete it now, then finish with your final report again.",
        "unresolved": unresolved,
        "instruction": "For structure, do the missing work the assignment asks for: write the remaining sections, melody and lyrics, replace the guide, arrange and mix; production_record read lists the phase checks. When a score check such as melody_develops is among several unmet, do it first and go on to the arrangement and the mix afterwards: a score change made after the mix means singing and balancing the song again. melody_develops is a score change: production_record enter_phase score, rewrite the lead's entries, note values and restated lines as its melody_shape warnings say, sing it again, then fix the parts over the changed bars. drums_follow_sections is an arrangement change: rewrite the drum notes' velocities by section with edit_notes, since set_performance does not change them: every verse and a bridge softer, every chorus harder, the last chorus hardest, the accents within the bar kept, until arrangement_shape no longer reports a chorus struck no harder than a verse. For lint, run lint_project for the full list with ids; apply_lint_fixes takes the obvious fixes, and a finding without one needs your own edit. A change to locked material needs production_record enter_phase to the phase that owns it, with this check as the reason. A warning you keep on purpose: name it and say why in your final report. Do not redo finished work.",
    })
}

struct ForegroundAudioGuard {
    _gate: std::sync::MutexGuard<'static, ()>,
}

impl Drop for ForegroundAudioGuard {
    fn drop(&mut self) {
        FOREGROUND_AUDIO_WAITERS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) fn foreground_audio_waiting() -> bool {
    FOREGROUND_AUDIO_WAITERS.load(Ordering::Acquire) > 0
}

pub(super) fn try_audio_gate_for_preview() -> Option<std::sync::MutexGuard<'static, ()>> {
    if foreground_audio_waiting() {
        return None;
    }
    AUDIO_WORK.try_lock().ok()
}

fn audio_gate(cancel: &AtomicBool) -> Result<ForegroundAudioGuard, String> {
    struct Waiter;
    impl Drop for Waiter {
        fn drop(&mut self) {
            FOREGROUND_AUDIO_WAITERS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    FOREGROUND_AUDIO_WAITERS.fetch_add(1, Ordering::AcqRel);
    let waiter = Waiter;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        match AUDIO_WORK.try_lock() {
            Ok(gate) => {
                // Transfer the waiter count ownership to ForegroundAudioGuard so previews remain
                // preempted for the full duration of the foreground audio work.
                std::mem::forget(waiter);
                return Ok(ForegroundAudioGuard { _gate: gate });
            }
            Err(std::sync::TryLockError::Poisoned(_)) => return Err("Audio worker failed".into()),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Tools a candidate composer may never use: playback, nested jobs, network and outside files
/// are not child capabilities, so [`execute`] refuses them.
///
/// A composer is offered only tools that work and do something for it (see
/// [`candidate_withheld`]), because a cheaper model reads an offered tool as a usable one:
/// Sonnet spent most of its failed calls on `edit_recipe`, every one of them refused.
pub(crate) const CANDIDATE_REFUSED: &[&str] = &[
    "script_tools",
    "edit_recipe",
    "import_transcription",
    "preview",
    "audio_assets",
    "checkpoints",
    "accompaniment",
];

/// Tools that run inside a candidate but do nothing for it, so its policy denies them: no person
/// answers a choice card or reads an issue draft, no attachment reaches a candidate,
/// and an execution trace is evidence for a person debugging. GPT Luna put a choice card up and
/// ended its turn waiting for a pick that never comes.
///
/// A tool whose effect is read later does not belong here. `set_loop` did once, because nobody
/// plays a candidate's loop: but its audition, its loop-join check and the project it opens as
/// all read the region, so every loop song came out as one that plays once.
///
/// `ignore_lint` belongs here too: it is for a finding the user agreed is deliberate, and no
/// user is there to agree. Sonnet used it to silence 60 findings before declaring the song done,
/// which hid them from the checks that read the candidate afterwards.
const CANDIDATE_NO_EFFECT: &[&str] = &[
    "offer_choices",
    "suggest_issue_report",
    "export_audio_attachment",
    "execution_trace",
    "ignore_lint",
];

/// The permission operation that names every call of one live tool.
fn candidate_operation(tool: &str) -> String {
    if auris_session::agent_policy::OPERATIONS.contains(&tool) {
        tool.to_owned()
    } else {
        format!("edit_project.{tool}")
    }
}

/// The tools left out of a composer's catalog: those [`execute`] refuses, and every tool its
/// deny rules forbid outright, so a refusal and a missing tool cannot drift apart.
fn candidate_withheld(deny: &[String]) -> Vec<String> {
    CANDIDATE_REFUSED
        .iter()
        .map(|tool| (*tool).to_owned())
        .chain(
            deny.iter()
                .filter(|rule| !rule.starts_with("cli_"))
                .map(|rule| {
                    rule.strip_prefix("edit_project.")
                        .unwrap_or(rule)
                        .to_owned()
                }),
        )
        .collect()
}

/// Tools offered in every phase of a split-phase song composition.
const PHASE_COMMON_TOOLS: &[&str] = &[
    "capabilities",
    "inspect_project",
    "inspect_audio",
    "production_record",
    "report_status",
    "lint_project",
    "apply_lint_fixes",
    "tool_help",
    "search_documentation",
    "read_report",
    "listen",
];

/// Additional tools offered only during the Score phase.
const PHASE_SCORE_TOOLS: &[&str] = &[
    "edit_timeline",
    "edit_harmony",
    "set_harmony",
    "set_loop",
    "setup_tracks",
    "add_track",
    "rename_track",
    "remove_track",
    "add_clip",
    "edit_clip",
    "edit_clips",
    "read_notes",
    "edit_notes",
    "generate_phrase",
    "generate_phrases",
    "search_instruments",
    "search_instruments_batch",
    "set_instrument",
    "melody_shape",
    "analyze_lyrics",
    "write_lyrics",
    "write_lyrics_batch",
    "edit_lyrics",
    "edit_vocal_notes",
    "lyric_accent",
    "lyric_rhythm",
    "list_voices",
    "measure_voice_range",
    "search_voices",
    "set_singer_voice",
    "sing",
    "inspect_singer",
    "source_material",
];

/// Additional tools offered only during the Arrangement phase.
const PHASE_ARRANGEMENT_TOOLS: &[&str] = &[
    "setup_tracks",
    "add_track",
    "rename_track",
    "remove_track",
    "layer",
    "search_instruments",
    "search_instruments_batch",
    "set_instrument",
    "inspect_instrument",
    "set_instrument_params",
    "set_drum_assignment",
    "add_clip",
    "edit_clip",
    "edit_clips",
    "read_notes",
    "edit_notes",
    "edit_clip_curve",
    "edit_glissando",
    "generate_phrase",
    "generate_phrases",
    "inspect_performance",
    "set_performance",
    "arrangement_shape",
    "modulation_spectrum",
    "inspect_audio",
    "mixer_graph",
];

/// Additional tools offered only during the Mix phase.
const PHASE_MIX_TOOLS: &[&str] = &[
    "add_track",
    "remove_track",
    "mixer_graph",
    "mix_balance",
    "automation",
    "normalize_mix",
    "inspect_audio",
    "inspect_instrument",
    "set_instrument_params",
];

/// Tools withheld from a single phase worker: everything [`candidate_withheld`] removes, plus
/// every catalog tool outside `phase`'s allowlist, shrinking per-turn tool schema overhead and
/// hiding phase-locked operations that would only fail if called.
fn phase_withheld(
    phase: auris_session::production_record::Phase,
    deny: &[String],
    has_sources: bool,
) -> Vec<String> {
    use auris_session::production_record::Phase;
    let extras = match phase {
        Phase::Score => PHASE_SCORE_TOOLS,
        Phase::Arrangement => PHASE_ARRANGEMENT_TOOLS,
        Phase::Mix => PHASE_MIX_TOOLS,
    };
    let mut withheld = candidate_withheld(deny);
    for tool in crate::host::ToolHost::catalog_for(true) {
        let allowed = PHASE_COMMON_TOOLS.contains(&tool.name.as_str())
            || extras.contains(&tool.name.as_str())
            || (has_sources && tool.name == "source_material");
        if !allowed && !withheld.contains(&tool.name) {
            withheld.push(tool.name);
        }
    }
    withheld
}

/// Live `inspect_project` JSON for seeding a phase worker's opening context.
fn live_inspect_snapshot(session: &mut Session) -> Result<serde_json::Value, AttemptError> {
    let text = session
        .agent_command(auris_session::live_agent::Command::Inspect {})
        .map_err(AttemptError::permanent)?;
    serde_json::from_str(&text).map_err(|e| AttemptError::permanent(e.to_string()))
}

/// Live `list_voices` JSON (first page with cached measured ranges) for seeding the Score worker.
fn live_voices_snapshot(
    session: &mut Session,
    settings: &Settings,
) -> Result<serde_json::Value, String> {
    let job = session.begin_agent_vocal(
        auris_session::live_agent::Command::ListVoices {
            offset: 0,
            speaker_offset: 0,
        },
        settings.clone(),
    )?;
    let cancel = AtomicBool::new(false);
    let result = job.run(&cancel)?;
    match session.continue_agent_vocal(result)? {
        auris_session::live_agent::VocalStep::Done(text) => {
            serde_json::from_str(&text).map_err(|e| e.to_string())
        }
        auris_session::live_agent::VocalStep::Work(_) => {
            Err("Unexpected multi-step voice discovery".into())
        }
    }
}

/// Live `mixer_graph read` JSON for seeding the Mix worker's opening context.
fn live_mixer_snapshot(session: &mut Session) -> Result<serde_json::Value, String> {
    let action: auris_session::mixer_graph::commands::GraphAction =
        serde_json::from_value(json!({"kind":"read"})).map_err(|e| e.to_string())?;
    let text = session
        .agent_command(auris_session::live_agent::Command::MixerGraph { operation: action })?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Syncs disposable Score-phase guide tracks onto `session` so temporary sketch voicings do not
/// trigger accompaniment lint warnings before Arrangement replaces them.
fn sync_score_guide_tracks(
    session: &mut Session,
    phase_scope: Option<auris_session::production_record::Phase>,
    worker: &crate::Worker,
) {
    use auris_session::prelude::TrackId;
    if phase_scope != Some(auris_session::production_record::Phase::Score) {
        session.set_guide_tracks(std::iter::empty());
        return;
    }
    let mut guides: Vec<TrackId> = worker
        .production_record()
        .ok()
        .and_then(|record| record.roles)
        .map(|roles| roles.guide.into_iter().map(TrackId).collect())
        .unwrap_or_default();
    if guides.is_empty() {
        for track in &session.project().tracks {
            if !track.kind.is_singer() && track.name.to_ascii_lowercase().contains("guide") {
                guides.push(track.id);
            }
        }
    }
    session.set_guide_tracks(guides);
}

/// Ensures roles are registered before entering Arrangement when Score finished without them.
fn ensure_roles_for_handoff(
    record: &mut auris_session::production_record::Record,
    session: &Session,
    inspect_doc: &serde_json::Value,
) {
    if record.roles.is_some() {
        return;
    }
    let singers: Vec<u64> = session
        .project()
        .tracks
        .iter()
        .filter(|t| t.kind.is_singer())
        .map(|t| t.id.0)
        .collect();
    let foreground = if !singers.is_empty() {
        singers
    } else {
        session
            .project()
            .tracks
            .iter()
            .filter(|t| t.kind.as_instrument().is_some())
            .take(1)
            .map(|t| t.id.0)
            .collect()
    };
    let op = if foreground.is_empty() {
        auris_session::production_record::Operation::SetRoles {
            foreground: vec![],
            guide: vec![],
            no_foreground: Some("Instrumental texture without a single foreground track".into()),
        }
    } else {
        auris_session::production_record::Operation::SetRoles {
            foreground,
            guide: vec![],
            no_foreground: None,
        }
    };
    let _ = record.update_with_document(op, inspect_doc);
}

/// File tools a candidate may use only on paths inside its own project workspace, so they stay
/// offered and are refused anywhere else on disk.
const CANDIDATE_WORKSPACE_FILES: &[&str] = &[
    "render",
    "export_midi",
    "export_timeline",
    "import_audio",
    "load_sample",
    "import_midi",
    "verify_render",
];

fn execute(
    session: &mut Session,
    command: serde_json::Value,
    lock: Option<&auris_session::phase::Lock>,
    settings: &Settings,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let action = command["action"].as_str().unwrap_or_default();
    // A file tool aimed only at the candidate's own project workspace stays inside the private
    // candidate, so it is a child capability like any edit; anywhere else on disk is not.
    let outside_file = CANDIDATE_WORKSPACE_FILES.contains(&action)
        && !serde_json::from_value::<auris_session::live_agent::Command>(command.clone())
            .is_ok_and(|command| command.uses_only_workspace());
    if outside_file || CANDIDATE_REFUSED.contains(&action) {
        return Err("This operation is not available inside candidate production".into());
    }
    let workspace_file = CANDIDATE_WORKSPACE_FILES.contains(&action);
    let vocal = matches!(
        action,
        "list_voices" | "measure_voice_range" | "search_voices" | "set_singer_voice" | "sing"
    );
    let vocal_heavy = matches!(action, "measure_voice_range" | "search_voices" | "sing");
    let command: auris_session::live_agent::Command =
        serde_json::from_value(command).map_err(|e| e.to_string())?;
    if let Some(request) = command.inspection_request() {
        let _gate = audio_gate(cancel)?;
        let report = session.audio_inspection_job(&request)?.run(cancel)?;
        return serde_json::to_string(&report).map_err(|e| e.to_string());
    }
    if let Some(request) = command.listening_request() {
        let _gate = audio_gate(cancel)?;
        let job = session.begin_listening_request(&request)?;
        let result = job.run(cancel)?;
        let audition = session.continue_listening(result)?;
        return serde_json::to_string(&audition).map_err(|e| e.to_string());
    }
    if matches!(
        command,
        auris_session::live_agent::Command::SoundDesign { .. }
            | auris_session::live_agent::Command::MixBalance { .. }
            | auris_session::live_agent::Command::ModulationSpectrum { .. }
    ) {
        let _gate = audio_gate(cancel)?;
        let result = session
            .begin_agent_job(command, settings.clone())?
            .run(cancel)?;
        return match session.continue_agent_job(result, cancel)? {
            auris_session::live_agent::AgentStep::Done(report) => Ok(report),
            auris_session::live_agent::AgentStep::Work(_) => {
                Err("Unexpected sound design continuation".into())
            }
        };
    }
    if workspace_file {
        // Rendering shares the audio budget with other candidates' inspections and preempts
        // background draft previews.
        let _gate = audio_gate(cancel)?;
        return session.agent_command_with_plugin_paths(command, &settings.plugin_paths);
    }
    if matches!(
        command,
        auris_session::live_agent::Command::NormalizeMix { .. }
            | auris_session::live_agent::Command::LintProject { audio: true, .. }
    ) {
        let _gate = audio_gate(cancel)?;
        return session.agent_command_locked(command, lock, &settings.plugin_paths);
    }
    if vocal {
        let _gate = if vocal_heavy {
            Some(audio_gate(cancel)?)
        } else {
            None
        };
        let mut job = session.begin_agent_vocal(command, settings.clone())?;
        loop {
            let result = job.run(cancel)?;
            match session.agent_locked(lock, |session| session.continue_agent_vocal(result))? {
                auris_session::live_agent::VocalStep::Work(next) => job = *next,
                auris_session::live_agent::VocalStep::Done(text) => return Ok(text),
            }
        }
    }
    session.agent_command_locked(command, lock, &settings.plugin_paths)
}

#[cfg(test)]
mod tests {
    /// The first snapshot a freshly started workshop publishes.
    fn first_snapshot(workshop: &super::Workshop) -> super::Snapshot {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(snapshot) = workshop.poll() {
                return snapshot;
            }
            assert!(std::time::Instant::now() < deadline, "no snapshot");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_reply_to_a_worker_that_ended_says_why_it_ended() {
        // A Claude Code that cannot be started ends the worker with its reason queued, as a
        // CLI that cancels a long tool call does while the host is still running it.
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        let prefs = auris_session::AgentPreferences {
            backend: "claude".into(),
            claude_path: missing.display().to_string(),
            ..Default::default()
        };
        let worker = crate::Worker::spawn(prefs, None, true, None).unwrap();
        worker.send(r#"{"say":"Compose"}"#).unwrap();
        let mut log = super::composer_log::Log::open(folder.path());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let error = loop {
            if worker.has_stopped() {
                break super::reply(&worker, &mut log, "{}").unwrap_err().message;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the worker never ended"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(error.ends_with("(The agent worker stopped)"), "{error}");
        assert!(
            error.len() > "(The agent worker stopped)".len() + 1,
            "{error}"
        );
    }

    #[test]
    fn a_composer_is_offered_only_tools_that_work_and_do_something() {
        // A renamed tool would silently fall out of these lists, so each must still be one.
        for tool in super::CANDIDATE_REFUSED
            .iter()
            .chain(super::CANDIDATE_NO_EFFECT)
            .chain(super::CANDIDATE_WORKSPACE_FILES)
        {
            let operation = super::candidate_operation(tool);
            assert!(
                auris_session::agent_policy::OPERATIONS.contains(&operation.as_str()),
                "{tool} is not a live tool"
            );
        }
        let deny: Vec<String> = [
            "search_internet",
            "read_web_page",
            "edit_project.listen",
            "cli_command",
        ]
        .into_iter()
        .map(String::from)
        .chain(
            super::CANDIDATE_NO_EFFECT
                .iter()
                .map(|t| super::candidate_operation(t)),
        )
        .collect();
        let withheld = super::candidate_withheld(&deny);
        assert!(!withheld.iter().any(|tool| tool.starts_with("cli_")));
        let offered: Vec<_> = crate::host::ToolHost::definitions_for(true, &withheld)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        for gone in super::CANDIDATE_REFUSED
            .iter()
            .chain(super::CANDIDATE_NO_EFFECT)
            .chain(&["listen", "search_internet", "read_web_page"])
        {
            assert!(!offered.iter().any(|name| name == gone), "{gone}");
        }
        // Workspace file tools stay usable, and so stay offered.
        for tool in super::CANDIDATE_WORKSPACE_FILES {
            assert!(offered.iter().any(|name| name == tool), "{tool}");
        }
        assert!(offered.iter().any(|name| name == "edit_notes"));
        // The audition and the opened project read the loop, so a composer must be able to set it.
        assert!(offered.iter().any(|name| name == "set_loop"));
    }

    #[test]
    fn phase_catalogs_are_valid_and_shrink_each_phase() {
        use auris_session::production_record::Phase;
        let catalog: Vec<String> = crate::host::ToolHost::catalog_for(true)
            .into_iter()
            .map(|t| t.name)
            .collect();
        for name in super::PHASE_COMMON_TOOLS
            .iter()
            .chain(super::PHASE_SCORE_TOOLS)
            .chain(super::PHASE_ARRANGEMENT_TOOLS)
            .chain(super::PHASE_MIX_TOOLS)
        {
            assert!(
                catalog.iter().any(|c| c == name),
                "phase allowlist names unknown tool {name}"
            );
        }
        let deny = vec!["search_internet".into(), "edit_project.listen".into()];
        let full = crate::host::ToolHost::definitions_for(false, &super::candidate_withheld(&deny));
        let score = crate::host::ToolHost::definitions_for(
            false,
            &super::phase_withheld(Phase::Score, &deny, false),
        );
        let arr = crate::host::ToolHost::definitions_for(
            false,
            &super::phase_withheld(Phase::Arrangement, &deny, false),
        );
        let mix = crate::host::ToolHost::definitions_for(
            false,
            &super::phase_withheld(Phase::Mix, &deny, false),
        );
        assert!(score.len() < full.len() / 2 + 5, "score={}", score.len());
        assert!(arr.len() < full.len() / 2 + 5, "arr={}", arr.len());
        assert!(mix.len() <= 20, "mix={}", mix.len());
        assert!(
            mix.iter()
                .all(|t| t.name != "edit_clip" && t.name != "edit_notes")
        );
        assert!(
            mix.iter()
                .any(|t| t.name == "mixer_graph" && t.name != "sing")
        );
        assert!(mix.iter().any(|t| t.name == "normalize_mix"));
        assert!(
            arr.iter()
                .all(|t| t.name != "sing" && t.name != "normalize_mix")
        );
        assert!(
            score
                .iter()
                .all(|t| t.name != "mixer_graph" && t.name != "normalize_mix")
        );
    }

    #[test]
    fn a_reopened_workshop_lists_every_earlier_conversation() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let library = Store::new(directory.path().into());
        let mut earlier = Document::default();
        earlier.rename("Earlier song").unwrap();
        library.save(&earlier).unwrap();
        let second = library.create_thread().unwrap();
        let mut latest = second.load().unwrap();
        latest.rename("Latest song").unwrap();
        second.save(&latest).unwrap();
        second.set_active_thread().unwrap();

        // A later launch opens the same library, whatever document is behind the window.
        let workshop = Workshop::start(library.clone(), Settings::default()).unwrap();
        let snapshot = first_snapshot(&workshop);
        assert_eq!(snapshot.error, None);
        assert_eq!(snapshot.document.title, "Latest song");
        let mut titles: Vec<_> = snapshot.threads.iter().map(|t| t.title.as_str()).collect();
        titles.sort();
        assert_eq!(titles, ["Earlier song", "Latest song"]);
    }

    #[test]
    fn a_second_window_starts_a_new_conversation_instead_of_failing() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let library = Store::new(directory.path().into());
        let mut earlier = Document::default();
        earlier.rename("Earlier song").unwrap();
        library.save(&earlier).unwrap();
        let _first_window = library.active_thread().unwrap().lease().unwrap();

        let workshop = Workshop::start(library.clone(), Settings::default()).unwrap();
        let snapshot = first_snapshot(&workshop);
        assert_eq!(snapshot.error, None);
        assert_ne!(snapshot.document.thread_id, "default");
        assert!(snapshot.threads.iter().any(|t| t.title == "Earlier song"));
        assert_eq!(library.load().unwrap().title, "Earlier song");
    }

    #[test]
    fn loading_another_round_keeps_earlier_auditions_and_errors() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(
            Store::new(directory.path().into()),
            Settings::default(),
            sender,
        );
        for id in [1, 2] {
            owner.snapshot.document.rounds.push(Round {
                after_message: 0,
                candidates: vec![Candidate { id, ..assignment() }],
            });
            owner.snapshot.previews.insert(
                id,
                Preview {
                    revision: 1,
                    audio: Arc::new(auris_session::prelude::AudioBuffer::stereo(100, 100.0)),
                    timeline: Default::default(),
                },
            );
        }
        owner
            .snapshot
            .preview_errors
            .insert(1, "Earlier diagnostic".into());
        owner.command(Command::View(0));
        owner.command(Command::View(1));
        assert_eq!(owner.snapshot.previews.len(), 2);
        assert_eq!(
            owner.snapshot.preview_errors.get(&1).map(String::as_str),
            Some("Earlier diagnostic")
        );
    }

    #[test]
    fn closing_immediately_after_feedback_keeps_the_rating_and_scoped_draft() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (events, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), events);
        let mut candidate = assignment();
        candidate.ready = true;
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![candidate],
        });
        let (sender, commands) = mpsc::channel();
        sender
            .send(Command::Feedback(
                "default".into(),
                1,
                auris_session::workshop::Feedback {
                    rating: 5,
                    comment: "Keep this melody".into(),
                },
            ))
            .unwrap();
        sender
            .send(Command::ThreadDraft(
                "default".into(),
                "Next request".into(),
                vec![],
            ))
            .unwrap();
        owner.run(commands, Arc::new(AtomicBool::new(true)));
        let restored = store.load().unwrap();
        assert_eq!(
            restored.rounds[0].candidates[0]
                .feedback
                .as_ref()
                .unwrap()
                .rating,
            5
        );
        assert_eq!(restored.draft, "Next request");
    }
    #[test]
    fn switching_threads_preserves_scoped_drafts_and_archiving_is_reversible() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.command(Command::ThreadDraft(
            "default".into(),
            "Original draft".into(),
            vec![],
        ));
        owner.command(Command::NewThread);
        let second = owner.snapshot.document.thread_id.clone();
        assert_ne!(second, "default");
        owner.command(Command::ThreadDraft(
            "default".into(),
            "Stale late draft".into(),
            vec![],
        ));
        assert!(owner.snapshot.document.draft.is_empty());
        owner.command(Command::ThreadDraft(
            second.clone(),
            "Second draft".into(),
            vec![],
        ));
        owner.command(Command::RenameThread(second.clone(), "Second song".into()));
        owner.command(Command::OpenThread("default".into()));
        assert_eq!(owner.snapshot.document.draft, "Original draft");
        owner.command(Command::ArchiveThread(second.clone(), true));
        assert!(
            owner
                .snapshot
                .threads
                .iter()
                .any(|t| t.id == second && t.archived)
        );
        owner.command(Command::ArchiveThread(second.clone(), false));
        owner.command(Command::OpenThread(second.clone()));
        assert_eq!(owner.snapshot.document.draft, "Second draft");
        assert_eq!(owner.snapshot.document.title, "Second song");
        assert_eq!(
            store.active_thread().unwrap().load().unwrap().title,
            "Second song"
        );
    }
    #[test]
    fn a_candidate_keeps_the_time_and_tokens_its_production_spent() {
        use super::*;
        // Each backend's way of saying what a turn cost, and the events that say nothing.
        let usage = json!({"event":"usage","input":1200,"cached_input":900,"output":40});
        let answer = json!({"event":"answer","text":"done","input_tokens":30,"total_input_tokens":300,"output_tokens":12});
        assert_eq!(turn_tokens(&usage), Some((1200, 40)));
        assert_eq!(turn_tokens(&answer), Some((300, 12)));
        assert_eq!(turn_tokens(&json!({"event":"answer","text":"done"})), None);
        assert_eq!(
            turn_tokens(&json!({"event":"call","tool":"add_track"})),
            None
        );

        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _events) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.lease = Some(store.lease().unwrap());
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![assignment()],
        });
        owner.jobs.insert(1, Arc::new(AtomicBool::new(false)));
        let started = Instant::now() - Duration::from_secs(90);
        let at = |seconds| started + Duration::from_secs(seconds);
        owner.snapshot.running_since.insert(1, started);
        owner
            .snapshot
            .live_timings
            .insert(1, LiveTiming::new(started));
        for event in [
            JobEvent::ModelWait(1, at(1), true),
            JobEvent::Tool(
                1,
                "normalize_mix".into(),
                None,
                ToolObservation {
                    call_id: "mix".into(),
                    at: at(5),
                },
            ),
            JobEvent::Tool(
                1,
                "normalize_mix".into(),
                Some(Ok(())),
                ToolObservation {
                    call_id: "mix".into(),
                    at: at(25),
                },
            ),
            JobEvent::ModelWait(1, at(31), false),
            JobEvent::ModelWait(1, at(70), true),
            JobEvent::Tool(
                1,
                "inspect_audio".into(),
                None,
                ToolObservation {
                    call_id: "inspection".into(),
                    at: at(80),
                },
            ),
        ] {
            owner.job_sender.send(event).unwrap();
        }
        // Turns add up, the send-backs and recoveries of one candidate included.
        for (input, output) in [(1200, 40), (300, 12)] {
            owner
                .job_sender
                .send(JobEvent::Tokens(1, input, output))
                .unwrap();
        }
        owner
            .job_sender
            .send(JobEvent::Done(1, Err("Composition stopped".into())))
            .unwrap();
        owner.tick();
        assert!(owner.snapshot.running_since.is_empty());
        assert!(owner.snapshot.live_timings.is_empty());
        let document = store.load().unwrap();
        let candidate = &document.rounds[0].candidates[0];
        let production = candidate.production;
        assert_eq!(
            (production.input_tokens, production.output_tokens),
            (1500, 52)
        );
        assert_eq!(production.tokens(), 1552);
        assert!((90.0..95.0).contains(&production.seconds), "{production:?}");
        assert_eq!(production.timing.model_wait_us, 20_000_000);
        assert!((30_000_000..35_000_000).contains(&production.timing.tool_us));
        assert_eq!(production.timing.other_us(), 40_000_000);
        assert_eq!(candidate.tools["normalize_mix"].elapsed_us, 20_000_000);
        assert_eq!(candidate.tools["inspect_audio"].interrupted, 1);
        assert!(candidate.tools["inspect_audio"].elapsed_us >= 10_000_000);
    }
    #[test]
    fn workshop_tool_failures_are_local_and_scoped_to_the_open_thread() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _events) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![assignment()],
        });
        owner.jobs.insert(1, Arc::new(AtomicBool::new(false)));
        let mut log = composer_log::Log::open(&store.candidate_path(1));
        let mut calls = BTreeMap::new();
        for event in [
            serde_json::json!({"event":"call","call_id":"a","tool":"production_record"}),
            serde_json::json!({"event":"result","call_id":"a","tool":"production_record","ok":false,"text":"missing basis"}),
        ] {
            log.observe(&event);
            observe_tool_event(1, &event, Instant::now(), &mut calls, &owner.job_sender);
        }
        owner.tick();
        assert_eq!(
            &*owner.snapshot.tool_failures[&1]["production_record"],
            "missing basis"
        );
        assert!(
            !serde_json::to_string(&owner.snapshot.document)
                .unwrap()
                .contains("missing basis")
        );
        owner.snapshot.tool_failures.clear();
        owner.snapshot.document.rounds[0].candidates[0]
            .tools
            .insert(
                "missing_log".into(),
                auris_session::workshop::ToolUsage {
                    total: 1,
                    failed: 1,
                    ..Default::default()
                },
            );
        owner.command(Command::ToolFailures("other".into(), 1));
        assert!(owner.snapshot.tool_failures.is_empty());
        owner.command(Command::ToolFailures(owner.thread_id().to_owned(), 1));
        assert!(owner.snapshot.tool_failures[&1]["missing_log"].is_empty());
        assert_eq!(
            &*owner.snapshot.tool_failures[&1]["production_record"],
            "missing basis"
        );
    }

    #[test]
    fn composition_status_survives_parked_failures_without_counting_restored_errors_or_stops() {
        use super::*;

        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let mut restored = assignment();
        restored.error = Some("Failed during a previous launch".into());
        let mut cancelled = assignment();
        cancelled.id = 2;
        store
            .save(&Document {
                rounds: vec![Round {
                    after_message: 0,
                    candidates: vec![restored, cancelled],
                }],
                ..Document::default()
            })
            .unwrap();
        let (sender, events) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.lease = Some(store.lease().unwrap());
        owner.publish(false);
        assert_eq!(events.try_iter().last().unwrap().composition.failures, 0);

        owner.jobs.insert(1, Arc::new(AtomicBool::new(false)));
        owner.jobs.insert(2, Arc::new(AtomicBool::new(true)));
        owner.snapshot.progress.insert(2, "stopping".into());
        owner.command(Command::NewThread);
        let parked = owner.parked["default"].job_sender.clone();
        parked.send(JobEvent::Progress(1, "melody".into())).unwrap();
        owner.tick_parked();
        let progress = events.try_iter().last().unwrap().composition;
        assert_eq!(progress.stages["melody"], 1);
        assert_eq!(progress.stages["stopping"], 1);

        parked
            .send(JobEvent::Done(1, Err("New failure".into())))
            .unwrap();
        parked
            .send(JobEvent::Done(2, Err("Cancelled".into())))
            .unwrap();
        owner.tick_parked();
        assert!(owner.parked.is_empty());
        let progress = events.try_iter().last().unwrap().composition;
        assert!(progress.stages.is_empty());
        assert_eq!(progress.failures, 1);
        assert_eq!(progress.last_failure.as_deref(), Some("New failure"));
        assert_eq!(progress.last_failure_thread.as_deref(), Some("default"));

        owner.command(Command::OpenThread("default".into()));
        owner.publish(false);
        assert_eq!(events.try_iter().last().unwrap().composition.failures, 1);
    }

    #[test]
    fn a_conversation_at_work_keeps_working_while_another_is_open() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, events) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.lease = Some(store.lease().unwrap());
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![assignment()],
        });
        let cancel = Arc::new(AtomicBool::new(false));
        owner.jobs.insert(1, cancel.clone());

        // Leaving a busy conversation is allowed, and its work is neither stopped nor lost.
        owner.command(Command::NewThread);
        let second = owner.snapshot.document.thread_id.clone();
        assert_ne!(second, "default");
        assert_eq!(owner.snapshot.error, None);
        assert!(!cancel.load(Ordering::Acquire));
        assert!(owner.parked.contains_key("default"));
        owner.publish(false);
        let snapshot = events.try_iter().last().unwrap();
        assert_eq!(snapshot.document.thread_id, second);
        assert!(snapshot.working.contains("default"));
        assert!(!snapshot.working.contains(&second));

        // The parked conversation still hears from its composer and saves what it hears.
        let job_sender = owner.parked["default"].job_sender.clone();
        job_sender
            .send(JobEvent::Tool(
                1,
                "add_track".into(),
                None,
                ToolObservation {
                    call_id: "add_track".into(),
                    at: Instant::now(),
                },
            ))
            .unwrap();
        owner.tick_parked();
        assert_eq!(
            store.load().unwrap().rounds[0].candidates[0].tools["add_track"].total,
            1
        );

        // A draft written there, and a rename, reach it rather than the open conversation.
        owner.command(Command::ThreadDraft(
            "default".into(),
            "Later idea".into(),
            vec![],
        ));
        owner.command(Command::RenameThread("default".into(), "First song".into()));
        assert!(owner.snapshot.document.draft.is_empty());
        assert!(
            owner
                .snapshot
                .threads
                .iter()
                .any(|t| t.id == "default" && t.title == "First song")
        );

        // Going back picks the same conversation up, workers and all.
        owner.command(Command::OpenThread("default".into()));
        assert_eq!(owner.snapshot.document.thread_id, "default");
        assert_eq!(owner.snapshot.document.draft, "Later idea");
        assert!(owner.jobs.contains_key(&1));
        assert!(owner.parked.is_empty(), "the idle second one is let go");
        job_sender
            .send(JobEvent::Done(1, Err("Composition stopped".into())))
            .unwrap();
        owner.tick();
        assert!(!owner.busy());

        // Once finished in the background, a conversation is released and its lease with it.
        owner.jobs.insert(2, Arc::new(AtomicBool::new(false)));
        owner.command(Command::OpenThread(second.clone()));
        let job_sender = owner.parked["default"].job_sender.clone();
        job_sender
            .send(JobEvent::Done(2, Err("Composition stopped".into())))
            .unwrap();
        owner.tick_parked();
        assert!(owner.parked.is_empty());
        drop(
            store
                .lease()
                .expect("the finished conversation's lease is free"),
        );
    }
    #[test]
    fn deleting_a_conversation_at_work_stops_it_first() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.command(Command::NewThread);
        let second = owner.snapshot.document.thread_id.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        owner.jobs.insert(1, cancel.clone());
        owner.command(Command::OpenThread("default".into()));
        assert!(owner.parked.contains_key(&second));
        owner.command(Command::DeleteThread(second.clone()));
        assert_eq!(owner.snapshot.error, None);
        assert!(cancel.load(Ordering::Acquire));
        assert!(owner.parked.is_empty());
        assert!(owner.snapshot.threads.iter().all(|t| t.id != second));
    }
    #[test]
    fn a_message_sent_to_a_conversation_not_open_is_delivered_there() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.command(Command::NewThread);
        let second = owner.snapshot.document.thread_id.clone();
        // An unconfigured model is refused, so nothing runs; the message still lands in the
        // conversation it was written for, and the open one is untouched.
        owner.command(Command::SendTo(
            "default".into(),
            "   ".into(),
            Box::default(),
            vec![],
        ));
        assert_eq!(owner.snapshot.document.thread_id, second);
        assert_eq!(owner.snapshot.error, None);
        assert!(owner.parked.contains_key("default"));
        owner.tick_parked();
        assert!(
            owner.parked.is_empty(),
            "an idle conversation is not kept loaded"
        );
        drop(store.lease().expect("and its lease is released"));
    }
    #[test]
    fn deleting_the_open_conversation_moves_to_another_and_removes_it_from_disk() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        owner.command(Command::ThreadDraft(
            "default".into(),
            "Keep me".into(),
            vec![],
        ));
        owner.command(Command::NewThread);
        let second = owner.snapshot.document.thread_id.clone();
        owner.command(Command::DeleteThread(second.clone()));
        assert_eq!(owner.snapshot.error, None);
        assert_eq!(owner.snapshot.document.thread_id, "default");
        assert_eq!(owner.snapshot.document.draft, "Keep me");
        assert!(owner.snapshot.threads.iter().all(|t| t.id != second));
        assert!(
            !directory
                .path()
                .join("workshop/threads")
                .join(&second)
                .exists()
        );

        // Deleting the last one leaves a fresh, empty conversation open.
        owner.command(Command::DeleteThread("default".into()));
        assert_eq!(owner.snapshot.error, None);
        assert_ne!(owner.snapshot.document.thread_id, "default");
        assert!(owner.snapshot.document.draft.is_empty());
        assert_eq!(owner.snapshot.threads.len(), 1);
        assert_eq!(
            store.active_thread().unwrap().identity(),
            owner.store.identity()
        );
    }
    #[test]
    fn feedback_is_persisted_and_attributed_in_future_composer_context() {
        use super::*;
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().into());
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), sender);
        let mut candidate = assignment();
        candidate.ready = true;
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![candidate],
        });
        owner.command(Command::Feedback(
            "default".into(),
            1,
            auris_session::workshop::Feedback {
                rating: 4,
                comment: "Keep the melody, soften the drums".into(),
            },
        ));
        owner.publish(true);
        let restored = store.load().unwrap();
        assert_eq!(
            restored.rounds[0].candidates[0]
                .feedback
                .as_ref()
                .unwrap()
                .rating,
            4
        );
        let context: serde_json::Value =
            serde_json::from_str(&composition_assignment(&assignment(), &restored)).unwrap();
        assert_eq!(context["user_feedback"][0]["candidate"], 1);
        assert_eq!(
            context["user_feedback"][0]["comment"],
            "Keep the melody, soften the drums"
        );
        assert!(owner.planner.is_none());
        assert!(owner.jobs.is_empty());
    }
    #[test]
    fn a_bare_assignment_carries_the_users_words_and_not_the_directors() {
        let message = |user: bool, text: &str| Message {
            choices: None,
            references: vec![],
            attachments: Vec::new(),
            user,
            text: text.into(),
        };
        let document = Document {
            messages: vec![
                message(true, "BPM 180 rock, all in one go."),
                message(false, "Distorted guitars and a chorus that breaks through."),
            ],
            ..Default::default()
        };
        let assignment: serde_json::Value =
            serde_json::from_str(&bare_assignment(&document)).unwrap();
        assert_eq!(
            assignment["assignment"],
            json!(["BPM 180 rock, all in one go."])
        );
        assert!(!assignment.to_string().contains("guitars"));
    }

    #[test]
    fn the_bare_composer_prompt_says_nothing_the_phases_say() {
        let bare = auris_toolbox::workshop::BARE_COMPOSER;
        for guidance in [
            "enter_phase",
            "generate_phrase",
            "mixer",
            "melody",
            "arrange",
        ] {
            assert!(!bare.contains(guidance), "{guidance}");
        }
    }

    #[test]
    fn tool_observations_count_parallel_calls_once_and_accept_result_only_events() {
        use super::*;
        let (sender, receiver) = mpsc::channel();
        let mut calls = BTreeMap::new();
        for event in [
            json!({"event":"call","call_id":"a","tool":"edit_notes"}),
            json!({"event":"call","call_id":"a","tool":"edit_notes"}),
            json!({"event":"call","call_id":"b","tool":"edit_notes"}),
            json!({"event":"result","call_id":"a","tool":"edit_notes","ok":true}),
            json!({"event":"result","call_id":"a","tool":"edit_notes","ok":true}),
            json!({"event":"result","call_id":"b","tool":"edit_notes","ok":false}),
            json!({"event":"result","call_id":"c","tool":"inspect_project","ok":true}),
        ] {
            observe_tool_event(1, &event, Instant::now(), &mut calls, &sender);
        }
        let observed: Vec<_> = receiver
            .try_iter()
            .map(|event| match event {
                JobEvent::Tool(id, name, result, _) => (id, name, result.map(|r| r.is_ok())),
                _ => panic!("Expected a tool observation"),
            })
            .collect();
        assert_eq!(
            observed,
            vec![
                (1, "edit_notes".into(), None),
                (1, "edit_notes".into(), None),
                (1, "edit_notes".into(), Some(true)),
                (1, "edit_notes".into(), Some(false)),
                (1, "inspect_project".into(), None),
                (1, "inspect_project".into(), Some(true)),
            ]
        );
    }
    use super::*;

    #[test]
    fn a_composer_that_keeps_talking_runs_past_fifteen_minutes() {
        let start = Instant::now();
        let mut deadline = ComposerDeadline::new(start);
        let mut now = start;
        // An event every ten seconds for twenty minutes: the old wall-clock limit cut this.
        for _ in 0..120 {
            now += Duration::from_secs(10);
            deadline.heard(now);
            assert!(!deadline.expired(now));
        }
    }

    #[test]
    fn ollama_limits_apply_to_the_whole_attempt_and_allow_queue_cancellation() {
        let now = Instant::now();
        let mut prefs = AgentPreferences::default();
        prefs.ollama.idle_minutes = 12;
        prefs.ollama.candidate_minutes = 45;
        let mut deadline = ComposerDeadline::for_preferences(now, &prefs);
        assert!(!deadline.expired(now + Duration::from_secs(720)));
        assert!(deadline.expired(now + Duration::from_secs(751)));
        deadline.sent_back();
        deadline.heard(now + Duration::from_secs(2699));
        assert!(deadline.expired(now + Duration::from_secs(2701)));
        prefs.provider = "openai".into();
        assert_eq!(
            ComposerDeadline::for_preferences(now, &prefs).quiet,
            ComposerDeadline::QUIET
        );

        let dir = tempfile::tempdir().unwrap();
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(Store::new(dir.path().into()), Settings::default(), sender);
        let slot = OllamaSlot::acquire(1).unwrap();
        owner.launch(assignment());
        assert_eq!(owner.waiting.len(), 1);
        assert!(owner.snapshot.running_since.is_empty());
        owner.jobs[&1].store(true, Ordering::Release);
        owner.tick();
        assert!(owner.waiting.is_empty());
        assert!(owner.jobs.is_empty());
        drop(slot);
        assert!(OllamaSlot::acquire(1).is_some());
    }

    #[test]
    fn a_quiet_composer_expires_and_a_long_one_meets_its_limit() {
        let start = Instant::now();
        let deadline = ComposerDeadline::new(start);
        assert!(!deadline.expired(start + ComposerDeadline::QUIET));
        assert!(deadline.expired(start + ComposerDeadline::QUIET + Duration::from_secs(1)));

        let mut talking = ComposerDeadline::new(start);
        let end = start + ComposerDeadline::LIMIT + Duration::from_secs(1);
        talking.heard(end);
        assert!(talking.expired(end));
        talking.sent_back();
        assert!(!talking.expired(end));
        assert!(talking.expired(end + ComposerDeadline::SEND_BACK));
    }

    #[test]
    fn a_checkpoint_succeeds_while_another_thread_reads_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CHECKPOINT_RECORD);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let read = path.clone();
        let bytes =
            serde_json::to_vec(&auris_session::production_record::Record::default()).unwrap();
        crate::tests::assert_writes_survive_a_reader(
            move || read_record(&read).map(drop).map_err(|e| e.message),
            |_| {
                auris_session::settings::write_config_bytes(&path, &bytes)
                    .map_err(|e| e.to_string())
            },
        );
    }

    #[test]
    #[ignore = "real model inference; requires AURIS_WORKSHOP_EVAL_OUTPUT and AURIS_WORKSHOP_EVAL_MODEL"]
    fn installed_composer_finishes_music_and_publishes_audio_before_completion() {
        let folder = PathBuf::from(
            std::env::var_os("AURIS_WORKSHOP_EVAL_OUTPUT").expect("fresh output path"),
        );
        assert!(folder.is_absolute() && !folder.exists());
        std::fs::create_dir_all(&folder).unwrap();
        let prefs = AgentPreferences {
            backend: std::env::var("AURIS_WORKSHOP_EVAL_BACKEND")
                .unwrap_or_else(|_| "codex".into()),
            model: std::env::var("AURIS_WORKSHOP_EVAL_MODEL").expect("explicit model"),
            ..Default::default()
        };
        let mut candidate = assignment();
        candidate.direction.instructions = "朝の散歩を描く8小節のオリジナル器楽曲を作って。120 BPM、4/4、ハ長調。前半4小節と後半4小節に主題のつながりと対比を作り、ピアノの主旋律、ベース、控えめなドラムで、最後は余韻を残して終わって。内蔵音源のみ。歌、外部評価、ファイル書き出しは不要。曲全体の譜面とミックスを確認して完成させて。".into();
        let (sender, events) = mpsc::channel();
        let started = Instant::now();
        let collector = std::thread::spawn(move || {
            events.into_iter().map(|event| match event {
                JobEvent::Preview(id, Ok(preview)) => json!({"candidate":id,"event":"preview","elapsed_seconds":started.elapsed().as_secs_f64(),"revision":preview.revision,"seconds":preview.audio.duration_seconds(),"peak":preview.audio.peak()}),
                JobEvent::Preview(id, Err(error)) => json!({"candidate":id,"event":"preview_error","error":error}),
                JobEvent::Progress(id, stage) => json!({"candidate":id,"event":"progress","stage":stage,"elapsed_seconds":started.elapsed().as_secs_f64()}),
                _ => json!({"event":"other"}),
            }).collect::<Vec<_>>()
        });
        let result = compose(
            &candidate,
            prefs.clone(),
            Settings::default(),
            folder.join("candidate"),
            None,
            &AtomicBool::new(false),
            &sender,
            &[],
        );
        drop(sender);
        let events = collector.join().unwrap();
        let score_seconds = result.as_ref().ok().map(|_| {
            let mut check = Session::new(SessionOptions::headless()).unwrap();
            check
                .open(&folder.join("candidate/song/song.auris"))
                .unwrap();
            check.project().duration_seconds()
        });
        let report = json!({"backend":prefs.backend,"model":prefs.model,"assignment":candidate.direction.instructions,"elapsed_seconds":started.elapsed().as_secs_f64(),"error":result.as_ref().err().map(|e| &e.message),"events":events,"outline":result.as_ref().ok().map(SongCandidate::workshop_outline),"score_seconds":score_seconds,"seconds":result.as_ref().ok().map(|c| c.audio.duration_seconds()),"peak":result.as_ref().ok().map(|c| c.audio.peak()),"listening":"unassessed"});
        std::fs::write(
            folder.join("report.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
        std::fs::write(
            folder.join("system-prompt.txt"),
            format!(
                "{}\n{}",
                crate::default_system_prompt(),
                auris_toolbox::workshop::COMPOSER
            ),
        )
        .unwrap();
        assert!(result.is_ok(), "{}", report);
        assert!(
            events.iter().any(|event| event["event"] == "preview"),
            "No intermediate audio: {report}"
        );
        assert!(
            report["score_seconds"]
                .as_f64()
                .is_some_and(|seconds| (seconds - 16.0).abs() < 0.01),
            "Unexpected duration: {report}"
        );
    }

    #[test]
    fn director_does_not_leak_its_read_only_role_into_composer_assignments() {
        let answer =
            json!({"role":"assistant","content":"{\"reply\":\"Which mood?\",\"directions\":[]}"})
                .to_string();
        let (url, seen) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let mut director =
            crate::song_ideas::SongPlanner::conversation(prefs, "Make three short songs".into())
                .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(result) = director.poll_text() {
                assert!(decision(&result.unwrap()).unwrap().directions.is_empty());
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(!requests[0].contains("Current Auris permission mode"));
    }

    #[test]
    fn unselected_single_song_is_inherited_by_followup_composer_after_reopening() {
        followup_after_reopening(false);
    }

    #[test]
    fn relay_director_and_composer_preserve_the_reopened_score() {
        followup_after_reopening(true);
    }

    #[test]
    fn workshop_relay_rejects_mismatched_endpoints_and_plaintext_tokens() {
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url: "http://127.0.0.1:12345/v1".into(),
            ..Default::default()
        };
        assert!(
            Command::Retry(1, Box::new(prefs.clone()))
                .via_relay(Some("dummy".into()))
                .is_err()
        );
        assert!(Command::Stop(None).via_relay(None).is_err());
        let route = super::Route::Relay {
            endpoint: "https://relay.invalid/v1".into(),
            credential: Some("dummy".into()),
        };
        assert!(route.worker(prefs.clone(), None).is_err());
        assert!(
            route
                .summary(
                    prefs,
                    String::new(),
                    String::new(),
                    32,
                    Duration::from_secs(1)
                )
                .is_err()
        );
    }

    fn followup_after_reopening(relay: bool) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        let cancel = AtomicBool::new(false);
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        execute(
            &mut session,
            json!({"action":"add_track","name":"Original drums","kind":"drum"}),
            None,
            &Settings::default(),
            &cancel,
        )
        .unwrap();
        execute(
            &mut session,
            json!({"action":"generate_phrase","track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
            None,
            &Settings::default(),
            &cancel,
        ).unwrap();
        session
            .finish_workshop_candidate(
                &store.candidate_path(1),
                idea(&assignment().direction),
                &cancel,
            )
            .unwrap();
        let original_tracks = session.project().tracks.clone();
        let parent_path = store.candidate_path(1).join("song/song.auris");
        let original_file = std::fs::read(&parent_path).unwrap();
        drop(session);
        let mut parent = assignment();
        parent.ready = true;
        let mut failed = assignment();
        failed.id = 2;
        failed.error = Some("Previous revision started without the original score".into());
        store
            .save(&Document {
                next_id: 2,
                rounds: vec![
                    Round {
                        after_message: 0,
                        candidates: vec![parent],
                    },
                    Round {
                        after_message: 0,
                        candidates: vec![failed],
                    },
                ],
                ..Default::default()
            })
            .unwrap();
        let director = json!({"role":"assistant","content":json!({
            "reply":"Keep the arrangement and slow it down.", "directions":[assignment().direction]
        }).to_string()})
        .to_string();
        let edit = json!({"role":"assistant","tool_calls":[{
            "id":"tempo", "type":"function", "function":{
                "name":"edit_timeline", "arguments":json!({"operation":{"kind":"set_tempo","at_tick":0,"bpm":90.0}}).to_string()
            }
        }]}).to_string();
        let answer = json!({"role":"assistant","content":"Finished the tempo change."}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            crate::tests::completion(&director, "stop"),
            crate::tests::completion(&edit, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let (events, snapshots) = mpsc::channel();
        let mut owner = Owner::new(store.clone(), Settings::default(), events);
        let command = Command::Send(
            "Keep the arrangement, but slow it to 90 BPM.".into(),
            Box::new(AgentPreferences {
                provider: "openai".into(),
                model: "mock".into(),
                url,
                ..Default::default()
            }),
            vec![],
        );
        owner.command(if relay {
            command.via_relay(None).unwrap()
        } else {
            command
        });
        assert_eq!(matches!(owner.route, super::Route::Relay { .. }), relay);
        assert_eq!(
            owner.planned_parent,
            Some(1),
            "a followup must start from the saved song"
        );
        let (commands, receiver) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let thread = std::thread::spawn(move || owner.run(receiver, stop));
        let deadline = Instant::now() + Duration::from_secs(30);
        let snapshot = loop {
            let snapshot = snapshots
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
            if snapshot.document.rounds.len() == 3 && snapshot.progress.is_empty() {
                break snapshot;
            }
        };
        stopped.store(true, Ordering::Release);
        drop(commands);
        thread.join().unwrap();
        let child = &snapshot.document.rounds[2].candidates[0];
        assert!(child.ready, "{:?}", child.error);
        assert_eq!(child.parent, Some(1));
        assert_eq!(snapshot.document.selected, None);
        let mut restored = Session::new(SessionOptions::headless()).unwrap();
        restored
            .open(&store.candidate_path(3).join("song/song.auris"))
            .unwrap();
        assert_eq!(restored.project().tracks, original_tracks);
        assert_eq!(restored.project().bpm(), 90.0);
        assert_eq!(std::fs::read(parent_path).unwrap(), original_file);
        let requests = seen.lock().unwrap();
        let request: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
        let prompt: serde_json::Value = serde_json::from_str(
            request["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(prompt["selected"]["id"], 1);
        assert_eq!(
            prompt["selected_score"]["tracks"][0]["name"],
            "Original drums"
        );
    }

    #[test]
    fn workshop_queue_preserves_new_drafts_and_acknowledges_only_accepted_briefs() {
        let dir = tempfile::tempdir().unwrap();
        let (events, _) = mpsc::channel();
        let mut owner = Owner::new(Store::new(dir.path().into()), Settings::default(), events);
        let thread = owner.thread_id().to_owned();
        owner.snapshot.document.draft = "later".into();
        let mut queue = ["first", "second", "third"]
            .map(|text| QueuedBrief {
                text: text.into(),
                attachments: vec![],
            })
            .into_iter()
            .collect();
        assert!(!QueuedBrief::prioritize(&mut queue, 3));
        assert!(QueuedBrief::prioritize(&mut queue, 1));
        assert_eq!(queue[1].text, "first");
        for (text, accepted) in [("", false), ("second", true)] {
            let (tx, rx) = mpsc::channel();
            owner.command(Command::QueuedTo(
                thread.clone(),
                QueuedBrief {
                    text: text.into(),
                    attachments: vec![],
                },
                Box::default(),
                tx,
            ));
            assert_eq!(rx.recv().unwrap(), accepted);
            assert_eq!(owner.snapshot.document.draft, "later");
        }
        assert_eq!(owner.snapshot.document.messages.len(), 1);
        assert_eq!(owner.snapshot.document.messages[0].text, queue[0].text);
    }

    #[test]
    fn workshop_choice_preserves_the_draft_and_ignores_stale_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (events, _) = mpsc::channel();
        let mut owner = Owner::new(Store::new(dir.path().into()), Settings::default(), events);
        let doc = &mut owner.snapshot.document;
        let thread = doc.thread_id.clone();
        doc.draft = "Keep this".into();
        let path = dir.path().join("unsent.txt");
        doc.draft_attachments = vec![path.clone()];
        doc.messages.push(Message {
            user: false,
            text: "Tempo".into(),
            references: vec![],
            attachments: vec![],
            choices: Some(
                serde_json::from_value(
                    json!({"question":"Tempo?", "options":[{"label":"Slow"},{"label":"Fast"}]}),
                )
                .unwrap(),
            ),
        });
        for (thread, index, picks) in [
            ("other".to_owned(), 0, vec![1]),
            (thread.clone(), 1, vec![1]),
            (thread.clone(), 0, vec![8]),
        ] {
            owner.command(Command::AnswerChoice(thread, index, picks, Box::default()));
        }
        assert_eq!(owner.snapshot.document.messages.len(), 1);
        owner.command(Command::AnswerChoice(
            thread.clone(),
            0,
            vec![1],
            Box::default(),
        ));
        owner.command(Command::AnswerChoice(thread, 0, vec![0], Box::default()));
        let doc = &owner.snapshot.document;
        assert_eq!(doc.messages.len(), 2);
        assert_eq!(doc.messages[1].text, "Fast");
        assert!(doc.messages[1].attachments.is_empty());
        assert_eq!(doc.draft, "Keep this");
        assert_eq!(doc.draft_attachments, vec![path]);
    }

    #[test]
    fn additional_request_includes_previous_candidates_without_requiring_selection() {
        let answer = json!({"role":"assistant","content":json!({
            "reply":"Which part would you like to change?", "directions":[]
        }).to_string()})
        .to_string();
        let (url, seen) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let dir = tempfile::tempdir().unwrap();
        let reference = dir.path().join("lyrics.txt");
        std::fs::write(&reference, "LYRIC_REFERENCE_夜の雨").unwrap();
        let (events, _) = mpsc::channel();
        let mut owner = Owner::new(Store::new(dir.path().into()), Settings::default(), events);
        let mut old = assignment();
        old.direction.title = "Earlier piano idea".into();
        old.direction.description = "Sparse piano over a steady pulse".into();
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![old],
        });
        owner.command(Command::Send(
            "None of these fit; offer another approach".into(),
            Box::new(AgentPreferences {
                provider: "openai".into(),
                model: "mock".into(),
                url,
                ..Default::default()
            }),
            vec![reference.clone()],
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        std::fs::remove_file(&reference).unwrap();
        let planner = owner
            .planner
            .as_mut()
            .expect("director started without a selection");
        loop {
            if let Some(result) = planner.poll_text() {
                assert!(result.is_ok(), "{result:?}");
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(owner.snapshot.document.selected, None);
        assert_eq!(owner.snapshot.document.rounds.len(), 1);
        let requests = seen.lock().unwrap();
        assert!(requests[0].contains("candidate_history"));
        // The director is told the label the user sees, so "1A" means the same to both.
        assert!(
            requests[0].contains(r#""label":"1A""#) || requests[0].contains(r#"\"label\":\"1A\""#)
        );
        assert!(requests[0].contains("Earlier piano idea"));
        assert!(requests[0].contains("Sparse piano over a steady pulse"));
        assert!(requests[0].contains("LYRIC_REFERENCE_夜の雨"));
        let paths = &owner.snapshot.document.messages[0].attachments;
        assert_eq!(paths.len(), 1);
        assert_eq!(
            std::fs::read_to_string(&paths[0]).unwrap(),
            "LYRIC_REFERENCE_夜の雨"
        );
    }

    #[test]
    fn editor_handoff_into_private_history_preserves_the_existing_chat() {
        use auris_session::conversations::ConversationStore;
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        let store =
            ConversationStore::for_unsaved_document_in(&workspace, &root.path().join("private"))
                .unwrap();
        let mut old = store.create().unwrap();
        old.transcript.draft = "existing draft".into();
        store.save(&old.info.id, &old.transcript).unwrap();
        let mut document = Document {
            selected: Some(7),
            draft: "continue here".into(),
            ..Default::default()
        };
        document.rounds.push(serde_json::from_value(json!({
            "after_message":0,
            "candidates":[
                {"id":6,"ready":true,"direction":{"title":"Other","description":"other","instructions":"unused assignment"}},
                {"id":7,"ready":true,"direction":{"title":"Selected","description":"selected","instructions":"keep the bridge"}}
            ]
        })).unwrap());
        let id = handoff_into(&store, Store::new(root.path().into()), document).unwrap();
        assert_ne!(id, old.info.id);
        assert_eq!(
            store.load(&old.info.id).unwrap().transcript.draft,
            "existing draft"
        );
        let chat = store.load(&id).unwrap();
        assert_eq!(chat.transcript.draft, "continue here");
        assert!(chat.transcript.queued.is_empty());
        let memory = crate::memory::Memory::load(&store.memory_path(&id).unwrap()).unwrap();
        assert!(memory.summary.contains("keep the bridge"));
        assert!(!memory.summary.contains("unused assignment"));
    }

    #[test]
    fn editor_handoff_keeps_readable_turns_and_provider_memory() {
        let dir = tempfile::tempdir().unwrap();
        let document = Document {
            messages: vec![
                Message {
                    choices: None,
                    references: vec![],
                    attachments: Vec::new(),
                    user: true,
                    text: "Keep the melody".into(),
                },
                Message {
                    choices: None,
                    references: vec![],
                    attachments: Vec::new(),
                    user: false,
                    text: "I will change only the accompaniment".into(),
                },
            ],
            draft: "Make the chorus brighter".into(),
            ..Default::default()
        };
        let (store, id) = handoff(
            dir.path().into(),
            false,
            Store::new(dir.path().join("library")),
            document,
        )
        .unwrap();
        let conversation = store.load(&id).unwrap();
        assert_eq!(conversation.transcript.messages.len(), 2);
        assert_eq!(conversation.transcript.draft, "Make the chorus brighter");
        let memory = crate::memory::Memory::load(&store.memory_path(&id).unwrap()).unwrap();
        assert_eq!(memory.turns[0].user, "Keep the melody");
        assert_eq!(
            memory.turns[0].answer,
            "I will change only the accompaniment"
        );
    }
    #[test]
    fn music_references_reach_the_director_composer_and_saved_history() {
        use auris_session::midi_reference::MidiReference;
        use auris_session::prelude::{Note, SignatureMap, TempoMap, Ticks};
        let dir = tempfile::tempdir().unwrap();
        let mut score = MidiReference::new(
            "Melody".into(),
            TempoMap::constant(120.),
            SignatureMap::default(),
        );
        let mut note = Note::new(61, Ticks(240), Ticks(720));
        note.lyric = "きみ".into();
        score.tracks[0].notes.push(note);
        let midi = score.save_snapshot(dir.path()).unwrap();
        let chords = auris_session::music_reference::save_snapshot(
            &json!({"reference_type":"chord_progression","chords":["C/E","G7"]}),
            dir.path(),
            "chords",
        )
        .unwrap();
        let sound = auris_session::music_reference::save_snapshot(&json!({"reference_type":"instrument_choice","instrument_id":"test.piano","preset":{"bank":3,"patch":8}}), dir.path(), "sound").unwrap();
        let paths = vec![midi.clone(), chords, sound];
        let answer = json!({"role":"assistant","content":"{\"reply\":\"I have the references\",\"directions\":[]}"}).to_string();
        let (url, seen) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let (events, _) = mpsc::channel();
        let editor_folder = dir.path().join("editor");
        // The library lives apart from the editor's project, as `Store::library` does.
        let store = Store::new(dir.path().join("library"));
        let mut owner = Owner::new(store.clone(), Settings::default(), events);
        owner.command(Command::Send(
            "Use these references".into(),
            Box::new(prefs),
            paths.clone(),
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(result) = owner.planner.as_mut().unwrap().poll_text() {
                result.unwrap();
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let requests = seen.lock().unwrap();
        for expected in ["きみ", "C/E", "test.piano"] {
            assert!(requests[0].contains(expected), "{expected}");
        }
        drop(requests);
        let assignment = composition_assignment(&assignment(), &owner.snapshot.document);
        for expected in ["きみ", "C/E", "test.piano"] {
            assert!(assignment.contains(expected));
        }
        std::fs::write(&midi, b"changed after submission").unwrap();
        store.save(&owner.snapshot.document).unwrap();
        let restored = store.load().unwrap();
        assert!(
            restored.messages[0].references[0]
                .text
                .contains("\"pitch\":61")
        );
        let (editor, id) = handoff(editor_folder, false, store.clone(), restored).unwrap();
        let conversation = editor.load(&id).unwrap();
        let auris_session::conversations::ConversationContent::User { attachments, .. } =
            &conversation.transcript.messages[0].content
        else {
            panic!("Expected a user turn")
        };
        assert_eq!(attachments.len(), paths.len());
        let archived_score = MidiReference::read(&attachments[0]).unwrap();
        assert_eq!(archived_score.tracks[0].notes[0].pitch, 61);
        assert_eq!(archived_score.tracks[0].notes[0].lyric, "きみ");
    }

    #[test]
    fn invalid_midi_keeps_the_workshop_draft_and_does_not_submit_a_partial_turn() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.mid");
        std::fs::write(&path, b"invalid MIDI").unwrap();
        let (events, _) = mpsc::channel();
        let mut owner = Owner::new(Store::new(dir.path().into()), Settings::default(), events);
        owner.command(Command::Send(
            "Use this melody".into(),
            Box::default(),
            vec![path.clone()],
        ));
        assert!(owner.snapshot.document.messages.is_empty());
        assert!(owner.snapshot.error.is_some());
        assert_eq!(owner.snapshot.document.draft, "Use this melody");
        assert_eq!(owner.snapshot.document.draft_attachments, vec![path]);
        assert!(owner.planner.is_none());
    }

    #[test]
    fn sources_keep_saved_earlier_candidates_once_and_never_the_parent() {
        let sources = usable_sources(&[3, 4, 3, 9, 1, 2, 5, 6], Some(4), |id| id != 9);
        assert_eq!(sources, [3, 1, 2, 5]);
    }

    #[test]
    fn inputs_keep_attached_projects_once() {
        let mut document = Document::default();
        for id in [4, 7] {
            document.inputs.push(InputProject {
                id,
                ..Default::default()
            });
        }
        assert_eq!(usable_inputs(&[7, 9, 4, 7], &document), [7, 4]);
        assert!(is_project_file(std::path::Path::new("songs/Old.AURIS")));
        assert!(!is_project_file(std::path::Path::new("songs/old.mid")));
    }

    #[test]
    fn an_attached_project_becomes_an_input_the_director_and_composer_see() {
        use auris_session::prelude::{Note, Ticks};
        let dir = tempfile::tempdir().unwrap();
        let mut song = Session::new(SessionOptions::headless()).unwrap();
        let track = song.add_singer_track("Voice");
        let clip = song
            .add_midi_clip(track, "Hook", Ticks::ZERO, Ticks(3840))
            .unwrap();
        song.add_note(clip, Note::new(67, Ticks::ZERO, Ticks(960)))
            .unwrap();
        let saved = song.save_as(&dir.path().join("Old Song.auris")).unwrap();
        let answer = json!({"role":"assistant","content":"{\"reply\":\"A medley it is\",\"directions\":[]}"}).to_string();
        let (url, seen) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let (events, _) = mpsc::channel();
        let store = Store::new(dir.path().join("library"));
        let mut owner = Owner::new(store.clone(), Settings::default(), events);
        owner.command(Command::Send(
            "Make a medley of this".into(),
            Box::new(prefs),
            vec![saved.document.clone()],
        ));
        assert_eq!(owner.snapshot.error, None);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(result) = owner.planner.as_mut().unwrap().poll_text() {
                result.unwrap();
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let document = &owner.snapshot.document;
        assert_eq!(document.inputs.len(), 1);
        let input = &document.inputs[0];
        assert_eq!(input.title, "Old Song");
        assert_eq!(document.next_id, input.id);
        assert!(
            store
                .input_path(input.id)
                .join(auris_session::workshop::INPUT_DOCUMENT)
                .is_file()
        );
        // The message keeps no copy of the project as an attachment: it is an input.
        assert!(document.messages[0].attachments.is_empty());
        assert!(document.messages[0].references[0].text.contains("Voice"));
        let requests = seen.lock().unwrap();
        assert!(requests[0].contains("input_projects"), "{}", requests[0]);
        assert!(requests[0].contains("Old Song"));
        drop(requests);
        let mut candidate = assignment();
        candidate.direction.inputs = vec![input.id];
        let brief = composition_assignment(&candidate, document);
        assert!(brief.contains("\"input_projects\""), "{brief}");
        assert!(brief.contains("Voice"), "{brief}");
        // A composer's session holds the conversation's copy, read-only, to place bars from.
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session
            .add_input_project(
                input.id,
                "input",
                &store
                    .input_path(input.id)
                    .join(auris_session::workshop::INPUT_DOCUMENT),
            )
            .unwrap();
        let listed = session
            .agent_source_material(auris_session::source_material::Operation::List)
            .unwrap();
        assert!(listed.contains("input_project"), "{listed}");
    }

    #[test]
    fn a_composer_restores_from_a_named_source_candidate() {
        let root = tempfile::tempdir().unwrap();
        let mut earlier = Session::new(SessionOptions::headless()).unwrap();
        let track = earlier.add_singer_track("Voice");
        let clip = earlier
            .add_midi_clip(
                track,
                "Chorus",
                auris_session::prelude::Ticks::ZERO,
                auris_session::prelude::Ticks::QUARTER,
            )
            .unwrap();
        earlier
            .add_note(
                clip,
                auris_session::prelude::Note::new(
                    72,
                    auris_session::prelude::Ticks::ZERO,
                    auris_session::prelude::Ticks::QUARTER,
                ),
            )
            .unwrap();
        let saved = earlier
            .save_as(&root.path().join("3/song/song.auris"))
            .unwrap();
        assert!(saved.document.ends_with("3/song/song.auris"));
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session
            .add_source_project(3, "candidate 3", &saved.document)
            .unwrap();
        let listed = session
            .agent_source_material(auris_session::source_material::Operation::List)
            .unwrap();
        assert!(listed.contains("\"in_current\":false"), "{listed}");
    }

    #[test]
    fn provider_rejections_do_not_restart_the_composer() {
        let (sender, receiver) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        let event = json!({"event":"error", "message":"Rejected", "retryable":false});
        let result = recover_candidate::<()>(
            &assignment(),
            &cancel,
            &sender,
            |_, _| panic!("unexpected backoff"),
            |_| {
                attempts += 1;
                Err(AttemptError::from_event(&event))
            },
        );
        assert_eq!(result.unwrap_err(), "Rejected");
        assert_eq!(attempts, 1);
        assert!(receiver.try_recv().is_err());
        assert!(AttemptError::from_event(&json!({"message":"disconnected"})).retryable);
        assert!(AttemptError::from_event(&json!({"message":"outage","retryable":true})).retryable);
    }

    #[test]
    fn workshop_production_report_retains_changes_and_attempts() {
        use auris_session::workshop::ProductionIssue;
        let mut candidate = assignment();
        let old = serde_json::to_value(&candidate).unwrap();
        assert!(old.get("issues").is_none());
        candidate = serde_json::from_value(old).unwrap();
        let mut issue = ProductionIssue {
            requested: "Lead / guitar".into(),
            actual: "Guide".into(),
            reason: "Unavailable".into(),
            unmet: true,
        };
        issue.validate().unwrap();
        candidate.record_issue(issue.clone());
        issue.actual = "Physical guitar".into();
        issue.unmet = false;
        candidate.record_issue(issue);
        candidate
            .tools
            .entry("edit_project.set_instrument".into())
            .or_default()
            .failed = 2;
        candidate
            .tools
            .entry("read_notes".into())
            .or_default()
            .failed = 1;
        candidate.ready = true;
        let saved: Candidate =
            serde_json::from_value(serde_json::to_value(candidate).unwrap()).unwrap();
        assert_eq!(saved.issues.len(), 1);
        assert_eq!(saved.issues[0].actual, "Physical guitar");
        assert_eq!(saved.sound_failures(), vec![("set_instrument", 2)]);
    }

    fn assignment() -> Candidate {
        Candidate {
            id: 1,
            parent: None,
            ready: false,
            error: None,
            issues: Vec::new(),
            recoveries: 0,
            tools: Default::default(),
            feedback: None,
            production: Default::default(),
            direction: Direction {
                title: "Test".into(),
                description: "A short instrumental".into(),
                instructions: "Create a short chiptune instrumental".into(),
                protected_tracks: vec![],
                sources: vec![],
                inputs: Vec::new(),
            },
        }
    }
    #[test]
    fn selection_records_preference_and_replies_without_composing() {
        const CHILD: &str = "AURIS_SELECTION_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let config = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "workshop::tests::selection_records_preference_and_replies_without_composing",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env(auris_session::CONFIG_DIR_VAR, config.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let cancel = AtomicBool::new(false);
        execute(
            &mut session,
            json!({"action":"add_track","name":"Kit","kind":"drum"}),
            None,
            &Settings::default(),
            &cancel,
        )
        .unwrap();
        execute(&mut session, json!({"action":"generate_phrase","track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}), None, &Settings::default(), &cancel).unwrap();
        let song = session
            .finish_workshop_candidate(
                &store.candidate_path(1),
                idea(&assignment().direction),
                &cancel,
            )
            .unwrap();
        // Even an over-eager director must not launch another batch on selection.
        let directions: Vec<_> = (0..3)
            .map(|i| Direction {
                title: format!("Option {i}"),
                ..assignment().direction
            })
            .collect();
        let reply = "Selected.\n1. **Add bass**: a walking line\n2. Vary the drums\n3. Build a chorus\nWhich next?";
        let answer = json!({"role":"assistant","content":json!({"reply":reply,"directions":directions}).to_string()}).to_string();
        let (url, requests) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let (events, snapshots) = mpsc::channel();
        let mut owner = Owner::new(store, Settings::default(), events);
        let mut selected = assignment();
        selected.ready = true;
        owner.snapshot.document.rounds.push(Round {
            after_message: 0,
            candidates: vec![selected.clone(), Candidate { id: 2, ..selected }],
        });
        owner.snapshot.candidates.insert(1, Arc::new(song));
        owner.command(Command::Select(
            1,
            Box::new(prefs.clone()),
            "Continue with Test".into(),
        ));
        owner.command(Command::Select(
            1,
            Box::new(prefs),
            "Duplicate click".into(),
        ));
        assert_eq!(owner.snapshot.document.messages.len(), 1);
        let saved = auris_session::workshop::load_preferences().unwrap();
        assert_eq!(saved.selections.len(), 1);
        assert_eq!(saved.selections[0].candidate, 1);
        let (commands, receiver) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let thread = std::thread::spawn(move || owner.run(receiver, stop));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let snapshot = snapshots
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if snapshot.document.messages.last().is_some_and(|m| !m.user) {
                let message = snapshot.document.messages.last().unwrap();
                // The numbered list became the card; the reply keeps only its prose.
                assert_eq!(message.text, "Selected.\nWhich next?");
                let card = message.choices.as_ref().expect("suggestions as a card");
                assert!(card.multiple);
                assert_eq!(card.question, "Which next?");
                assert_eq!(card.options[0].label, "Add bass");
                assert_eq!(card.options[0].detail.as_deref(), Some("a walking line"));
                assert_eq!(card.options.len(), 3);
                assert_eq!(snapshot.document.selected, Some(1));
                assert_eq!(snapshot.document.rounds.len(), 1);
                assert!(snapshot.progress.is_empty());
                break;
            }
            assert!(snapshot.error.is_none(), "{:?}", snapshot.error);
        }
        stopped.store(true, Ordering::Release);
        drop(commands);
        thread.join().unwrap();
        let request = &requests.lock().unwrap()[0];
        assert!(request.contains("candidate_selected"));
        assert!(request.contains("preference_recorded"));
    }

    #[test]
    fn automatic_recovery_is_bounded_and_preserves_failure_context() {
        let (sender, receiver) = mpsc::channel();
        let mut attempts = 0;
        let result = recover_candidate::<()>(
            &assignment(),
            &AtomicBool::new(false),
            &sender,
            |_, _| true,
            |candidate| {
                if attempts > 0 {
                    assert_eq!(candidate.error.as_deref(), Some("temporary failure"));
                }
                attempts += 1;
                Err("temporary failure".into())
            },
        );
        assert_eq!(result.unwrap_err(), "temporary failure");
        assert_eq!(attempts, AUTO_RECOVERY_LIMIT + 1);
        let counts: Vec<_> = receiver
            .try_iter()
            .filter_map(|event| match event {
                JobEvent::Recovering(_, count, _) => Some(count),
                _ => None,
            })
            .collect();
        assert_eq!(counts, vec![1, 2, 3]);
    }

    #[test]
    fn recovery_stops_after_success_denial_or_cancellation() {
        let (sender, _) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        let value = recover_candidate(
            &assignment(),
            &cancel,
            &sender,
            |_, _| true,
            |_| {
                attempts += 1;
                if attempts == 1 {
                    Err("connection lost".into())
                } else {
                    Ok(42)
                }
            },
        )
        .unwrap();
        assert_eq!((value, attempts), (42, 2));
        attempts = 0;
        assert!(
            recover_candidate::<()>(
                &assignment(),
                &cancel,
                &sender,
                |_, _| panic!("must not wait"),
                |_| {
                    attempts += 1;
                    Err(AttemptError::permanent("denied"))
                }
            )
            .is_err()
        );
        assert_eq!(attempts, 1);
        attempts = 0;
        assert!(
            recover_candidate::<()>(
                &assignment(),
                &cancel,
                &sender,
                |_, cancel| {
                    cancel.store(true, Ordering::Release);
                    false
                },
                |_| {
                    attempts += 1;
                    Err("temporary failure".into())
                }
            )
            .is_err()
        );
        assert_eq!(attempts, 1);
    }

    #[test]
    fn explicit_recovery_resets_persisted_budget_without_replacing_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        let mut candidate = assignment();
        candidate.recoveries = AUTO_RECOVERY_LIMIT;
        candidate.error = Some("previous failure".into());
        store
            .save(&Document {
                rounds: vec![Round {
                    after_message: 0,
                    candidates: vec![candidate],
                }],
                ..Default::default()
            })
            .unwrap();
        let folder = store.candidate_path(1);
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        save_checkpoint(&mut session, &folder).unwrap();
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(store, Settings::default(), sender);
        assert_eq!(
            owner.snapshot.checkpoints.get(&1),
            Some(&folder.join(CHECKPOINT_DOCUMENT))
        );
        let prefs = AgentPreferences {
            provider: "invalid-test-provider".into(),
            ..Default::default()
        };
        owner.command(Command::Recover(1, Box::new(prefs)));
        assert_eq!(owner.snapshot.document.rounds.len(), 1);
        let candidate = &owner.snapshot.document.rounds[0].candidates[0];
        assert_eq!((candidate.id, candidate.recoveries), (1, 0));
        assert_eq!(candidate.error.as_deref(), Some("previous failure"));
        assert_eq!(owner.prefs.provider, "invalid-test-provider");
        owner.jobs[&1].store(true, Ordering::Release);
        for handle in owner.handles.drain(..) {
            handle.join().unwrap();
        }
    }

    #[test]
    fn silent_candidate_recovers_with_real_tools_in_the_same_track() {
        let call = |id: &str, name: &str, args: serde_json::Value| {
            json!({"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]}).to_string()
        };
        let setup = call("setup", "add_track", json!({"name":"Kit","kind":"drum"}));
        let phrase = call(
            "phrase",
            "generate_phrase",
            json!({"track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
        );
        let answer = json!({"role":"assistant","content":"Finished"}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            crate::tests::completion(&setup, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&phrase, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let result = recover_candidate(
            &assignment(),
            &cancel,
            &sender,
            |_, _| true,
            |candidate| {
                compose(
                    candidate,
                    prefs.clone(),
                    Settings::default(),
                    dir.path().join("1"),
                    None,
                    &cancel,
                    &sender,
                    &[],
                )
                .inspect_err(|error| eprintln!("Recovery attempt failed: {error:?}"))
            },
        )
        .unwrap();
        assert!(result.audio.peak() > 1e-8);
        assert_eq!(
            result.workshop_outline()["tracks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(
            receiver
                .try_iter()
                .any(|event| matches!(event, JobEvent::Recovering(1, 1, _)))
        );
        assert_eq!(seen.lock().unwrap().len(), 4);
    }

    #[test]
    fn a_composer_is_told_its_tool_call_allowance_with_its_assignment() {
        let call = |id: &str, name: &str, args: serde_json::Value| {
            json!({"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]}).to_string()
        };
        let setup = call("setup", "add_track", json!({"name":"Kit","kind":"drum"}));
        let phrase = call(
            "phrase",
            "generate_phrase",
            json!({"track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
        );
        let answer = json!({"role":"assistant","content":"Finished"}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            crate::tests::completion(&setup, "tool_calls"),
            crate::tests::completion(&phrase, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let (sender, _receiver) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let result = compose(
            &assignment(),
            prefs,
            Settings::default(),
            dir.path().join("1"),
            None,
            &cancel,
            &sender,
            &[],
        );
        assert!(result.is_ok(), "{:?}", result.err());

        // The composer was told its allowance before it planned.
        let first = &seen.lock().unwrap()[0];
        assert!(first.contains(r#"\"tool_calls\":1000"#), "{first}");
        assert!(first.contains("Work in whole sections"));
    }

    #[test]
    fn a_voice_that_refused_is_named_and_not_retried() {
        let call = |id: &str, name: &str, args: serde_json::Value| {
            json!({"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]}).to_string()
        };
        let setup = call(
            "setup",
            "add_track",
            json!({"name":"Vocal","kind":"singer"}),
        );
        let sing = call("sing", "sing", json!({"track":1}));
        let read = call("read", "inspect_project", json!({}));
        let answer = json!({"role":"assistant","content":"The voice engine refused."}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            crate::tests::completion(&setup, "tool_calls"),
            crate::tests::completion(&sing, "tool_calls"),
            // A later successful read clears the generic failure; the voice's must survive it.
            crate::tests::completion(&read, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let error = recover_candidate(
            &assignment(),
            &cancel,
            &sender,
            |_, _| true,
            |candidate| {
                compose(
                    candidate,
                    prefs.clone(),
                    Settings::default(),
                    dir.path().join("1"),
                    None,
                    &cancel,
                    &sender,
                    &[],
                )
            },
        )
        .err()
        .unwrap();
        assert!(
            error.starts_with(
                "Singer Vocal has no current synthesized take; the voice could not sing: "
            ),
            "{error}"
        );
        assert!(
            !receiver
                .try_iter()
                .any(|event| matches!(event, JobEvent::Recovering(..)))
        );
        assert_eq!(seen.lock().unwrap().len(), 4);
    }

    #[test]
    fn checkpoint_survives_worker_failure_and_resumes_without_duplicate_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("1");
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let cancel = AtomicBool::new(false);
        execute(
            &mut session,
            json!({"action":"add_track","name":"Kit","kind":"drum"}),
            None,
            &Settings::default(),
            &cancel,
        )
        .unwrap();
        execute(&mut session, json!({"action":"generate_phrase","track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}), None, &Settings::default(), &cancel).unwrap();
        save_checkpoint(&mut session, &folder).unwrap();
        let original = session.project().tracks.clone();
        drop(session);
        let answer = json!({"role":"assistant","content":"Verified the existing score; complete."})
            .to_string();
        let (url, seen) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let mut candidate = assignment();
        candidate.error = Some("Connection interrupted after writing notes".into());
        let (sender, _) = mpsc::channel();
        let result = compose(
            &candidate,
            prefs,
            Settings::default(),
            folder.clone(),
            None,
            &cancel,
            &sender,
            &[],
        )
        .unwrap();
        assert!(result.audio.peak() > 1e-8);
        let mut restored = Session::new(SessionOptions::headless()).unwrap();
        restored.open(&folder.join("song/song.auris")).unwrap();
        assert_eq!(restored.project().tracks, original);
        assert!(seen.lock().unwrap()[0].contains("Connection interrupted after writing notes"));
    }

    #[test]
    fn tool_call_limit_stops_without_auto_recovery_and_explicit_recovery_keeps_the_score() {
        let call =
            |id: String, name: &str, args: serde_json::Value| {
                crate::tests::completion(&json!({"role":"assistant","tool_calls":[{
                "id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}
            }]}).to_string(), "tool_calls")
            };
        let mut responses = vec![call(
            "setup".into(),
            "add_track",
            json!({"name":"Kit","kind":"drum"}),
        )];
        responses.extend((0..100).map(|id| call(format!("read-{id}"), "capabilities", json!({}))));
        let (url, seen) = crate::tests::mock_server(responses);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            max_tool_calls: Some(100),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("1");
        let (sender, receiver) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        let result = recover_candidate(
            &assignment(),
            &cancel,
            &sender,
            |_, _| true,
            |candidate| {
                attempts += 1;
                compose(
                    candidate,
                    prefs.clone(),
                    Settings::default(),
                    folder.clone(),
                    None,
                    &cancel,
                    &sender,
                    &[],
                )
            },
        );
        let error = result
            .err()
            .expect("the configured limit must stop this candidate");
        assert_eq!(crate::tool_calls::limit_from_error(&error), Some(100));
        assert_eq!(attempts, 1);
        assert_eq!(seen.lock().unwrap().len(), 101);
        assert!(
            !receiver
                .try_iter()
                .any(|event| matches!(event, JobEvent::Recovering(..)))
        );
        let mut restored = Session::new(SessionOptions::headless()).unwrap();
        restored
            .open(&folder.join("checkpoint/checkpoint.auris"))
            .unwrap();
        assert_eq!(restored.project().tracks.len(), 1);
        drop(restored);

        let (url, _) = crate::tests::mock_server(vec![
            call(
                "continue".into(),
                "generate_phrase",
                json!({"track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
            ),
            crate::tests::completion(r#"{"role":"assistant","content":"Finished"}"#, "stop"),
        ]);
        let mut candidate = assignment();
        candidate.error = Some(error);
        let prefs = AgentPreferences {
            url,
            max_tool_calls: Some(250),
            ..prefs
        };
        let recovered = compose(
            &candidate,
            prefs,
            Settings::default(),
            folder.clone(),
            None,
            &cancel,
            &sender,
            &[],
        )
        .unwrap();
        assert!(recovered.audio.peak() > 1e-8);
        let mut restored = Session::new(SessionOptions::headless()).unwrap();
        restored.open(&folder.join("song/song.auris")).unwrap();
        assert_eq!(restored.project().tracks.len(), 1);
    }

    #[test]
    fn composer_creates_persistent_audition_through_real_session_tools() {
        let call = |id: &str, name: &str, arguments: serde_json::Value| {
            json!({"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}).to_string()
        };
        let record = call(
            "record-1",
            "production_record",
            json!({"operation":{"kind":"enter_phase","phase":"score","reason":"new song","writing_order":"rhythm_first"}}),
        );
        let setup = call("setup-1", "add_track", json!({"name":"Kit","kind":"drum"}));
        let status = call(
            "status-1",
            "report_status",
            json!({"status":"ドラムの基本パターンを
書いています"}),
        );
        let phrase = call(
            "phrase-1",
            "generate_phrase",
            json!({"track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
        );
        let inspect = call(
            "inspect-1",
            "inspect_audio",
            json!({"start_bar":1,"bars":2}),
        );
        let answer = json!({"role":"assistant","content":"Finished"}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            // Score phase worker:
            crate::tests::completion(&record, "tool_calls"),
            crate::tests::completion(&setup, "tool_calls"),
            crate::tests::completion(&status, "tool_calls"),
            crate::tests::completion(&phrase, "tool_calls"),
            crate::tests::completion(&inspect, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
            // A two-bar drum sketch with no sections or roles is sent back twice for its
            // structure, then handed off to Arrangement and Mix workers.
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            // Arrangement phase worker (sent back twice for unmet checks, then hands off):
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            // Mix phase worker (sent back twice for unmet checks, then finishes):
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver) = mpsc::channel();
        let result = compose(
            &assignment(),
            prefs,
            Settings::default(),
            dir.path().join("1"),
            None,
            &AtomicBool::new(false),
            &sender,
            &[],
        )
        .unwrap();
        assert!(result.audio.peak() > 1e-8);
        assert!(dir.path().join("1/song/song.auris").is_file());
        assert_eq!(seen.lock().unwrap().len(), 14);
        assert!(seen.lock().unwrap()[1].contains("worker_lifetime"));
        assert!(seen.lock().unwrap()[6].contains("roles_registered"));
        let events: Vec<_> = receiver.try_iter().collect();
        let completed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                JobEvent::Tool(_, name, Some(ok), _) => Some((name.as_str(), ok.is_ok())),
                _ => None,
            })
            .collect();
        assert_eq!(
            completed,
            vec![
                ("production_record", true),
                ("add_track", true),
                ("report_status", true),
                ("generate_phrase", true),
                ("inspect_audio", true)
            ]
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, JobEvent::Progress(_, stage) if stage == "compose"))
        );
        // The composer's own line reaches the card as one line, and is not mistaken for a stage.
        let statuses: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                JobEvent::Status(_, status) => Some(status.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(statuses, ["ドラムの基本パターンを 書いています"]);
    }

    #[test]
    fn the_card_shows_the_composers_words_only_while_it_composes() {
        let mut snapshot = Snapshot {
            threads: Vec::new(),
            document: Document::default(),
            candidates: BTreeMap::new(),
            checkpoints: BTreeMap::new(),
            previews: BTreeMap::new(),
            preview_errors: BTreeMap::new(),
            progress: BTreeMap::new(),
            running_since: BTreeMap::new(),
            live_timings: BTreeMap::new(),
            status: BTreeMap::new(),
            tool_failures: BTreeMap::new(),
            planning: false,
            preferences: Preferences::default(),
            error: None,
            working: BTreeSet::new(),
            composition: CompositionProgress::default(),
            handled: 0,
        };
        snapshot.progress.insert(1, "melody".into());
        assert_eq!(snapshot.status_line(1), None);
        snapshot.status.insert(1, "サビの歌詞を当てています".into());
        assert_eq!(snapshot.status_line(1), Some("サビの歌詞を当てています"));
        for host in [
            "planning",
            "render_wait",
            "render",
            "stopping",
            "recovering",
        ] {
            snapshot.progress.insert(1, host.into());
            assert_eq!(snapshot.status_line(1), None, "{host}");
        }
        snapshot.progress.remove(&1);
        assert_eq!(snapshot.status_line(1), None);
    }
    #[test]
    fn cancellation_prevents_model_work_and_output() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, _) = mpsc::channel();
        let result = compose(
            &assignment(),
            AgentPreferences::default(),
            Settings::default(),
            dir.path().join("1"),
            None,
            &AtomicBool::new(true),
            &sender,
            &[],
        );
        assert!(result.is_err());
        assert!(!dir.path().join("1").exists());
    }
    #[test]
    fn child_cannot_export_to_an_arbitrary_path() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let error = execute(
            &mut session,
            json!({"action":"render","path":"untrusted.wav"}),
            None,
            &Settings::default(),
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(error.contains("not available"));
    }
    #[test]
    fn director_response_errors_distinguish_truncation_and_never_echo_input() {
        for (reply, expected) in [
            (" ", "Empty director response"),
            ("{", "Incomplete director response"),
            ("QA QA", "Invalid director response"),
            (r#"{"private-field":"secret"}"#, "Invalid director fields"),
            (
                r#"{"reply":"ok","directions":[]} {}"#,
                "Invalid director response",
            ),
        ] {
            assert_eq!(decision(reply).err().unwrap(), expected);
        }
        let fenced = "``` JSON\r\n{\"reply\":\"ok\",\"directions\":[]}\r\n```";
        assert_eq!(decision(fenced).unwrap().reply, "ok");
    }

    #[test]
    fn clarification_does_not_dispatch_composers() {
        assert!(
            decision(r#"{"reply":"歌ものですか？","directions":[]}"#)
                .unwrap()
                .directions
                .is_empty()
        );
    }
    #[test]
    fn a_question_can_come_with_a_choice_card_and_an_unanswerable_one_is_refused() {
        let answer = decision(r#"{"reply":"まず雰囲気を。","directions":[],"choices":{"question":"どんな雰囲気？","options":[{"label":"明るい"},{"label":"切ない","detail":"短調寄り"}],"multiple":false}}"#).unwrap();
        let card = answer.choices.unwrap();
        assert_eq!(card.options[1].detail.as_deref(), Some("短調寄り"));
        assert!(
            decision(r#"{"reply":"ok","directions":[],"choices":null}"#)
                .unwrap()
                .choices
                .is_none()
        );
        let single = r#"{"reply":"?","directions":[],"choices":{"question":"Which?","options":[{"label":"Only"}]}}"#;
        assert!(decision(single).err().unwrap().contains("choices"));
    }

    #[test]
    fn a_numbered_list_becomes_a_card_only_when_it_could_be_answered() {
        let (reply, card) =
            numbered_choices("いいですね。\n１．サビを足す\n２．ベースを動かす\nどれにしますか？")
                .unwrap();
        assert_eq!(reply, "いいですね。\nどれにしますか？");
        assert_eq!(card.question, "どれにしますか？");
        assert_eq!(card.options[1].label, "ベースを動かす");
        assert!(numbered_choices("1. Only one\nWhich?").is_none());
        assert!(numbered_choices("No list here.").is_none());
        assert!(numbered_choices("1. Same\n2. Same\nWhich?").is_none());
    }

    #[test]
    fn single_direction_is_accepted() {
        let answer = decision(r#"{"reply":"作ります","directions":[{"title":"A","description":"Piano","instructions":"Compose"}]}"#).unwrap();
        assert_eq!(answer.directions.len(), 1);
    }

    #[test]
    fn two_directions_are_accepted() {
        let directions = vec![assignment().direction; 2];
        let answer =
            decision(&json!({"reply":"Compare these", "directions":directions}).to_string())
                .unwrap();
        assert_eq!(answer.directions.len(), 2);
    }

    #[test]
    fn oversized_batch_is_rejected() {
        let directions = vec![assignment().direction; 4];
        assert!(
            decision(&json!({"reply":"Compare these", "directions":directions}).to_string())
                .is_err()
        );
    }

    #[test]
    fn a_long_conversation_is_summarized_once_while_the_director_is_idle() {
        use auris_session::workshop::digest_policy::*;
        let summary = "The user wants a calm piano piece in D minor.";
        let answer = json!({"role":"assistant","content":summary}).to_string();
        let (url, requests) =
            crate::tests::mock_server(vec![crate::tests::completion(&answer, "stop")]);
        let directory = tempfile::tempdir().unwrap();
        let (sender, _) = mpsc::channel();
        let mut owner = Owner::new(
            Store::new(directory.path().into()),
            Settings::default(),
            sender,
        );
        owner.snapshot.preferences.enabled = false;
        owner.prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        for index in 0..=CONVERSATION_MESSAGES {
            owner.snapshot.document.messages.push(Message {
                choices: None,
                references: vec![],
                attachments: Vec::new(),
                user: index % 2 == 0,
                text: format!("message {index}"),
            });
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while owner.snapshot.document.digest.is_empty() {
            owner.digest();
            assert!(Instant::now() < deadline, "the summary never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(owner.snapshot.document.digest, summary);
        assert_eq!(
            owner.snapshot.document.model_messages().len(),
            CONVERSATION_KEEP
        );
        assert_eq!(
            owner.snapshot.document.messages.len(),
            CONVERSATION_MESSAGES + 1
        );
        owner.digest();
        assert!(owner.conversation_digest.is_none());
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].contains("message 0"));
        assert!(!requests[0].contains(&format!("message {CONVERSATION_MESSAGES}")));
        let stored = Store::new(directory.path().into()).load().unwrap();
        assert_eq!(stored.digest, summary);
        let assignment = composition_assignment(&assignment(), &owner.snapshot.document);
        let assignment: serde_json::Value = serde_json::from_str(&assignment).unwrap();
        assert_eq!(assignment["conversation_summary"], summary);
        assert_eq!(
            assignment["conversation"].as_array().unwrap().len(),
            CONVERSATION_KEEP
        );
    }

    #[test]
    fn hearing_composer_can_call_listen_and_mix_balance_and_sees_listening_guidance() {
        let call = |id: &str, name: &str, arguments: serde_json::Value| {
            json!({"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}).to_string()
        };
        let enter_score = call(
            "score-phase",
            "production_record",
            json!({"operation":{"kind":"enter_phase","phase":"score","reason":"new song","writing_order":"rhythm_first"}}),
        );
        let setup = call("setup-1", "add_track", json!({"name":"Kit","kind":"drum"}));
        let phrase = call(
            "phrase-1",
            "generate_phrase",
            json!({"track":1,"part":"drums","start_bar":1,"bars":2,"seed":42}),
        );
        let balance = call("balance-1", "mix_balance", json!({"start_bar":1,"bars":2}));
        let audition = call("listen-1", "listen", json!({"start_bar":1,"bars":2}));
        let help = call("help-1", "tool_help", json!({"name":"listen"}));
        let answer = json!({"role":"assistant","content":"Finished"}).to_string();
        let (url, seen) = crate::tests::mock_server(vec![
            // Score phase worker:
            crate::tests::completion(&enter_score, "tool_calls"),
            crate::tests::completion(&setup, "tool_calls"),
            crate::tests::completion(&phrase, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            // Arrangement phase worker:
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            // Mix phase worker (runs mix_balance, listen and tool_help with hearing guidance):
            crate::tests::completion(&balance, "tool_calls"),
            crate::tests::completion(&audition, "tool_calls"),
            crate::tests::completion(&help, "tool_calls"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
            crate::tests::completion(&answer, "stop"),
        ]);
        let prefs = AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let (sender, receiver) = mpsc::channel();
        let result = compose(
            &assignment(),
            prefs,
            Settings::default(),
            dir.path().join("1"),
            None,
            &AtomicBool::new(false),
            &sender,
            &[],
        )
        .unwrap();
        assert!(result.audio.peak() > 1e-8);
        let completed: Vec<_> = receiver
            .try_iter()
            .filter_map(|event| match event {
                JobEvent::Tool(_, name, Some(ok), _) => Some((name, ok)),
                _ => None,
            })
            .collect();
        assert!(
            completed
                .iter()
                .any(|(n, ok)| n == "mix_balance" && ok.is_ok()),
            "{completed:?}"
        );
        assert!(
            completed.iter().any(|(n, ok)| n == "listen" && ok.is_ok()),
            "{completed:?}"
        );
        assert!(
            completed
                .iter()
                .any(|(n, ok)| n == "tool_help" && ok.is_ok()),
            "{completed:?}"
        );
        let requests = seen.lock().unwrap();
        // Mix phase instructions include hearing guidance for an audio-capable composer.
        assert!(
            requests
                .iter()
                .any(|r| r.contains("Listening pass (audio input active):")),
            "expected hearing phase instructions in mix phase"
        );
        // Listen delivered actual WAV audio to the next request.
        assert!(
            requests.iter().any(|r| r.contains("input_audio")),
            "expected audio payload after listen tool call"
        );
        // tool_help exposed listen's schema when hearing is enabled.
        assert!(
            requests.iter().any(|r| r.contains("\"include_tail\"")),
            "expected listen schema from tool_help"
        );
        // Full-mix listen evidence was retained in production.json even without a preceding inspect_project.
        let saved: auris_session::production_record::Record =
            serde_json::from_slice(&std::fs::read(dir.path().join("1").join(RECORD)).unwrap())
                .unwrap();
        assert!(
            saved
                .evidence
                .iter()
                .any(|entry| entry.tool == "listen" && entry.track.is_none()),
            "expected listen evidence in production.json: {:?}",
            saved.evidence
        );
        // Hearing phase_scope prompts mention listen directly.
        assert!(
            requests
                .iter()
                .any(|r| r.contains("call listen on full representative sections")),
            "expected hearing phase_scope to name listen"
        );
    }
}
