//! Project-local history for the touch agent panel.

use std::{path::PathBuf, sync::mpsc};

use auris_agent::HistorySnapshot;
use auris_session::{
    choices::ChoiceCard,
    conversations::{
        Conversation, ConversationContent, ConversationInfo, ConversationMessage, ConversationStore,
    },
};

use crate::editor::Editor;

pub(super) enum Location {
    Project(PathBuf),
    Recovery { workspace: PathBuf, root: PathBuf },
}

impl Location {
    pub(super) fn for_editor(
        editor: &Editor,
        private_dir: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        let folder = editor
            .session()
            .project_folder()
            .ok_or("No project folder is available")?;
        if editor.needs_save_as() {
            let root = private_dir.ok_or("Private project storage is unavailable")?;
            Ok(Self::Recovery {
                workspace: folder.to_owned(),
                root: root.join("AgentRecovery"),
            })
        } else {
            Ok(Self::Project(folder.to_owned()))
        }
    }

    pub(super) fn store(self) -> Result<ConversationStore, String> {
        match self {
            Self::Project(folder) => Ok(ConversationStore::for_project(&folder)),
            Self::Recovery { workspace, root } => {
                ConversationStore::for_unsaved_document_in(&workspace, &root)
            }
        }
    }
}

pub(super) enum Operation {
    Initialize(Location),
    New,
    Open(String),
    Rename(String),
    Archive(bool),
    Delete,
    Begin(Submission),
    ToggleChoice { message: u64, option: usize },
    Save,
}

pub(super) enum Submission {
    Prompt(String),
    Choice { message: u64, option: Option<usize> },
}

pub(super) struct Prepared {
    pub(super) prompt: String,
    pub(super) choice_question: Option<String>,
    pub(super) memory: HistorySnapshot,
}

pub(super) enum HistoryUpdate {
    Send(Box<Prepared>),
    ShowLatest,
    KeepScroll,
}

struct Reply {
    store: ConversationStore,
    active: Conversation,
    rows: Vec<ConversationInfo>,
    update: HistoryUpdate,
}

#[derive(Default)]
pub(super) struct History {
    store: Option<ConversationStore>,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    pub(super) active: Option<Conversation>,
    pub(super) rows: Vec<ConversationInfo>,
    pub(super) dirty: bool,
    pub(super) browser: bool,
    pub(super) archived: bool,
    pub(super) confirm_delete: bool,
    pub(super) confirm_reload: bool,
    pub(super) search: String,
    pub(super) draft: Option<String>,
}

impl History {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn choice_open(&self, conversation: &str, message: u64) -> bool {
        self.active.as_ref().is_some_and(|active| {
            active.info.id == conversation
                && !active.info.archived
                && open_choice_index(active, message).is_some()
        })
    }

    pub(super) fn request(&mut self, operation: Operation) -> Result<(), String> {
        if self.pending() {
            return Err("A conversation operation is already in progress".into());
        }
        let store = self.store.clone();
        let active = self.active.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("auris-mobile-conversations".into())
            .spawn(move || {
                let _ = sender.send(run(store, active, operation));
            })
            .map_err(|error| error.to_string())?;
        self.pending = Some(receiver);
        Ok(())
    }

    pub(super) fn poll(&mut self) -> Option<Result<HistoryUpdate, String>> {
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("Conversation storage stopped".into()),
        };
        self.pending = None;
        Some(result.map(|reply| {
            if self.active.as_ref().map(|active| &active.info.id) != Some(&reply.active.info.id) {
                self.draft = None;
            }
            self.store = Some(reply.store);
            self.active = Some(reply.active);
            self.rows = reply.rows;
            self.dirty = false;
            reply.update
        }))
    }

    pub(super) fn push(&mut self, content: ConversationContent, model: String) {
        if let Some(active) = &mut self.active {
            append(active, content, model);
            self.dirty = true;
        }
    }
}

fn open_choice_index(active: &Conversation, message: u64) -> Option<usize> {
    let messages = &active.transcript.messages;
    for (index, entry) in messages.iter().enumerate().rev() {
        match &entry.content {
            ConversationContent::User { .. } => return None,
            ConversationContent::Choices {
                answered: false, ..
            } if entry.id == message => {
                return Some(index);
            }
            _ => {}
        }
    }
    None
}

