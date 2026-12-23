//! Durable new-song conversations and evidence-based preference retrieval.
//! All methods that touch storage must run away from the UI thread.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One readable turn, kept independently from provider memory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    /// Archived user references, resolved for display and explicit reuse by the workshop.
    #[serde(default)]
    pub attachments: Vec<PathBuf>,
    /// Whether the user authored this message.
    pub user: bool,
    /// Original text, including authored lyric line breaks.
    pub text: String,
    /// Exact symbolic references captured on submission, independent of later file edits.
    #[serde(default)]
    pub references: Vec<Reference>,
    /// Fixed answers the director offered with this reply, drawn as a card under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<crate::choices::ChoiceCard>,
}

/// One readable attachment and its bounded model-facing snapshot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reference {
    /// Explicitly attached local file, retained for display and editor handoff.
    pub path: PathBuf,
    /// Decoded note, chord or instrument data; never an audio-listening claim.
    pub text: String,
    /// Storage only: the file in the conversation folder that holds [`Reference::text`] when it
    /// was too long to keep inline. [`Store::load`] reads it back and clears this, so it is
    /// always `None` in memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
}

/// One independent candidate assignment.
///
/// Unknown fields are ignored rather than refused: conversations and preference history keep
/// every direction ever dispatched, and a field a later build no longer reads must not stop them
/// opening.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Direction {
    /// Short, user-facing name.
    pub title: String,
    /// Audible distinction from the other alternatives.
    pub description: String,
    /// Complete instructions for the isolated composer.
    pub instructions: String,
    /// Exact parent track IDs whose note clips must remain unchanged.
    #[serde(default)]
    pub protected_tracks: Vec<u64>,
    /// Earlier candidates of this conversation, other than the parent, whose saved clips the
    /// composer may restore exactly; for example the version a user asks to go back to.
    #[serde(default)]
    pub sources: Vec<u64>,
    /// Input projects of this conversation — other songs the user attached — whose bars the
    /// composer may place into the score, for a medley or a mashup. See [`InputProject`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<u64>,
}

/// Another song the user attached for a medley or a mashup, as the conversation holds it.
///
/// The conversation keeps its own copy, saved when the message was sent, the way it keeps every
/// other attachment: what the composers place is the song the user pointed at then, not whatever
/// the file has become since. Its id comes from [`Document::next_id`], so it never collides with
/// a candidate's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputProject {
    /// Stable local ID, shared with candidates' numbering.
    pub id: u64,
    /// The song's name, for the user and the director.
    pub title: String,
    /// The file the user attached, for display only.
    pub origin: PathBuf,
    /// Index of the message it was attached to.
    pub message: usize,
    /// Its outline — sections, tempo, key, chords, lyrics and tracks — as the director reads it.
    pub outline: String,
    /// Assets the copy could not find, by name; their parts may arrive silent or be left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// Persisted candidate identity; IDs also name private artifact directories.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Candidate {
    /// Stable local ID.
    pub id: u64,
    /// Exact source candidate, when continuing an existing song.
    pub parent: Option<u64>,
    /// Composition assignment.
    pub direction: Direction,
    /// True only after document, assets and audition have been saved.
    pub ready: bool,
    /// Persistent production notes, retained even on successful completion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<ProductionIssue>,
    /// Failure retained across reopening.
    pub error: Option<String>,
    /// Automatic recoveries consumed since the last explicit recovery request.
    #[serde(default)]
    pub recoveries: u32,
    /// Tool usage across all attempts, retained with the conversation.
    #[serde(default)]
    pub tools: std::collections::BTreeMap<String, ToolUsage>,
    /// Explicit human feedback for this exact finished candidate.
    #[serde(default)]
    pub feedback: Option<Feedback>,
    /// What producing it has cost so far, across every attempt.
    #[serde(default)]
    pub production: Production,
}

/// A composer-reported deviation from the assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductionIssue {
    /// What the user requested, including the part where relevant.
    pub requested: String,
    /// What was used instead, or what remains missing.
    pub actual: String,
    /// Cause or relevant limitation.
    pub reason: String,
    /// True if the request remains unfulfilled.
    pub unmet: bool,
}

impl ProductionIssue {
    /// Keep reports compact and single-line on the candidate card.
    pub fn validate(&self) -> Result<(), String> {
        for field in [&self.requested, &self.actual, &self.reason] {
            if field.trim().is_empty()
                || field.chars().count() > 160
                || field.chars().any(char::is_control)
            {
                return Err("Each issue field needs 1..160 printable characters".into());
            }
        }
        Ok(())
    }
}

impl Candidate {
    /// Failed sound-related calls are historical evidence, including recovered retries.
    pub fn sound_failures(&self) -> Vec<(&str, u64)> {
        self.tools
            .iter()
            .filter_map(|(tool, usage)| {
                let action = tool.rsplit('.').next()?;
                (usage.failed > 0
                    && matches!(
                        action,
                        "setup_tracks"
                            | "set_instrument"
                            | "set_singer_voice"
                            | "sing"
                            | "effects"
                            | "set_effect"
                            | "search_instruments"
                            | "search_instruments_batch"
                    ))
                .then_some((action, usage.failed))
            })
            .collect()
    }

    /// Keep the latest report for each requirement across retries.
    pub fn record_issue(&mut self, issue: ProductionIssue) {
        self.issues.retain(|old| old.requested != issue.requested);
        self.issues.push(issue);
        if self.issues.len() > 32 {
            self.issues.remove(0);
        }
    }
}

/// The time and tokens a candidate's production has spent, summed over its attempts.
///
/// Time is the composer's wall-clock time from launch to finish, rendering included; an attempt
/// still running adds its own share on top (see the workshop snapshot). Tokens are what the
/// backend reported, input and output, cached input counted as input.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Production {
    /// Seconds spent in finished attempts.
    pub seconds: f64,
    /// Input tokens the model read, cached reads included.
    pub input_tokens: u64,
    /// Tokens the model wrote, reasoning included where the backend counts it there.
    pub output_tokens: u64,
    /// Breakdown recorded by the workshop, starting with the first instrumented attempt.
    pub timing: ProductionTiming,
}

impl Production {
    /// Every token the production has cost.
    pub fn tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
}

/// Non-overlapping wall-clock times measured for a workshop candidate.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ProductionTiming {
    /// Total elapsed time covered by the breakdown, in microseconds.
    pub elapsed_us: u64,
    /// Waiting for the model or its backend while no tool call was in flight.
    pub model_wait_us: u64,
    /// Elapsed time with one or more tool calls in flight, counted once.
    pub tool_us: u64,
}

impl ProductionTiming {
    /// Time in host work such as startup, recovery and final rendering, in microseconds.
    pub fn other_us(self) -> u64 {
        self.elapsed_us
            .saturating_sub(self.model_wait_us)
            .saturating_sub(self.tool_us)
    }
}

/// A user's rating and optional listening impressions, scoped to one conversation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Feedback {
    /// Whole-star rating, from one through five.
    pub rating: u8,
    /// User-authored impressions, up to 2,000 Unicode characters.
    pub comment: String,
}

impl Feedback {
    /// Validate the rating and comment before changing durable conversation state.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=5).contains(&self.rating) {
            return Err("Choose a rating from 1 to 5".into());
        }
        if self.comment.chars().count() > 2000 {
            return Err("Feedback must contain at most 2000 characters".into());
        }
        Ok(())
    }
}

/// Execution counts for one tool, including unfinished and interrupted calls.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ToolUsage {
    /// Calls observed starting.
    pub total: u64,
    /// Calls that returned successfully.
    pub succeeded: u64,
    /// Calls that returned an error.
    pub failed: u64,
    /// Calls interrupted before a result was received.
    pub interrupted: u64,
    /// Sum of call durations in microseconds, including time spent in interrupted calls.
    /// Calls that overlap each other still contribute their individual durations.
    pub elapsed_us: u64,
}

impl ToolUsage {
    /// Calls still awaiting a result.
    pub fn running(&self) -> u64 {
        self.total
            .saturating_sub(self.succeeded + self.failed + self.interrupted)
    }

    /// Finish pending observations without treating cancellation as a tool failure.
    pub fn interrupt(&mut self) {
        self.interrupted += self.running();
    }
}

/// A comparison is retained even after another round is generated.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Round {
    /// Transcript position immediately after the director's response.
    pub after_message: usize,
    /// Alternatives in stable display order.
    pub candidates: Vec<Candidate>,
}

