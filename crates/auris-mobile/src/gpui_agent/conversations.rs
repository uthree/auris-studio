//! Project-local history for the touch agent panel.

use crate::gpui_roll::ui_language;
use std::{collections::HashSet, path::PathBuf, sync::mpsc};

use auris_agent::HistorySnapshot;
use auris_i18n::Key;
use auris_session::{
    choices::ChoiceCard,
    conversations::{
        Conversation, ConversationContent, ConversationInfo, ConversationMessage,
        ConversationStore, QueuedMessage,
    },
};

use super::attachments::StagedAttachment;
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
            .ok_or(Key::MobileNoProjectFolder.get(ui_language()))?;
        if editor.needs_save_as() {
            let root = private_dir.ok_or(Key::MobileStorageUnavailable.get(ui_language()))?;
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
    Workshop(
        Box<(
            Location,
            auris_session::workshop::Store,
            auris_session::workshop::Document,
        )>,
    ),
    New,
    Open(String),
    Rename(String, String),
    Archive(String, bool),
    Delete(String),
    Enqueue(Submission),
    SetQueuedSelection {
        index: usize,
        selection: Option<serde_json::Value>,
    },
    EditQueued {
        index: usize,
        text: String,
    },
    Reattach {
        index: usize,
        slot: usize,
        file: StagedAttachment,
    },
    DetachFile {
        index: usize,
        slot: usize,
    },
    RemoveQueued(usize),
    PrioritizeQueued(usize),
    DispatchQueued,
    Compact,
    ToggleChoice {
        message: u64,
        option: usize,
    },
    Save,
}

pub(super) enum Submission {
    Problem(String),
    Prompt {
        selection: Option<serde_json::Value>,
        text: String,
        files: Vec<StagedAttachment>,
    },
    Choice {
        message: u64,
        option: Option<usize>,
    },
}

pub(super) struct Prepared {
    pub(super) prompt: String,
    pub(super) attachments: Vec<PathBuf>,
    pub(super) selection: Option<serde_json::Value>,
    pub(super) choice_question: Option<String>,
    pub(super) interrupted_request: Option<String>,
    pub(super) memory: HistorySnapshot,
}

pub(super) enum HistoryUpdate {
    Send(Box<Prepared>),
    Compact(Box<HistorySnapshot>),
    Opened,
    Enqueued { wake: bool, clear_draft: bool },
    Prioritized,
    ShowLatest,
    KeepScroll,
}

struct Reply {
    store: ConversationStore,
    active: Conversation,
    rows: Vec<ConversationInfo>,
    update: HistoryUpdate,
    authorized: Vec<PathBuf>,
}

pub(super) enum Preview {
    Loading(mpsc::Receiver<Result<Conversation, String>>),
    Ready(Box<Conversation>),
    Failed(String),
}

#[derive(Default)]
pub(super) struct History {
    store: Option<ConversationStore>,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    pub(super) active: Option<Conversation>,
    pub(super) rows: Vec<ConversationInfo>,
    pub(super) dirty: bool,
    pub(super) browser: bool,
    pub(super) preview: Option<Preview>,
    pub(super) archived: bool,
    pub(super) menu_id: Option<String>,
    pub(super) confirm_delete: bool,
    pub(super) confirm_reload: bool,
    pub(super) search: String,
    pub(super) draft: Option<String>,
    authorized: HashSet<PathBuf>,
}

impl History {
    pub(super) fn close_menu(&mut self) {
        self.menu_id = None;
        self.confirm_delete = false;
    }
    pub(super) fn menu_target(&self) -> Option<&ConversationInfo> {
        let id = self.menu_id.as_ref()?;
        if self.browser {
            self.rows.iter().find(|row| &row.id == id)
        } else {
            self.active
                .as_ref()
                .map(|c| &c.info)
                .filter(|row| &row.id == id)
        }
    }