fn open_choice(
    active: &mut Conversation,
    message: u64,
) -> Result<(&ChoiceCard, &mut Vec<usize>, &mut bool), String> {
    let index = open_choice_index(active, message).ok_or("That choice is closed")?;
    let ConversationContent::Choices {
        card,
        picked,
        answered,
    } = &mut active.transcript.messages[index].content
    else {
        return Err("That choice is closed".into());
    };
    Ok((card, picked, answered))
}

fn resolve_submission(
    active: &mut Conversation,
    submission: Submission,
) -> Result<(String, Option<String>), String> {
    match submission {
        Submission::Prompt(text) => {
            active.transcript.draft.clear();
            Ok((text, None))
        }
        Submission::Choice { message, option } => {
            let (card, picked, answered) = open_choice(active, message)?;
            let next = match option {
                Some(index) if !card.multiple => vec![index],
                None if card.multiple => picked.clone(),
                _ => return Err("That choice requires a different selection method".into()),
            };
            let text = card.answer(&next).ok_or("Choose a valid answer first")?;
            *picked = next;
            *answered = true;
            Ok((text, Some(card.question.clone())))
        }
    }
}

fn append(active: &mut Conversation, content: ConversationContent, model: String) {
    let messages = &mut active.transcript.messages;
    let id = messages
        .iter()
        .map(|message| message.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    messages.push(ConversationMessage { id, model, content });
}

fn most_recent(store: &ConversationStore) -> Result<Conversation, String> {
    match store.list()?.into_iter().find(|row| !row.archived) {
        Some(row) => store.load(&row.id),
        None => store.create(),
    }
}

fn run(
    store: Option<ConversationStore>,
    active: Option<Conversation>,
    operation: Operation,
) -> Result<Reply, String> {
    let mut update = HistoryUpdate::ShowLatest;
    let (store, active) = if let Operation::Initialize(location) = operation {
        let legacy = match &location {
            Location::Project(folder) => Some(folder.join(".auris-conversation.json")),
            Location::Recovery { .. } => None,
        };
        let store = location.store()?;
        if let Some(legacy) = legacy {
            store.migrate_legacy(&legacy)?;
        }
        let active = most_recent(&store)?;
        (store, active)
    } else {
        let store = store.ok_or("Open the project's conversations first")?;
        let mut active = active.ok_or("Choose a conversation first")?;
        let id = active.info.id.clone();
        let active = match operation {
            Operation::Initialize(_) => unreachable!(),
            Operation::New => store.create()?,
            Operation::Open(id) => store.load(&id)?,
            Operation::Rename(title) => {
                store.rename(&id, &title)?;
                store.load(&id)?
            }
            Operation::Archive(archived) => {
                store.archive(&id, archived)?;
                store.load(&id)?
            }
            Operation::Delete => {
                auris_agent::clear_history_background(store.memory_path(&id)?)
                    .recv()
                    .map_err(|error| error.to_string())??;
                store.delete(&id)?;
                most_recent(&store)?
            }
            Operation::ToggleChoice { message, option } => {
                let (card, picked, _) = open_choice(&mut active, message)?;
                if !card.toggle_pick(picked, option) {
                    return Err("That choice cannot be toggled".into());
                }
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::Begin(submission) => {
                if store.load(&id)?.info.archived {
                    return Err("Restore the conversation before sending messages".into());
                }
                let memory = auris_agent::load_history_background(store.memory_path(&id)?, false)
                    .recv()
                    .map_err(|error| error.to_string())??;
                let (prompt, choice_question) = resolve_submission(&mut active, submission)?;
                if active.transcript.interrupted {
                    append(&mut active, ConversationContent::Status {
                        text: "This turn was interrupted. Check the current project before continuing.".into(),
                    }, String::new());
                }
                append(
                    &mut active,
                    ConversationContent::User {
                        text: prompt.clone(),
                        attachments: Vec::new(),
                    },
                    String::new(),
                );
                active.transcript.interrupted = true;
                update = HistoryUpdate::Send(Box::new(Prepared {
                    prompt,
                    choice_question,
                    memory,
                }));
                store.save(&id, &active.transcript)?
            }
            Operation::Save => store.save(&id, &active.transcript)?,
        };
        (store, active)
    };
    // The mutation may already have committed. A later listing error must not discard the
    // new transcript revision or cause the model request to be submitted again.
    let rows = store.list().unwrap_or_else(|_| vec![active.info.clone()]);
    Ok(Reply {
        store,
        active,
        rows,
        update,
    })
}