/// A Workshop picker selection. Connection credentials and paths stay in settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelChoice {
    /// Runtime identifier, such as "claude" or "codex".
    pub backend: String,
    /// API dialect for a configured network model.
    pub provider: String,
    /// Provider model ID, empty when the terminal CLI chooses its own model.
    pub model: String,
}

/// Provider-independent workshop state, separate from score undo history.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    /// Last selected conversation model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub director_model: Option<ModelChoice>,
    /// Independently selected candidate composer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composer_model: Option<ModelChoice>,
    /// Host-assigned workshop thread identity; older histories use `default` when loaded.
    pub thread_id: String,
    /// Optional user-assigned title, otherwise derived from the first request.
    pub title: String,
    /// Hidden from the ordinary sidebar while remaining recoverable.
    pub archived: bool,
    /// Monotonic identity allocator.
    pub next_id: u64,
    /// Full readable conversation.
    pub messages: Vec<Message>,
    /// Comparison history and parent links.
    pub rounds: Vec<Round>,
    /// Current musical baseline.
    pub selected: Option<u64>,
    /// Unsent composer contents.
    pub draft: String,
    /// Unsent local references, restored beside the draft message.
    pub draft_attachments: Vec<PathBuf>,
    /// Model-written summary standing in for the first [`Document::digested`] messages whenever
    /// the conversation is handed to a model. The readable transcript keeps every message.
    pub digest: String,
    /// How many leading messages [`Document::digest`] replaces in model context.
    pub digested: usize,
    /// Other songs attached to this conversation for medleys and mashups, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<InputProject>,
}

/// When a conversation's model-facing tail is summarized, and how much of it stays verbatim.
///
/// Measured over the messages after [`Document::digested`], so a summary resets the count. The
/// character budget is the codebase's two-characters-per-token estimate of about 12,000 tokens:
/// small enough to leave a local model's context room for the score and the protocol, large
/// enough that an ordinary request-and-revision exchange never triggers it.
pub mod digest_policy {
    /// Messages in the model-facing tail that start a conversation summary.
    pub const CONVERSATION_MESSAGES: usize = 24;
    /// Characters (text and decoded references) in the model-facing tail that start one.
    pub const CONVERSATION_CHARS: usize = 24_000;
    /// Newest messages always passed verbatim, so numbered options stay resolvable.
    pub const CONVERSATION_KEEP: usize = 6;
    /// Longest accepted conversation summary.
    pub const CONVERSATION_SUMMARY_CHARS: usize = 4_000;
    /// Stored choices that start a preference summary.
    pub const PREFERENCE_CHOICES: usize = 16;
    /// Newest choices kept verbatim, and given to the director verbatim.
    pub const PREFERENCE_KEEP: usize = 8;
    /// Longest accepted preference summary.
    pub const PREFERENCE_SUMMARY_CHARS: usize = 2_000;
}

impl Document {
    /// Baseline for further edits: an explicit selection, or the latest single finished song.
    /// Failed rounds do not replace a usable baseline, and comparisons require a user choice.
    /// This does not change the explicit selection or record preference evidence.
    pub fn continuation_candidate(&self) -> Option<&Candidate> {
        if let Some(selected) = self.selected {
            return self
                .rounds
                .iter()
                .flat_map(|r| &r.candidates)
                .find(|c| c.id == selected && c.ready);
        }
        let round = self
            .rounds
            .iter()
            .rev()
            .find(|r| r.candidates.iter().any(|c| c.ready))?;
        match round.candidates.as_slice() {
            [candidate] => Some(candidate),
            _ => None,
        }
    }

    /// The messages a model receives verbatim: everything after the summarized prefix.
    pub fn model_messages(&self) -> &[Message] {
        &self.messages[self.digested.min(self.messages.len())..]
    }

    /// The new [`Document::digested`] count when the model-facing tail has outgrown
    /// [`digest_policy`]; the newest [`digest_policy::CONVERSATION_KEEP`] messages stay verbatim.
    pub fn digest_due(&self) -> Option<usize> {
        use digest_policy::*;
        let tail = self.model_messages();
        if tail.len() <= CONVERSATION_KEEP {
            return None;
        }
        let chars: usize = tail
            .iter()
            .map(|m| {
                m.text.chars().count()
                    + m.references
                        .iter()
                        .map(|r| r.text.chars().count())
                        .sum::<usize>()
            })
            .sum();
        (tail.len() > CONVERSATION_MESSAGES || chars > CONVERSATION_CHARS)
            .then(|| self.messages.len() - CONVERSATION_KEEP)
    }

    /// Replace `messages[..to]` in model context with `summary`, written from the state where
    /// `from` messages were already summarized. A summary written against an older prefix, or
    /// one that is empty or too long, is refused and leaves the document unchanged.
    pub fn apply_digest(&mut self, from: usize, to: usize, summary: &str) -> Result<(), String> {
        let summary = summary.trim();
        if self.digested != from || to <= from || to > self.messages.len() {
            return Err("The conversation changed while it was being summarized".into());
        }
        if summary.is_empty() || summary.chars().count() > digest_policy::CONVERSATION_SUMMARY_CHARS
        {
            return Err("The model returned an empty or oversized conversation summary".into());
        }
        self.digest = summary.to_owned();
        self.digested = to;
        Ok(())
    }

    /// Compact sidebar title without treating model output as user metadata.
    pub fn sidebar_title(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.messages
            .iter()
            .find(|m| m.user)
            .map_or_else(String::new, |m| {
                m.text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(60)
                    .collect()
            })
    }
    /// Rename this conversation without changing its identity or generated candidates.
    pub fn rename(&mut self, title: &str) -> Result<(), String> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 80 {
            return Err("Conversation titles must contain 1 to 80 characters".into());
        }
        self.title = title.to_owned();
        Ok(())
    }
    /// The name a person calls a candidate by, such as `1B` for the second song of the first
    /// round; see [`candidate_label`]. `None` for an ID this conversation never offered.
    pub fn candidate_label(&self, id: u64) -> Option<String> {
        self.rounds.iter().enumerate().find_map(|(round, r)| {
            r.candidates
                .iter()
                .position(|c| c.id == id)
                .map(|position| candidate_label(round, position))
        })
    }

    /// Record or replace feedback only for a completed candidate in this conversation.
    pub fn record_feedback(&mut self, id: u64, feedback: Feedback) -> Result<(), String> {
        feedback.validate()?;
        let candidate = self
            .rounds
            .iter_mut()
            .flat_map(|r| &mut r.candidates)
            .find(|c| c.id == id && c.ready)
            .ok_or("Feedback requires a completed candidate")?;
        candidate.feedback = Some(feedback);
        Ok(())
    }
}

/// A candidate's label: the round counted from 1, then its place in that round as a letter.
///
/// `1B` is the second song of the first round. A person can say "1B's chorus" where an ID would
/// mean nothing to them, and the label stays the same when the conversation is reopened, because
/// rounds and their candidates keep their order. Past `Z` the letters run on as `AA`, `AB`, the
/// way spreadsheet columns do, though a round never offers that many.
pub fn candidate_label(round: usize, position: usize) -> String {
    let mut letters = Vec::new();
    let mut rest = position + 1;
    while rest > 0 {
        rest -= 1;
        letters.push(char::from(b'A' + (rest % 26) as u8));
        rest /= 26;
    }
    letters.reverse();
    format!("{}{}", round + 1, letters.into_iter().collect::<String>())
}

/// A choice is evidence of a relative preference, never a dislike of every other song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    /// Conversation identity, preventing collisions between projects.
    pub conversation: String,
    /// Candidate identity within the conversation.
    pub candidate: u64,
    /// Stable comparison identity; different rounds may reuse the same titles.
    #[serde(default)]
    pub round: u64,
    /// User's request and context, not an inferred personality trait.
    pub context: String,
    /// All alternatives actually offered.
    pub alternatives: Vec<Direction>,
    /// Selected alternative's position.
    pub chosen: usize,
}

/// Local preference evidence. Explicit current instructions always take precedence.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Whether to record and retrieve choices.
    pub enabled: bool,
    /// Bounded recent evidence, with original context.
    pub selections: Vec<Selection>,
    /// Model-written summary of the choices moved to the archive, given to the director beside
    /// the recent choices. Empty until the history first outgrows
    /// [`digest_policy::PREFERENCE_CHOICES`].
    pub digest: String,
    /// How many archived choices [`Preferences::digest`] covers.
    pub digested: u64,
    /// Whether the person rewrote [`Preferences::digest`] by hand since a model last wrote it,
    /// so the director is told it is the person's own account rather than a model's guess.
    pub digest_edited: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            selections: Vec::new(),
            digest: String::new(),
            digested: 0,
            digest_edited: false,
        }
    }
}