    pub(super) fn store(&self) -> Option<&ConversationStore> {
        self.store.as_ref()
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn request_preview(&mut self, id: String) -> Result<(), String> {
        let store = self
            .store
            .clone()
            .ok_or(Key::AgentConversationOpen.get(ui_language()))?;
        let (sender, receiver) = mpsc::channel();
        // Reading another transcript can run alongside snapshots of the live conversation.
        std::thread::Builder::new()
            .name("auris-mobile-conversation-preview".into())
            .spawn(move || {
                let _ = sender.send(store.load(&id));
            })
            .map_err(|error| error.to_string())?;
        self.preview = Some(Preview::Loading(receiver));
        Ok(())
    }

    pub(super) fn poll_preview(&mut self) {
        let Some(Preview::Loading(receiver)) = &self.preview else {
            return;
        };
        self.preview = match receiver.try_recv() {
            Ok(Ok(conversation)) => Some(Preview::Ready(Box::new(conversation))),
            Ok(Err(error)) => Some(Preview::Failed(error)),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Some(Preview::Failed(
                Key::AgentConversationStorageStopped
                    .get(ui_language())
                    .into(),
            )),
        };
    }

    pub(super) fn queued(&self) -> &[QueuedMessage] {
        self.active
            .as_ref()
            .map_or(&[], |active| &active.transcript.queued)
    }

    pub(super) fn forget_attachment_authorizations(&mut self) {
        self.authorized.clear();
    }

    pub(super) fn attachment_authorized(&self, path: &std::path::Path) -> bool {
        self.authorized.contains(path)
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
            return Err(Key::AgentConversationInProgress.get(ui_language()).into());
        }
        let store = self.store.clone();
        let active = self.active.clone();
        let authorized = self.authorized.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("auris-mobile-conversations".into())
            .spawn(move || {
                let _ = sender.send(run(store, active, operation, &authorized));
            })
            .map_err(|error| error.to_string())?;
        self.pending = Some(receiver);
        Ok(())
    }