impl Preferences {
    /// Correct or remove an observation, rejecting stale edits from another window.
    /// Candidate identities and the offered alternatives remain unchanged. A correction
    /// becomes the newest evidence so it is included in the next bounded retrieval.
    pub fn revise_selection(
        &mut self,
        original: &Selection,
        correction: Option<(String, usize)>,
    ) -> Result<(), String> {
        let index = self
            .selections
            .iter()
            .position(|s| s == original)
            .ok_or_else(|| {
                "This preference changed. Refresh the history and try again.".to_owned()
            })?;
        if let Some((context, chosen)) = correction {
            if context.trim().is_empty() || chosen >= original.alternatives.len() {
                return Err("Enter a request and choose one of the offered alternatives.".into());
            }
            let mut revised = self.selections.remove(index);
            revised.context = context;
            revised.chosen = chosen;
            self.selections.push(revised);
        } else {
            self.selections.remove(index);
        }
        Ok(())
    }

    /// Record a choice once; selecting another alternative replaces that comparison's vote.
    pub fn record(&mut self, selection: Selection) {
        if !self.enabled {
            return;
        }
        self.selections.retain(|old| {
            !(old.conversation == selection.conversation && old.round == selection.round)
        });
        self.selections.push(selection);
        if self.selections.len() > 100 {
            self.selections.remove(0);
        }
    }

    /// The oldest choices to fold into the summary once the history has outgrown
    /// [`digest_policy::PREFERENCE_CHOICES`], leaving the newest
    /// [`digest_policy::PREFERENCE_KEEP`] verbatim. Nothing is summarized while recording is off.
    pub fn digest_due(&self) -> Option<&[Selection]> {
        use digest_policy::*;
        (self.enabled && self.selections.len() >= PREFERENCE_CHOICES)
            .then(|| &self.selections[..self.selections.len() - PREFERENCE_KEEP])
    }

    /// Bounded attributed evidence for a director: the newest choices verbatim, and a summary of
    /// older ones that says it is a summary, so the director can weigh it as weaker still.
    pub fn context(&self) -> String {
        if !self.enabled {
            return String::new();
        }
        let recent = self.selections.iter().rev().take(digest_policy::PREFERENCE_KEEP).map(|s| serde_json::json!({
            "context":s.context, "chosen":s.chosen,
            "alternatives":s.alternatives.iter().map(|d| serde_json::json!({"title":d.title,"description":d.description})).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        let mut evidence = serde_json::json!({ "recent_choices": recent });
        if !self.digest.is_empty() {
            evidence["older_choices_summary"] = serde_json::json!({
                "choices": self.digested,
                "summary": self.digest,
                "source": if self.digest_edited {
                    "summary of recorded choices, corrected by the user"
                } else {
                    "model-written summary of recorded choices"
                },
            });
        }
        evidence.to_string()
    }
}

/// Song-conversation storage. The application keeps one library, [`Store::library`], because the
/// workshop starts songs rather than editing one: it opens before any project exists, so a store
/// keyed by the open document would begin empty on every launch.
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    library_root: PathBuf,
    thread_id: String,
}

/// A song conversation shown in the workshop sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    /// Opaque host-assigned directory identity.
    pub id: String,
    /// User title or first request; empty means an untitled conversation.
    pub title: String,
    /// Whether the conversation is in the archive.
    pub archived: bool,
    /// When the conversation last gained or lost a message, in seconds since the Unix epoch.
    ///
    /// Opening, leaving, renaming or archiving a conversation saves it too, but does not move it
    /// in the sidebar: only the exchange itself counts as an update.
    pub updated: u64,
}

/// When a conversation's transcript last changed length, kept beside it in [`ACTIVITY_FILE`].
///
/// A sidecar rather than a field of [`Document`], because every holder of a document saves its
/// own copy: a stamp carried inside the document would be stale in the caller's copy and be
/// renewed on every later save.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Activity {
    /// Messages in the transcript when [`Activity::at`] was taken.
    messages: usize,
    /// Seconds since the Unix epoch.
    at: u64,
}

/// Project file within an input project's folder, [`Store::input_path`].
pub const INPUT_DOCUMENT: &str = "song/song.auris";

/// Project file within a workshop candidate's folder that recovery resumes.
pub const CHECKPOINT_DOCUMENT: &str = "checkpoint/checkpoint.auris";

impl Store {
    /// Hold one process-wide workshop owner until its worker exits.
    pub fn lease(&self) -> Result<std::fs::File, String> {
        std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("workshop.lock"))
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|_| "This song conversation is already open in another window".to_string())?;
        Ok(file)
    }

    /// Copy closed workshop history and exact artifacts to another, absent, location.
    pub fn copy_to(&self, destination: &Self) -> Result<(), String> {
        if self.root == destination.root || !self.root.exists() {
            return Ok(());
        }
        let _lease = self.lease()?;
        let mut thread_leases = Vec::new();
        if self.thread_id == "default" {
            for thread in self.threads()? {
                if thread.id != "default" {
                    thread_leases.push(self.thread(&thread.id)?.lease()?);
                }
            }
        }
        if destination.root.exists() {
            if let (Ok(source), Ok(target)) = (
                std::fs::read(self.root.join("conversation.json")),
                std::fs::read(destination.root.join("conversation.json")),
            ) && source == target
                && self.same_thread_history(destination)?
            {
                return Ok(());
            }
            return Err("Destination contains a different workshop conversation".into());
        }
        let parent = destination.root.parent().ok_or("Missing workshop parent")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        copy_tree(&self.root, staging.path())?;
        std::fs::rename(staging.path(), &destination.root).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn same_thread_history(&self, other: &Self) -> Result<bool, String> {
        let mut source = self
            .threads()?
            .into_iter()
            .map(|t| t.id)
            .collect::<Vec<_>>();
        let mut target = other
            .threads()?
            .into_iter()
            .map(|t| t.id)
            .collect::<Vec<_>>();
        source.sort();
        target.sort();
        if source != target {
            return Ok(false);
        }
        for id in source {
            let a = std::fs::read(self.thread(&id)?.root.join("conversation.json"))
                .map_err(|e| e.to_string())?;
            let b = std::fs::read(other.thread(&id)?.root.join("conversation.json"))
                .map_err(|e| e.to_string())?;
            if a != b {
                return Ok(false);
            }
        }
        let a: Option<String> = read_or_default(&self.library_root.join("active-thread.json"))?;
        let b: Option<String> = read_or_default(&other.library_root.join("active-thread.json"))?;
        Ok(a == b)
    }
    /// The application's song-conversation library, in the configuration directory.
    ///
    /// Every workshop window opens this one library, whichever document is open behind it, so
    /// the sidebar lists every earlier conversation.
    pub fn library() -> Self {
        Self::new(crate::config_dir())
    }
    /// Use a host-resolved conversation directory, never a model-provided path.
    pub fn new(root: PathBuf) -> Self {
        let root = root.join("workshop");
        Self {
            library_root: root.clone(),
            root,
            thread_id: "default".into(),
        }
    }
    /// Open an exact thread without interpreting its ID as a filesystem path.
    pub fn thread(&self, id: &str) -> Result<Self, String> {
        if id != "default"
            && std::fs::symlink_metadata(self.library_root.join("threads"))
                .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err("Song conversations may not be symbolic links".into());
        }
        if id != "default"
            && (!id.starts_with("song-")
                || id.len() > 96
                || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        {
            return Err("Invalid song conversation identity".into());
        }
        let root = if id == "default" {
            self.library_root.clone()
        } else {
            self.library_root.join("threads").join(id)
        };
        if std::fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err("Song conversations may not be symbolic links".into());
        }
        Ok(Self {
            root,
            library_root: self.library_root.clone(),
            thread_id: id.into(),
        })
    }
    /// Restore the last active thread while retaining the original history in place.
    pub fn active_thread(&self) -> Result<Self, String> {
        let id: Option<String> = read_or_default(&self.library_root.join("active-thread.json"))?;
        let store = self.thread(id.as_deref().unwrap_or("default"))?;
        if store.thread_id != "default" && !store.root.join("conversation.json").is_file() {
            return Err("The active song conversation is missing".into());
        }
        Ok(store)
    }
    /// Remember a successfully opened thread.
    pub fn set_active_thread(&self) -> Result<(), String> {
        write(
            &self.library_root.join("active-thread.json"),
            &self.thread_id,
        )
    }
    /// Allocate an independent empty conversation without rewriting existing artifacts.
    pub fn create_thread(&self) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let id = format!(
            "song-{time:x}-{:x}-{:x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let store = self.thread(&id)?;
        std::fs::create_dir_all(self.library_root.join("threads")).map_err(|e| e.to_string())?;
        std::fs::create_dir(&store.root).map_err(|e| e.to_string())?;
        store.save(&Document::default())?;
        Ok(store)
    }
    /// List both ordinary and archived conversations, most recently written to first.
    pub fn threads(&self) -> Result<Vec<ThreadInfo>, String> {
        let mut ids = vec!["default".to_owned()];
        match std::fs::read_dir(self.library_root.join("threads")) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.map_err(|e| e.to_string())?;
                    if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                        ids.push(entry.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        let mut threads = Vec::new();
        let others = ids.len() > 1;
        for id in ids {
            let store = self.thread(&id)?;
            // The first conversation always exists in memory; once deleted, or never written,
            // it is not listed beside conversations that do exist.
            if id == "default" && others && !store.root.join("conversation.json").is_file() {
                continue;
            }
            let document = store.load()?;
            let updated = match store.activity() {
                Some(activity) => activity.at,
                None => store.saved_at(),
            };
            threads.push(ThreadInfo {
                id,
                title: document.sidebar_title(),
                archived: document.archived,
                updated,
            });
        }
        threads.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        Ok(threads)
    }
    /// Stable identity for cross-project choice evidence.
    pub fn identity(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }
    /// Artifact path allocated by the host.
    pub fn candidate_path(&self, id: u64) -> PathBuf {
        self.root.join(id.to_string())
    }
    /// Load the full conversation or start a new one.
    pub fn load(&self) -> Result<Document, String> {
        if self.thread_id != "default" && !self.root.join("conversation.json").is_file() {
            return Err("Song conversation is missing".into());
        }
        let mut document: Document = read_or_default(&self.root.join("conversation.json"))?;
        document.thread_id = self.thread_id.clone();
        for message in &mut document.messages {
            for path in &mut message.attachments {
                *path = crate::conversation_attachments::resolve(&self.root, path);
            }
            for reference in &mut message.references {
                reference.path =
                    crate::conversation_attachments::resolve(&self.root, &reference.path);
                if let Some(name) = reference.snapshot.take() {
                    match self.read_snapshot(&name) {
                        Ok(text) => reference.text = text,
                        Err(e) => log::warn!("song conversation reference {name} is missing: {e}"),
                    }
                }
            }
        }
        Ok(document)
    }
    /// Atomically save a conversation.
    pub fn save(&self, document: &Document) -> Result<(), String> {
        let mut document = document.clone();
        document.thread_id = self.thread_id.clone();
        for message in &mut document.messages {
            for path in &mut message.attachments {
                *path = crate::conversation_attachments::portable(&self.root, path);
            }
            for reference in &mut message.references {
                reference.path =
                    crate::conversation_attachments::portable(&self.root, &reference.path);
                if reference.text.len() > REFERENCE_INLINE_BYTES {
                    reference.snapshot = Some(self.write_snapshot(&reference.text)?);
                    reference.text.clear();
                }
            }
        }
        let activity = match self.activity() {
            Some(activity) if activity.messages == document.messages.len() => None,
            Some(_) => Some(unix_now()),
            // A history written before the sidecar existed is dated by its last save.
            None if self.root.join("conversation.json").is_file() => Some(self.saved_at()),
            None => Some(unix_now()),
        };
        write(&self.root.join("conversation.json"), &document)?;
        match activity {
            Some(at) => write(
                &self.root.join(ACTIVITY_FILE),
                &Activity {
                    messages: document.messages.len(),
                    at,
                },
            ),
            None => Ok(()),
        }
    }
    /// The transcript's recorded activity, or `None` for a history that predates it.
    fn activity(&self) -> Option<Activity> {
        read_or_default::<Option<Activity>>(&self.root.join(ACTIVITY_FILE))
            .ok()
            .flatten()
    }
    /// When the transcript file was last written, for histories without [`ACTIVITY_FILE`].
    fn saved_at(&self) -> u64 {
        std::fs::metadata(self.root.join("conversation.json"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |time| time.as_secs())
    }
    /// Keep a long decoded reference beside the transcript, named by its content, so that the
    /// transcript stays small enough to rewrite on every turn however many scores are attached.
    fn write_snapshot(&self, text: &str) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        let name = format!("{}.txt", hex::encode(Sha256::digest(text.as_bytes())));
        let directory = self.root.join(REFERENCE_DIR);
        let path = directory.join(&name);
        if path.is_file() {
            return Ok(name);
        }
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let mut staging = tempfile::NamedTempFile::new_in(&directory).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut staging, text.as_bytes()).map_err(|e| e.to_string())?;
        match staging.persist_noclobber(&path) {
            Ok(_) => Ok(name),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(name),
            Err(e) => Err(e.error.to_string()),
        }
    }
    /// Read a reference written by [`Store::write_snapshot`]; the stored name is never a path.
    fn read_snapshot(&self, name: &str) -> Result<String, String> {
        let valid = name
            .strip_suffix(".txt")
            .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()));
        if !valid {
            return Err("invalid reference name".into());
        }
        std::fs::read_to_string(self.root.join(REFERENCE_DIR).join(name)).map_err(|e| e.to_string())
    }
    /// Permanently remove one conversation: its transcript, attachments and generated songs.
    ///
    /// The conversation must not be open in any window, which its lease enforces; the workshop
    /// owner switches away first when it is the open one. Learned song preferences are a
    /// separate memory with their own reset, and are left as they are.
    pub fn delete_thread(&self, id: &str) -> Result<(), String> {
        let store = self.thread(id)?;
        if !store.root.exists() {
            return Ok(());
        }
        // Hold the lease only to prove nobody has it; Windows cannot remove an open file.
        drop(store.lease()?);
        if id != "default" {
            return std::fs::remove_dir_all(&store.root).map_err(|e| e.to_string());
        }
        // The first conversation lives at the library root, beside every other one.
        for entry in std::fs::read_dir(&store.root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if ["threads", "active-thread.json", "workshop.lock"]
                .iter()
                .any(|kept| name == *kept)
            {
                continue;
            }
            let path = entry.path();
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            }
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    /// Folder holding input project `id`'s copy; the document inside is [`INPUT_DOCUMENT`].
    pub fn input_path(&self, id: u64) -> PathBuf {
        self.root.join("inputs").join(id.to_string())
    }

    /// Saves this conversation's own copy of an attached project as input `id`, and outlines it.
    ///
    /// The project is opened in a session built from `options` and saved into the conversation
    /// with Save As, so its recordings come along and its SoundFonts stay on the shelf, exactly
    /// as any project's do. A missing asset does not refuse the attachment; it is named in the
    /// result, as opening the project names it.
    pub fn capture_input(
        &self,
        id: u64,
        message: usize,
        origin: &Path,
        options: crate::SessionOptions,
    ) -> Result<InputProject, String> {
        let mut session = crate::Session::new(options).map_err(|e| e.to_string())?;
        let missing = session
            .open(origin)
            .map_err(|e| format!("{}: {e}", origin.display()))?;
        let folder = self.input_path(id);
        if folder.exists() {
            std::fs::remove_dir_all(&folder).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let report = session
            .save_as(&folder.join("song.auris"))
            .map_err(|e| format!("{}: {e}", origin.display()))?;
        let mut missing: Vec<String> = missing.iter().map(|asset| asset.file_name()).collect();
        missing.extend(report.uncollected.iter().map(|path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            )
        }));
        let title = origin
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| session.project().name.clone());
        Ok(InputProject {
            id,
            title,
            origin: origin.to_path_buf(),
            message,
            outline: crate::source_material::outline(session.project()).to_string(),
            missing,
        })
    }

    /// Preserve explicitly attached files before passing them to the director.
    pub fn capture_attachments(&self, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
        crate::conversation_attachments::capture(&self.root, paths)
    }
    /// Return only references owned by this workshop; restored metadata cannot grant file access.
    pub fn owned_attachments(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        paths
            .iter()
            .filter(|path| crate::conversation_attachments::owns(&self.root, path))
            .cloned()
            .collect()
    }
}

/// Read local cross-project preference evidence.
pub fn load_preferences() -> Result<Preferences, String> {
    read_or_default(&crate::config_dir().join("song-preferences.json"))
}

/// Update preferences under a process-safe lock to avoid losing another window's choice.
pub fn update_preferences(update: impl FnOnce(&mut Preferences)) -> Result<Preferences, String> {
    try_update_preferences(|preferences| {
        update(preferences);
        Ok(())
    })
}