    pub(super) fn poll(&mut self) -> Option<Result<HistoryUpdate, String>> {
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(Key::AgentConversationStorageStopped
                .get(ui_language())
                .into()),
        };
        self.pending = None;
        Some(result.map(|reply| {
            if self.active.as_ref().map(|active| &active.info.id) != Some(&reply.active.info.id) {
                self.draft = None;
            }
            self.store = Some(reply.store);
            self.active = Some(reply.active);
            self.rows = reply.rows;
            self.authorized.extend(reply.authorized);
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
    let index =
        open_choice_index(active, message).ok_or(Key::AgentChoiceClosed.get(ui_language()))?;
    let ConversationContent::Choices {
        card,
        picked,
        answered,
    } = &mut active.transcript.messages[index].content
    else {
        return Err(Key::AgentChoiceClosed.get(ui_language()).into());
    };
    Ok((card, picked, answered))
}

fn enqueue(
    active: &mut Conversation,
    submission: Submission,
    store: &ConversationStore,
    authorized: &mut Vec<PathBuf>,
) -> Result<HistoryUpdate, String> {
    let wake = active.transcript.queued.is_empty();
    match submission {
        Submission::Problem(text) => {
            // A diagnostic is independent of the user's draft and staged references.
            active.transcript.queued.push(QueuedMessage {
                text,
                ..Default::default()
            });
            Ok(HistoryUpdate::Enqueued {
                wake,
                clear_draft: false,
            })
        }
        Submission::Prompt {
            text,
            files,
            selection,
        } => {
            let paths: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
            let attachments = if paths.is_empty() {
                paths
            } else {
                store.capture_attachments(&active.info.id, &paths)?
            };
            authorized.extend(attachments.iter().cloned());
            active.transcript.draft.clear();
            let mut item = QueuedMessage {
                text,
                attachments,
                ..Default::default()
            };
            crate::queued_selection::attach(&mut item, selection);
            active.transcript.queued.push(item);
            Ok(HistoryUpdate::Enqueued {
                wake,
                clear_draft: true,
            })
        }
        Submission::Choice { message, option } => {
            let (card, picked, answered) = open_choice(active, message)?;
            let next = match option {
                Some(index) if !card.multiple => vec![index],
                None if card.multiple => picked.clone(),
                _ => return Err(Key::AgentChoiceMethod.get(ui_language()).into()),
            };
            let text = card
                .answer(&next)
                .ok_or(Key::AgentChoiceValid.get(ui_language()))?;
            let selection_context =
                serde_json::json!({"choice_question": card.question}).to_string();
            *picked = next;
            *answered = true;
            active.transcript.queued.insert(
                0,
                QueuedMessage {
                    text,
                    selection_context,
                    ..Default::default()
                },
            );
            Ok(HistoryUpdate::Enqueued {
                wake,
                clear_draft: false,
            })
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
    authorized: &HashSet<PathBuf>,
) -> Result<Reply, String> {
    let mut update = HistoryUpdate::ShowLatest;
    let mut newly_authorized = Vec::new();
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
        update = HistoryUpdate::Opened;
        (store, active)
    } else if let Operation::Workshop(request) = operation {
        let (location, library, document) = *request;
        let store = match store {
            Some(store) => store,
            None => location.store()?,
        };
        let id = auris_agent::workshop::handoff_into(&store, library, document)?;
        let active = store.load(&id)?;
        update = HistoryUpdate::Opened;
        (store, active)
    } else {
        let store = store.ok_or(Key::AgentConversationOpen.get(ui_language()))?;
        let mut active =
            active.ok_or(Key::MobileChooseConversation.get(crate::gpui_roll::ui_language()))?;
        let id = active.info.id.clone();
        let active = match operation {
            Operation::Initialize(_) | Operation::Workshop(_) => unreachable!(),
            Operation::New => {
                update = HistoryUpdate::Opened;
                store.create()?
            }
            Operation::Open(id) => {
                update = HistoryUpdate::Opened;
                store.load(&id)?
            }
            Operation::Rename(target, title) => {
                store.rename(&target, &title)?;
                update = HistoryUpdate::KeepScroll;
                if target == id {
                    store.load(&id)?
                } else {
                    active
                }
            }
            Operation::Archive(target, archived) => {
                store.archive(&target, archived)?;
                update = HistoryUpdate::KeepScroll;
                if target == id {
                    store.load(&id)?
                } else {
                    active
                }
            }
            Operation::Delete(target) => {
                auris_agent::clear_history_background(store.memory_path(&target)?)
                    .recv()
                    .map_err(|error| error.to_string())??;
                store.delete(&target)?;
                if target == id {
                    update = HistoryUpdate::Opened;
                    most_recent(&store)?
                } else {
                    update = HistoryUpdate::KeepScroll;
                    active
                }
            }
            Operation::ToggleChoice { message, option } => {
                let (card, picked, _) = open_choice(&mut active, message)?;
                if !card.toggle_pick(picked, option) {
                    return Err(Key::AgentChoiceToggle.get(ui_language()).into());
                }
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::Enqueue(submission) => {
                if store.load(&id)?.info.archived {
                    return Err(Key::AgentRestoreToSend.get(ui_language()).into());
                }
                update = enqueue(&mut active, submission, &store, &mut newly_authorized)?;
                store.save(&id, &active.transcript)?
            }
            Operation::DetachFile { index, slot } => {
                let item = active
                    .transcript
                    .queued
                    .get_mut(index)
                    .ok_or(Key::MobileAgentQueueMissing.get(ui_language()))?;
                if !crate::queued_selection::detach(&item.text, &mut item.attachments, slot) {
                    return Err(Key::AgentQueuedReferenceLocked.get(ui_language()).into());
                }
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::Reattach { index, slot, file } => {
                let path = active
                    .transcript
                    .queued
                    .get_mut(index)
                    .and_then(|item| item.attachments.get_mut(slot))
                    .ok_or(Key::AgentQueuedReferenceGone.get(ui_language()))?;
                let captured = store.capture_attachments(&id, std::slice::from_ref(&file.path))?;
                *path = captured[0].clone();
                newly_authorized = captured;
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::SetQueuedSelection { index, selection } => {
                let item = active
                    .transcript
                    .queued
                    .get_mut(index)
                    .ok_or(Key::MobileAgentQueueMissing.get(ui_language()))?;
                crate::queued_selection::attach(item, selection);
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::EditQueued { index, text } => {
                let item = active
                    .transcript
                    .queued
                    .get_mut(index)
                    .ok_or(Key::MobileAgentQueueMissing.get(ui_language()))?;
                crate::queued_selection::edit(item, text);
                update = HistoryUpdate::KeepScroll;
                store.save(&id, &active.transcript)?
            }
            Operation::RemoveQueued(index) | Operation::PrioritizeQueued(index) => {
                if index >= active.transcript.queued.len() {
                    return Err(Key::MobileAgentQueueMissing.get(ui_language()).into());
                }
                let item = active.transcript.queued.remove(index);
                update = if matches!(operation, Operation::PrioritizeQueued(_)) {
                    if !can_send_attachments(&store, &id, &item, authorized) {
                        return Err(Key::AgentQueueReattach.get(ui_language()).into());
                    }
                    active.transcript.queued.insert(0, item);
                    HistoryUpdate::Prioritized
                } else {
                    HistoryUpdate::KeepScroll
                };
                store.save(&id, &active.transcript)?
            }
            Operation::Compact => {
                if store.load(&id)?.info.archived {
                    return Err(Key::AgentRestoreToSummarize.get(ui_language()).into());
                }
                let memory = auris_agent::load_history_background(store.memory_path(&id)?, false)
                    .recv()
                    .map_err(|error| error.to_string())??;
                update = HistoryUpdate::Compact(Box::new(memory));
                active
            }
            Operation::DispatchQueued => {
                if store.load(&id)?.info.archived {
                    return Err(Key::AgentRestoreToSend.get(ui_language()).into());
                }
                let first = active
                    .transcript
                    .queued
                    .first()
                    .ok_or(Key::AgentQueueIsEmpty.get(ui_language()))?;
                if !can_send_attachments(&store, &id, first, authorized) {
                    return Err(Key::AgentQueueReattach.get(ui_language()).into());
                }
                let memory = auris_agent::load_history_background(store.memory_path(&id)?, false)
                    .recv()
                    .map_err(|error| error.to_string())??;
                let queued = active.transcript.queued.remove(0);
                let crate::queued_selection::Context {
                    window: selection,
                    choice_question,
                } = crate::queued_selection::Context::read(&queued);
                let prompt = queued.text;
                let attachments = queued.attachments;
                let mut interrupted_request = None;
                if active.transcript.interrupted {
                    interrupted_request =
                        active
                            .transcript
                            .messages
                            .iter()
                            .rev()
                            .find_map(|message| match &message.content {
                                ConversationContent::User { text, .. } => Some(text.clone()),
                                _ => None,
                            });
                    append(
                        &mut active,
                        ConversationContent::Status {
                            text: Key::AgentConversationInterrupted
                                .get(auris_i18n::Language::English)
                                .into(),
                        },
                        String::new(),
                    );
                }
                append(
                    &mut active,
                    ConversationContent::User {
                        text: prompt.clone(),
                        attachments: attachments.clone(),
                    },
                    String::new(),
                );
                active.transcript.interrupted = true;
                update = HistoryUpdate::Send(Box::new(Prepared {
                    prompt,
                    attachments,
                    choice_question,
                    selection,
                    interrupted_request,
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
        authorized: newly_authorized,
    })
}

fn can_send_attachments(
    store: &ConversationStore,
    id: &str,
    message: &QueuedMessage,
    authorized: &HashSet<PathBuf>,
) -> bool {
    message
        .attachments
        .iter()
        .all(|path| authorized.contains(path) && store.owns_attachment(id, path) && path.is_file())
}