/// Fold `folded` — the oldest stored choices when the summary was requested — and `earlier`,
/// the summary they were folded into, into `summary`, moving the choices to
/// `song-preferences-archive.jsonl` rather than deleting them. Refused, with nothing changed,
/// when another window has edited those choices or that summary since, or the summary is empty
/// or too long.
pub fn digest_preferences(
    folded: &[Selection],
    earlier: &str,
    summary: &str,
) -> Result<Preferences, String> {
    digest_preferences_at(&crate::config_dir(), folded, earlier, summary)
}

fn digest_preferences_at(
    root: &Path,
    folded: &[Selection],
    earlier: &str,
    summary: &str,
) -> Result<Preferences, String> {
    let summary = summary.trim().to_owned();
    if summary.is_empty() || summary.chars().count() > digest_policy::PREFERENCE_SUMMARY_CHARS {
        return Err("The model returned an empty or oversized preference summary".into());
    }
    try_update_preferences_at(root, |preferences| {
        if folded.is_empty()
            || !preferences.selections.starts_with(folded)
            || preferences.digest != earlier
        {
            return Err("The preference history changed while it was being summarized".into());
        }
        let mut lines = Vec::new();
        for selection in folded {
            serde_json::to_writer(&mut lines, selection).map_err(|e| e.to_string())?;
            lines.push(b'\n');
        }
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join(PREFERENCE_ARCHIVE))
            .and_then(|mut file| file.write_all(&lines))
            .map_err(|e| e.to_string())?;
        preferences.selections.drain(..folded.len());
        preferences.digest = summary;
        preferences.digested += folded.len() as u64;
        preferences.digest_edited = false;
        Ok(())
    })
}

/// Replace the summary of earlier choices with the person's own wording, refused when it has
/// changed since `original` was read — another window, or the workshop summarizing again.
/// An empty `revised` removes the summary; the archived choices behind it stay until the
/// history is cleared.
pub fn revise_preference_digest(original: &str, revised: &str) -> Result<Preferences, String> {
    revise_preference_digest_at(&crate::config_dir(), original, revised)
}

fn revise_preference_digest_at(
    root: &Path,
    original: &str,
    revised: &str,
) -> Result<Preferences, String> {
    let revised = revised.trim().to_owned();
    if revised.chars().count() > digest_policy::PREFERENCE_SUMMARY_CHARS {
        return Err(format!(
            "Keep the summary within {} characters.",
            digest_policy::PREFERENCE_SUMMARY_CHARS
        ));
    }
    try_update_preferences_at(root, |preferences| {
        if preferences.digest != original {
            return Err("This summary changed. Refresh the history and try again.".to_owned());
        }
        if revised != preferences.digest {
            preferences.digest_edited = !revised.is_empty();
            if revised.is_empty() {
                preferences.digested = 0;
            }
            preferences.digest = revised;
        }
        Ok(())
    })
}

/// Forget every recorded choice: the recent ones, their summary and the archive behind it.
pub fn forget_preferences() -> Result<Preferences, String> {
    forget_preferences_at(&crate::config_dir())
}

fn forget_preferences_at(root: &Path) -> Result<Preferences, String> {
    try_update_preferences_at(root, |preferences| {
        match std::fs::remove_file(root.join(PREFERENCE_ARCHIVE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        preferences.selections.clear();
        preferences.digest.clear();
        preferences.digested = 0;
        preferences.digest_edited = false;
        Ok(())
    })
}

/// Every choice a summary has replaced, one JSON object per line, oldest first.
const PREFERENCE_ARCHIVE: &str = "song-preferences-archive.jsonl";

/// Decoded references longer than this are kept beside the transcript rather than inside it.
const REFERENCE_INLINE_BYTES: usize = 4 * 1024;

/// The folder, inside a conversation, holding its long decoded references.
const REFERENCE_DIR: &str = "references";
/// Sidecar holding [`Activity`], beside each `conversation.json`.
const ACTIVITY_FILE: &str = "activity.json";

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// Atomically correct or remove an existing preference without overwriting concurrent changes.
pub fn revise_preference(
    original: &Selection,
    correction: Option<(String, usize)>,
) -> Result<Preferences, String> {
    try_update_preferences(|preferences| preferences.revise_selection(original, correction))
}

fn try_update_preferences(
    update: impl FnOnce(&mut Preferences) -> Result<(), String>,
) -> Result<Preferences, String> {
    try_update_preferences_at(&crate::config_dir(), update)
}

fn try_update_preferences_at(
    root: &Path,
    update: impl FnOnce(&mut Preferences) -> Result<(), String>,
) -> Result<Preferences, String> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("song-preferences.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut preferences: Preferences = read_or_default(&root.join("song-preferences.json"))?;
    update(&mut preferences)?;
    write(&root.join("song-preferences.json"), &preferences)?;
    Ok(preferences)
}

/// Reads a file [`write`] publishes, or the default when there is none.
///
/// Through [`crate::settings::read_config_text`] rather than `std::fs::read`, because `write`
/// replaces the file by renaming over it, and on Windows that rename fails with `PermissionDenied`
/// for as long as any other thread has the file open. The shared lock keeps a read from overlapping
/// the rename; reading around it made a song workshop's routine preference reload refuse the
/// settings window's edit.
fn read_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match crate::settings::read_config_text(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        // Its own message names the 8 MiB ceiling, or the bytes that were not UTF-8.
        Err(e) => Err(e.to_string()),
        Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
    }
}

fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Workshop history is too large".into());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    crate::settings::write_config_bytes(path, &bytes).map_err(|e| e.to_string())
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if entry.file_name() == "workshop.lock" {
            continue;
        }
        if kind.is_symlink() {
            return Err("Workshop artifacts may not contain symbolic links".into());
        }
        let destination = target.join(entry.file_name());
        if kind.is_dir() {
            std::fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &destination)?;
        } else {
            std::fs::copy(entry.path(), destination).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(ids: &[u64], ready: bool) -> Round {
        Round {
            after_message: 0,
            candidates: ids
                .iter()
                .map(|id| Candidate {
                    id: *id,
                    parent: None,
                    direction: Direction {
                        title: "Song".into(),
                        description: "Piano".into(),
                        instructions: "Compose".into(),
                        protected_tracks: Vec::new(),
                        sources: vec![],
                        inputs: Vec::new(),
                    },
                    ready,
                    error: None,
                    issues: Vec::new(),
                    recoveries: 0,
                    tools: Default::default(),
                    feedback: None,
                    production: Default::default(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_direction_saved_with_a_field_no_longer_read_still_opens() {
        // Directions dispatched as demo rounds carried a phase; those rounds are gone.
        let direction: Direction = serde_json::from_value(serde_json::json!({
            "title": "Demo", "description": "", "instructions": "Compose",
            "phase": "score"
        }))
        .unwrap();
        assert_eq!(direction.instructions, "Compose");
        assert!(!serde_json::to_string(&direction).unwrap().contains("phase"));
    }

    #[test]
    fn a_candidate_is_labelled_by_its_round_and_its_place_in_it() {
        let document = Document {
            rounds: vec![
                round(&[1, 2], true),
                round(&[3], true),
                round(&[7, 5], true),
            ],
            ..Default::default()
        };
        let labels: Vec<_> = [1, 2, 3, 7, 5]
            .into_iter()
            .map(|id| document.candidate_label(id).unwrap())
            .collect();
        assert_eq!(labels, ["1A", "1B", "2A", "3A", "3B"]);
        assert_eq!(document.candidate_label(4), None);
        assert_eq!(candidate_label(0, 25), "1Z");
        assert_eq!(candidate_label(9, 26), "10AA");
    }

    #[test]
    fn continuation_uses_the_latest_single_finished_song_without_selection() {
        let document = Document {
            rounds: vec![round(&[1, 2], true), round(&[3], true)],
            ..Default::default()
        };
        assert_eq!(document.continuation_candidate().map(|c| c.id), Some(3));
    }

    #[test]
    fn continuation_keeps_the_last_song_after_an_unsuccessful_revision() {
        let document = Document {
            rounds: vec![round(&[1], true), round(&[2], false)],
            ..Default::default()
        };
        assert_eq!(document.continuation_candidate().map(|c| c.id), Some(1));
    }

    #[test]
    fn continuation_does_not_choose_between_alternatives_even_when_one_failed() {
        let mut comparison = round(&[2, 3], true);
        comparison.candidates[1].ready = false;
        let document = Document {
            rounds: vec![round(&[1], true), comparison],
            ..Default::default()
        };
        assert!(document.continuation_candidate().is_none());
    }

    #[test]
    fn explicit_selection_takes_precedence_over_an_implicit_baseline() {
        let document = Document {
            rounds: vec![round(&[1, 2], true), round(&[3], true)],
            selected: Some(2),
            ..Default::default()
        };
        assert_eq!(document.continuation_candidate().map(|c| c.id), Some(2));
    }

    #[test]
    fn unfinished_songs_cannot_be_used_as_a_continuation_baseline() {
        let document = Document {
            rounds: vec![round(&[1], false)],
            ..Default::default()
        };
        assert!(document.continuation_candidate().is_none());
        assert!(Document::default().continuation_candidate().is_none());
    }

    #[test]
    fn song_threads_preserve_legacy_history_isolate_artifacts_and_follow_save_as() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().join("source"));
        let mut legacy = Document {
            draft: "Original draft".into(),
            ..Default::default()
        };
        legacy.rename("Original conversation").unwrap();
        store.save(&legacy).unwrap();
        std::fs::create_dir_all(store.candidate_path(1)).unwrap();
        std::fs::write(store.candidate_path(1).join("marker"), "original audio").unwrap();
        let other = store.create_thread().unwrap();
        let mut second = other.load().unwrap();
        second.draft = "Independent draft".into();
        second.rename("Second conversation").unwrap();
        second.archived = true;
        other.save(&second).unwrap();
        std::fs::create_dir_all(other.candidate_path(1)).unwrap();
        std::fs::write(other.candidate_path(1).join("marker"), "other audio").unwrap();
        other.set_active_thread().unwrap();
        assert_eq!(
            store.active_thread().unwrap().load().unwrap().draft,
            "Independent draft"
        );
        assert_eq!(store.load().unwrap().draft, "Original draft");
        assert_eq!(store.threads().unwrap().len(), 2);
        assert!(
            store
                .threads()
                .unwrap()
                .iter()
                .any(|t| t.title == "Second conversation" && t.archived)
        );
        for id in [
            "../escape",
            "song-../../escape",
            "C:\\elsewhere",
            "song-/escape",
        ] {
            assert!(store.thread(id).is_err());
        }
        assert!(store.thread("song-missing").unwrap().load().is_err());
        let destination = Store::new(directory.path().join("copy"));
        store.copy_to(&destination).unwrap();
        let restored = destination.active_thread().unwrap();
        assert_eq!(restored.load().unwrap().title, "Second conversation");
        assert_eq!(
            std::fs::read_to_string(restored.candidate_path(1).join("marker")).unwrap(),
            "other audio"
        );
        assert_eq!(
            std::fs::read_to_string(destination.candidate_path(1).join("marker")).unwrap(),
            "original audio"
        );
    }
    #[test]
    fn feedback_is_validated_replaced_and_restored_with_its_exact_candidate() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().into());
        let candidate: Candidate = serde_json::from_value(serde_json::json!({
            "id": 4, "parent": null, "direction": {"title":"Song", "description":"Piano", "instructions":"Compose"},
            "ready": true, "error": null
        })).unwrap();
        assert!(candidate.feedback.is_none());
        let mut document = Document {
            rounds: vec![Round {
                after_message: 0,
                candidates: vec![candidate],
            }],
            ..Default::default()
        };
        assert!(
            document
                .record_feedback(
                    4,
                    Feedback {
                        rating: 0,
                        comment: String::new()
                    }
                )
                .is_err()
        );
        assert!(
            document
                .record_feedback(
                    4,
                    Feedback {
                        rating: 6,
                        comment: String::new()
                    }
                )
                .is_err()
        );
        assert!(
            document
                .record_feedback(
                    4,
                    Feedback {
                        rating: 3,
                        comment: "感".repeat(2001)
                    }
                )
                .is_err()
        );
        assert!(
            document
                .record_feedback(
                    9,
                    Feedback {
                        rating: 3,
                        comment: String::new()
                    }
                )
                .is_err()
        );
        document
            .record_feedback(
                4,
                Feedback {
                    rating: 2,
                    comment: "Too busy".into(),
                },
            )
            .unwrap();
        let revised = Feedback {
            rating: 5,
            comment: "柔らかな音色が好き\n後半は静かに".into(),
        };
        document.record_feedback(4, revised.clone()).unwrap();
        store.save(&document).unwrap();
        assert_eq!(
            store.load().unwrap().rounds[0].candidates[0].feedback,
            Some(revised)
        );
        document.rounds[0].candidates[0].ready = false;
        assert!(
            document
                .record_feedback(
                    4,
                    Feedback {
                        rating: 3,
                        comment: String::new()
                    }
                )
                .is_err()
        );
    }
    #[test]
    fn interrupted_calls_remain_distinct_from_tool_failures_after_reload() {
        let mut usage = ToolUsage {
            total: 5,
            succeeded: 2,
            failed: 1,
            interrupted: 0,
            elapsed_us: 4_000_000,
        };
        assert_eq!(usage.running(), 2);
        usage.interrupt();
        usage.interrupt();
        let saved = serde_json::to_string(&usage).unwrap();
        let restored: ToolUsage = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            restored,
            ToolUsage {
                total: 5,
                succeeded: 2,
                failed: 1,
                interrupted: 2,
                elapsed_us: 4_000_000,
            }
        );
        assert_eq!(restored.running(), 0);
    }

    #[test]
    fn older_candidates_open_without_tool_usage() {
        let candidate: Candidate = serde_json::from_value(serde_json::json!({
            "id": 1, "parent": null, "direction": {"title":"Song", "description":"Piano", "instructions":"Compose"},
            "ready": false, "error": null
        })).unwrap();
        assert!(candidate.tools.is_empty());
        let previous: Production = serde_json::from_value(serde_json::json!({
            "seconds": 45.0, "input_tokens": 3000, "output_tokens": 500
        }))
        .unwrap();
        assert_eq!(previous.seconds, 45.0);
        assert_eq!(previous.timing, ProductionTiming::default());
    }
    #[test]
    fn attached_files_follow_the_workshop_without_trusting_external_history_paths() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("lyrics.txt");
        std::fs::write(&source, "夜の雨").unwrap();
        let store = Store::new(folder.path().join("first"));
        let attachments = store
            .capture_attachments(std::slice::from_ref(&source))
            .unwrap();
        let mut document = Document::default();
        document.messages.push(Message {
            choices: None,
            user: true,
            text: "Use these lyrics".into(),
            references: vec![Reference {
                path: attachments[0].clone(),
                text: "夜の雨".into(),
                snapshot: None,
            }],
            attachments,
        });
        store.save(&document).unwrap();
        let destination = Store::new(folder.path().join("second"));
        store.copy_to(&destination).unwrap();
        let restored = destination.load().unwrap();
        let files = destination.owned_attachments(&restored.messages[0].attachments);
        assert_eq!(files.len(), 1);
        assert_eq!(restored.messages[0].references[0].path, files[0]);
        assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "夜の雨");
        assert!(destination.owned_attachments(&[source]).is_empty());
        let legacy: Message =
            serde_json::from_str(r#"{"user":true,"text":"Older message"}"#).unwrap();
        assert!(legacy.attachments.is_empty());
    }
    fn selection(round: u64, candidate: u64) -> Selection {
        Selection {
            conversation: "test".into(),
            round,
            candidate,
            context: "A calm theme".into(),
            alternatives: vec![Direction {
                title: "Piano".into(),
                description: "Sparse".into(),
                instructions: "Private production instructions".into(),
                protected_tracks: vec![],
                sources: vec![],
                inputs: Vec::new(),
            }],
            chosen: 0,
        }
    }
    #[test]
    fn corrections_change_retrieved_evidence_and_preserve_provenance() {
        let mut original = selection(1, 1);
        let mut alternative = original.alternatives[0].clone();
        alternative.title = "Strings".into();
        original.alternatives.push(alternative);
        let mut preferences = Preferences::default();
        preferences.record(original.clone());
        preferences.record(selection(2, 2));
        preferences
            .revise_selection(&original, Some(("A warm theme\nWith strings".into(), 1)))
            .unwrap();
        let corrected = &preferences.selections[1];
        assert_eq!(corrected.conversation, original.conversation);
        assert_eq!(corrected.candidate, original.candidate);
        assert_eq!(corrected.round, original.round);
        assert_eq!(corrected.alternatives, original.alternatives);
        let evidence: serde_json::Value = serde_json::from_str(&preferences.context()).unwrap();
        assert_eq!(evidence["recent_choices"][0]["chosen"], 1);
        assert_eq!(
            evidence["recent_choices"][0]["context"],
            "A warm theme\nWith strings"
        );
        assert_eq!(preferences.selections[0], selection(2, 2));
    }

    #[test]
    fn correcting_older_history_brings_it_into_the_next_retrieval() {
        let original = selection(1, 1);
        let mut preferences = Preferences::default();
        for id in 1..=12 {
            preferences.record(selection(id, id));
        }
        preferences
            .revise_selection(&original, Some(("Corrected older request".into(), 0)))
            .unwrap();
        let evidence: serde_json::Value = serde_json::from_str(&preferences.context()).unwrap();
        assert_eq!(
            evidence["recent_choices"][0]["context"],
            "Corrected older request"
        );
        assert_eq!(preferences.selections.len(), 12);
    }

    #[test]
    fn stale_corrections_cannot_restore_reset_or_replaced_choices() {
        let original = selection(1, 1);
        let mut preferences = Preferences::default();
        preferences.record(original.clone());
        preferences.record(selection(1, 2));
        assert!(preferences.revise_selection(&original, None).is_err());
        assert_eq!(preferences.selections[0].candidate, 2);
        preferences.selections.clear();
        assert!(
            preferences
                .revise_selection(&original, Some(("Stale".into(), 0)))
                .is_err()
        );
        assert!(preferences.selections.is_empty());
    }

    #[test]
    fn invalid_correction_preserves_history_and_disabled_history_remains_editable() {
        let original = selection(1, 1);
        let mut preferences = Preferences::default();
        preferences.record(original.clone());
        for correction in [(" ".into(), 0), ("Valid".into(), 99)] {
            assert!(
                preferences
                    .revise_selection(&original, Some(correction))
                    .is_err()
            );
            assert_eq!(preferences.selections[0], original);
        }
        preferences.enabled = false;
        preferences.revise_selection(&original, None).unwrap();
        assert!(preferences.selections.is_empty());
        assert!(!preferences.enabled);
    }
    #[test]
    fn reselecting_replaces_one_vote_but_same_titles_in_new_round_count() {
        let mut preferences = Preferences::default();
        preferences.record(selection(1, 1));
        preferences.record(selection(1, 2));
        preferences.record(selection(4, 4));
        assert_eq!(
            preferences
                .selections
                .iter()
                .map(|s| s.candidate)
                .collect::<Vec<_>>(),
            [2, 4]
        );
        assert!(
            !preferences
                .context()
                .contains("Private production instructions")
        );
    }
    #[test]
    fn save_as_copies_relative_artifacts_and_leaves_source_usable() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let original = Store::new(source.path().into());
        original
            .save(&Document {
                selected: Some(3),
                ..Default::default()
            })
            .unwrap();
        std::fs::create_dir_all(original.candidate_path(3)).unwrap();
        std::fs::write(original.candidate_path(3).join("asset.wav"), b"retained").unwrap();
        let target = Store::new(destination.path().into());
        original.copy_to(&target).unwrap();
        assert_eq!(target.load().unwrap().selected, Some(3));
        assert_eq!(
            std::fs::read(target.candidate_path(3).join("asset.wav")).unwrap(),
            b"retained"
        );
        assert!(original.candidate_path(3).join("asset.wav").exists());
    }
    #[test]
    fn unreadable_history_is_not_replaced_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        std::fs::create_dir_all(&store.root).unwrap();
        let path = store.root.join("conversation.json");
        std::fs::write(&path, b"broken").unwrap();
        assert!(store.load().is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }
    #[test]
    fn transcript_and_parent_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        let mut document = Document::default();
        document.messages.push(Message {
            choices: None,
            references: vec![],
            attachments: Vec::new(),
            user: true,
            text: "歌詞\n二行目".into(),
        });
        document.selected = Some(7);
        store.save(&document).unwrap();
        let restored = store.load().unwrap();
        assert_eq!(restored.messages[0].text, "歌詞\n二行目");
        assert_eq!(restored.selected, Some(7));
    }
    #[test]
    fn long_references_live_beside_the_transcript_and_read_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().into());
        let score = "C4 0 480 100\n".repeat(200_000);
        let mut document = Document::default();
        for _ in 0..3 {
            let mut message = chat(true, "Use this melody");
            message.references.push(Reference {
                path: "melody.mid".into(),
                text: score.clone(),
                snapshot: None,
            });
            message.references.push(Reference {
                path: "short.txt".into(),
                text: "Am F C G".into(),
                snapshot: None,
            });
            document.messages.push(message);
        }
        // Three copies of a 2.6 MB score would pass the 8 MiB transcript limit if inlined.
        store.save(&document).unwrap();
        let transcript = std::fs::metadata(dir.path().join("workshop/conversation.json")).unwrap();
        assert!(transcript.len() < 4096, "{} bytes", transcript.len());
        let files = std::fs::read_dir(dir.path().join("workshop").join(REFERENCE_DIR))
            .unwrap()
            .count();
        assert_eq!(files, 1, "identical scores are stored once");
        let restored = store.load().unwrap();
        for message in &restored.messages {
            assert_eq!(message.references[0].text, score);
            assert_eq!(message.references[0].snapshot, None);
            assert_eq!(message.references[1].text, "Am F C G");
        }
        // A saved snapshot name is never trusted as a path.
        let raw = std::fs::read_to_string(dir.path().join("workshop/conversation.json")).unwrap();
        let mut forged: serde_json::Value = serde_json::from_str(&raw).unwrap();
        forged["messages"][0]["references"][0]["snapshot"] = "../conversation.json".into();
        std::fs::write(
            dir.path().join("workshop/conversation.json"),
            forged.to_string(),
        )
        .unwrap();
        let reopened = store.load().unwrap();
        assert!(reopened.messages[0].references[0].text.is_empty());
    }

    #[test]
    fn deleting_a_conversation_removes_its_songs_and_leaves_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let library = Store::new(dir.path().into());
        let mut first = Document::default();
        first.messages.push(chat(true, "First song"));
        library.save(&first).unwrap();
        std::fs::create_dir_all(library.candidate_path(1)).unwrap();
        std::fs::write(library.candidate_path(1).join("song.auris"), "first").unwrap();
        let second = library.create_thread().unwrap();
        let mut document = Document::default();
        document.messages.push(chat(true, "Second song"));
        second.save(&document).unwrap();
        std::fs::create_dir_all(second.candidate_path(1)).unwrap();
        let third = library.create_thread().unwrap();
        third.set_active_thread().unwrap();
        let held = third.lease().unwrap();
        assert!(
            library.delete_thread(&third.thread_id).is_err(),
            "an open one is refused"
        );
        drop(held);

        library.delete_thread(&second.thread_id).unwrap();
        assert!(!second.root.exists());
        let ids: Vec<_> = library
            .threads()
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"default".to_owned()));

        // The first conversation shares the library root with every other one.
        library.delete_thread("default").unwrap();
        assert!(!library.candidate_path(1).exists());
        assert!(!dir.path().join("workshop/conversation.json").exists());
        let threads = library.threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].id, third.thread_id);
        assert_eq!(library.active_thread().unwrap().thread_id, third.thread_id);
    }
    #[test]
    fn conversations_are_listed_by_their_last_message_not_their_last_save() {
        let dir = tempfile::tempdir().unwrap();
        let library = Store::new(dir.path().into());
        let mut first = Document::default();
        first.messages.push(chat(true, "First song"));
        library.save(&first).unwrap();
        let second = library.create_thread().unwrap();
        let mut document = Document::default();
        document.messages.push(chat(true, "Second song"));
        second.save(&document).unwrap();
        // Date the two exchanges apart, the first one earlier.
        let date = |store: &Store, messages, at| {
            write(&store.root.join(ACTIVITY_FILE), &Activity { messages, at }).unwrap();
        };
        date(&library, 1, 100);
        date(&second, 1, 200);
        let order = || -> Vec<(String, u64)> {
            library
                .threads()
                .unwrap()
                .into_iter()
                .map(|t| (t.id, t.updated))
                .collect()
        };
        assert_eq!(order()[0], (second.thread_id.clone(), 200));

        // Opening, leaving or renaming the first one saves it without moving it up.
        first.title = "Renamed".into();
        first.draft = "half a thought".into();
        library.save(&first).unwrap();
        assert_eq!(order()[0], (second.thread_id.clone(), 200));
        assert_eq!(order()[1], ("default".to_owned(), 100));

        // Sending in it does.
        first.messages.push(chat(true, "Another verse"));
        library.save(&first).unwrap();
        let listed = order();
        assert_eq!(listed[0].0, "default");
        assert!(listed[0].1 > 200);
    }

    #[test]
    fn a_history_without_recorded_activity_keeps_its_last_save_time() {
        let dir = tempfile::tempdir().unwrap();
        let library = Store::new(dir.path().into());
        let mut document = Document::default();
        document.messages.push(chat(true, "Old song"));
        library.save(&document).unwrap();
        std::fs::remove_file(library.root.join(ACTIVITY_FILE)).unwrap();
        let saved = library.saved_at();
        assert_eq!(library.threads().unwrap()[0].updated, saved);
        library.save(&document).unwrap();
        assert_eq!(library.activity().unwrap().at, saved);
    }
    fn chat(user: bool, text: &str) -> Message {
        Message {
            choices: None,
            attachments: Vec::new(),
            user,
            text: text.into(),
            references: vec![],
        }
    }

    #[test]
    fn a_long_conversation_is_summarized_for_models_but_kept_for_reading() {
        use digest_policy::*;
        let mut document = Document::default();
        for index in 0..CONVERSATION_MESSAGES {
            document.messages.push(chat(index % 2 == 0, "short"));
        }
        assert_eq!(document.digest_due(), None);
        document.messages.push(chat(true, "one more"));
        let to = document.digest_due().unwrap();
        assert_eq!(to, CONVERSATION_MESSAGES + 1 - CONVERSATION_KEEP);
        assert!(document.apply_digest(0, to, " ").is_err());
        assert!(
            document
                .apply_digest(0, to, &"x".repeat(CONVERSATION_SUMMARY_CHARS + 1))
                .is_err()
        );
        assert!(document.apply_digest(3, to, "stale").is_err());
        document
            .apply_digest(0, to, "Wants a bright pop song in A minor.")
            .unwrap();
        assert_eq!(document.messages.len(), CONVERSATION_MESSAGES + 1);
        assert_eq!(document.model_messages().len(), CONVERSATION_KEEP);
        assert_eq!(
            document.model_messages()[CONVERSATION_KEEP - 1].text,
            "one more"
        );
        assert_eq!(document.digest_due(), None);
        assert!(document.apply_digest(0, to + 1, "late").is_err());
        assert_eq!(document.digest, "Wants a bright pop song in A minor.");
    }

    #[test]
    fn long_messages_start_a_summary_before_the_message_count_does() {
        let mut document = Document::default();
        for _ in 0..digest_policy::CONVERSATION_KEEP {
            document.messages.push(chat(true, "short"));
        }
        assert_eq!(document.digest_due(), None);
        let mut long = chat(true, "lyrics");
        long.references.push(Reference {
            path: "song.mid".into(),
            text: "n".repeat(digest_policy::CONVERSATION_CHARS),
            snapshot: None,
        });
        document.messages.push(long);
        assert_eq!(document.digest_due(), Some(1));
    }

    #[test]
    fn an_update_succeeds_while_another_thread_reads_the_preferences() {
        // On Windows the update's rename fails for as long as a reader has the file open, which
        // a reader going around the shared lock did on most attempts. Elsewhere this is a plain
        // check that concurrent reads and writes neither fail nor tear the file.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        try_update_preferences_at(&root, |_| Ok(())).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let (root, stop) = (root.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut reads = 0;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    read_or_default::<Preferences>(&root.join("song-preferences.json")).unwrap();
                    reads += 1;
                }
                reads
            })
        };
        let written = (0..200).map(|id| {
            try_update_preferences_at(&root, |p| {
                p.record(selection(id, id));
                Ok(())
            })
        });
        let failures: Vec<_> = written.filter_map(Result::err).collect();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0, "the reader ran");
        assert!(
            failures.is_empty(),
            "{} updates failed: {:?}",
            failures.len(),
            failures.first()
        );
    }

    #[test]
    fn older_choices_move_to_the_archive_behind_a_summary() {
        use digest_policy::*;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for id in 1..PREFERENCE_CHOICES as u64 {
            try_update_preferences_at(root, |p| {
                p.record(selection(id, id));
                Ok(())
            })
            .unwrap();
        }
        let preferences: Preferences =
            read_or_default(&root.join("song-preferences.json")).unwrap();
        assert!(preferences.digest_due().is_none());
        let preferences = try_update_preferences_at(root, |p| {
            p.record(selection(99, 99));
            Ok(())
        })
        .unwrap();
        let folded = preferences.digest_due().unwrap().to_vec();
        assert_eq!(folded.len(), PREFERENCE_CHOICES - PREFERENCE_KEEP);
        assert!(digest_preferences_at(root, &folded, "", "").is_err());
        assert!(digest_preferences_at(root, &folded[1..], "", "Prefers warm keys").is_err());
        let preferences = digest_preferences_at(root, &folded, "", "Prefers warm keys").unwrap();
        assert_eq!(preferences.selections.len(), PREFERENCE_KEEP);
        assert_eq!(preferences.selections.last().unwrap().candidate, 99);
        assert_eq!(preferences.digested, folded.len() as u64);
        let archive = std::fs::read_to_string(root.join(PREFERENCE_ARCHIVE)).unwrap();
        let archived: Vec<Selection> = archive
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(archived, folded);
        let evidence: serde_json::Value = serde_json::from_str(&preferences.context()).unwrap();
        assert_eq!(
            evidence["recent_choices"].as_array().unwrap().len(),
            PREFERENCE_KEEP
        );
        assert_eq!(
            evidence["older_choices_summary"]["summary"],
            "Prefers warm keys"
        );
        assert_eq!(
            evidence["older_choices_summary"]["choices"],
            folded.len() as u64
        );
        // The folded choices are archived, so the same summary cannot be applied twice.
        assert!(digest_preferences_at(root, &folded, "Prefers warm keys", "Stale").is_err());
        let preferences = forget_preferences_at(root).unwrap();
        assert!(preferences.selections.is_empty() && preferences.digest.is_empty());
        assert_eq!(preferences.digested, 0);
        assert!(!root.join(PREFERENCE_ARCHIVE).exists());
    }

    #[test]
    fn the_person_can_rewrite_or_remove_the_summary() {
        use digest_policy::*;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for id in 0..PREFERENCE_CHOICES as u64 {
            try_update_preferences_at(root, |p| {
                p.record(selection(id, id));
                Ok(())
            })
            .unwrap();
        }
        let preferences: Preferences =
            read_or_default(&root.join("song-preferences.json")).unwrap();
        let folded = preferences.digest_due().unwrap().to_vec();
        digest_preferences_at(root, &folded, "", "Prefers warm keys").unwrap();
        // A stale original or an oversized summary changes nothing.
        assert!(revise_preference_digest_at(root, "Something else", "Bright").is_err());
        let long = "x".repeat(PREFERENCE_SUMMARY_CHARS + 1);
        assert!(revise_preference_digest_at(root, "Prefers warm keys", &long).is_err());
        let preferences =
            revise_preference_digest_at(root, "Prefers warm keys", "  Loves minor keys.\n")
                .unwrap();
        assert_eq!(preferences.digest, "Loves minor keys.");
        assert!(preferences.digest_edited);
        assert_eq!(preferences.digested, folded.len() as u64);
        let evidence: serde_json::Value = serde_json::from_str(&preferences.context()).unwrap();
        assert_eq!(
            evidence["older_choices_summary"]["source"],
            "summary of recorded choices, corrected by the user"
        );
        // A summary started before the edit cannot overwrite it.
        try_update_preferences_at(root, |p| {
            for id in 100..(100 + PREFERENCE_CHOICES as u64) {
                p.record(selection(id, id));
            }
            Ok(())
        })
        .unwrap();
        let preferences: Preferences =
            read_or_default(&root.join("song-preferences.json")).unwrap();
        let folded = preferences.digest_due().unwrap().to_vec();
        assert!(digest_preferences_at(root, &folded, "Prefers warm keys", "Stale").is_err());
        let preferences =
            digest_preferences_at(root, &folded, "Loves minor keys.", "Minor keys, slow").unwrap();
        assert!(!preferences.digest_edited);
        // Emptying it removes the summary but leaves the archive for a reset to clear.
        let preferences = revise_preference_digest_at(root, "Minor keys, slow", "  ").unwrap();
        assert!(preferences.digest.is_empty() && !preferences.digest_edited);
        assert_eq!(preferences.digested, 0);
        assert!(root.join(PREFERENCE_ARCHIVE).exists());
        assert!(serde_json::from_str::<serde_json::Value>(&preferences.context()).unwrap()
            ["older_choices_summary"]
            .is_null());
    }

    #[test]
    fn disabled_memory_does_not_record_or_disclose_choices() {
        let mut preferences = Preferences {
            enabled: false,
            ..Default::default()
        };
        preferences.record(selection(1, 1));
        assert!(preferences.selections.is_empty());
        assert!(preferences.context().is_empty());
    }
}
