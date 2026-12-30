//! User-selected reference files for the Android agent composer.

use crate::gpui_roll::ui_language;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use auris_agent::{
    ATTACHMENT_CEILING, ATTACHMENT_COUNT_LIMIT, AUDIO_REFERENCE_CEILING, AttachmentKind,
};
use auris_i18n::Key;

use crate::{
    gpui::{Context, Div, div, prelude::*, px},
    gpui_document_picker::{self, PickResult},
};

use super::attachment_preview::Source;
use super::{AgentPanel, Frame, Location, Operation, PianoRoll, button, control};

#[derive(Clone)]
pub(super) struct StagedAttachment {
    pub(super) path: PathBuf,
    _directory: Arc<tempfile::TempDir>,
}

pub(super) enum Target {
    Draft,
    Queued { index: usize, slot: usize },
}

pub(super) struct AttachmentPicker {
    conversation: String,
    target: Target,
    directory: Arc<tempfile::TempDir>,
    result: mpsc::Receiver<PickResult>,
}

pub(super) fn file_name(path: &Path) -> String {
    path.to_string_lossy()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Shared file row for the agent and Workshop queues. The caller owns the
/// conversation and revision checks, including when the queue advances.
pub(crate) fn queued_file_row(
    index: usize,
    slot: usize,
    path: &Path,
    reattach: Option<crate::gpui::AnyElement>,
    removable: bool,
    cx: &Context<PianoRoll>,
    remove: impl Fn(&mut PianoRoll, &mut Context<PianoRoll>) + 'static,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
        .child(div().flex_1().min_w_0().child(reattach.unwrap_or_else(|| {
            div()
                .whitespace_normal()
                .child(file_name(path))
                .into_any_element()
        })))
        .children(removable.then(|| {
            button(
                (
                    "queued-file-remove",
                    index * auris_agent::ATTACHMENT_COUNT_LIMIT + slot,
                ),
                Key::MenuRemove.get(ui_language()),
            )
            .flex_shrink_0()
            .on_click(cx.listener(move |view, _, _, cx| remove(view, cx)))
        }))
}

pub(crate) fn pick_reference()
-> Result<(Arc<tempfile::TempDir>, mpsc::Receiver<PickResult>), String> {
    let directory = Arc::new(tempfile::tempdir().map_err(|error| error.to_string())?);
    let extensions: Vec<_> = [
        AttachmentKind::Text,
        AttachmentKind::Midi,
        AttachmentKind::Image,
    ]
    .into_iter()
    .flat_map(AttachmentKind::extensions)
    .copied()
    .collect();
    let result = gpui_document_picker::pick_import_with_larger_files(
        directory.path(),
        &extensions,
        ATTACHMENT_CEILING,
        AttachmentKind::Audio.extensions(),
        AUDIO_REFERENCE_CEILING,
    )?;
    Ok((directory, result))
}

impl AgentPanel {
    pub(crate) fn can_attach_music(&self) -> bool {
        !self.busy
            && self.can_manage_queue()
            && self.history.preview.is_none()
            && self
                .history
                .active
                .as_ref()
                .is_none_or(|active| !active.info.archived)
            && self.draft_attachments().len() < ATTACHMENT_COUNT_LIMIT
    }

    pub(super) fn add_music_attachment(&mut self, file: StagedAttachment) -> Result<(), String> {
        let id = self
            .history
            .active
            .as_ref()
            .filter(|active| !active.info.archived)
            .ok_or_else(|| Key::AgentMusicUnavailable.get(ui_language()).to_owned())?
            .info
            .id
            .clone();
        let draft = self.attachments.entry(id).or_default();
        if draft.len() >= ATTACHMENT_COUNT_LIMIT {
            return Err(Key::AgentAttachmentLimit.get(ui_language()).into());
        }
        draft.push(file);
        self.history.browser = false;
        self.status = None;
        Ok(())
    }

    pub(super) fn draft_attachments(&self) -> &[StagedAttachment] {
        self.history
            .active
            .as_ref()
            .and_then(|active| self.attachments.get(&active.info.id))
            .map_or(&[], Vec::as_slice)
    }

    fn open_attachment_picker(&mut self, target: Target) -> Result<(), String> {
        if !self.can_compose() {
            return Ok(());
        }
        if matches!(target, Target::Draft)
            && self.draft_attachments().len() >= ATTACHMENT_COUNT_LIMIT
        {
            return Err(Key::AgentAttachmentLimit.get(ui_language()).into());
        }
        let conversation = self
            .history
            .active
            .as_ref()
            .ok_or(auris_i18n::Key::MobileChooseConversation.get(crate::gpui_roll::ui_language()))?
            .info
            .id
            .clone();
        let (directory, result) = pick_reference()?;
        self.attachment_picker = Some(AttachmentPicker {
            conversation,
            target,
            directory,
            result,
        });
        self.status = None;
        Ok(())
    }

    pub(super) fn poll_attachment_picker(&mut self) -> Result<(), String> {
        let Some(pick) = &self.attachment_picker else {
            return Ok(());
        };
        let result = match pick.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => Err(auris_i18n::Key::MobileFilePickerClosed
                .get(crate::gpui_roll::ui_language())
                .into()),
        };
        let pick = self.attachment_picker.take().expect("completed picker");
        let Some(path) = result? else { return Ok(()) };
        if !self
            .history
            .active
            .as_ref()
            .is_some_and(|active| active.info.id == pick.conversation && !active.info.archived)
        {
            return Ok(());
        }
        let file = StagedAttachment {
            path,
            _directory: pick.directory,
        };
        match pick.target {
            Target::Draft => {
                self.attachments
                    .entry(pick.conversation)
                    .or_default()
                    .push(file);
                Ok(())
            }
            Target::Queued { index, slot } => {
                self.history
                    .request(Operation::Reattach { index, slot, file })
            }
        }
    }
}

impl StagedAttachment {
    pub(super) fn melody(
        score: &auris_session::midi_reference::MidiReference,
    ) -> Result<Self, String> {
        let directory = Arc::new(tempfile::tempdir().map_err(|e| e.to_string())?);
        Ok(Self {
            path: score.save_snapshot(directory.path())?,
            _directory: directory,
        })
    }
}
impl PianoRoll {
    pub(super) fn attach_agent_clip(&mut self) -> Result<(), String> {
        if !self.agent.can_compose() || !self.agent.can_attach_music() {
            return Err(Key::AgentMusicUnavailable.get(ui_language()).into());
        }
        let directory = Arc::new(tempfile::tempdir().map_err(|error| error.to_string())?);
        let path = self
            .editor
            .as_ref()
            .map_err(|_| crate::gpui_roll::open_project_first().to_owned())?
            .save_agent_clip(directory.path())?;
        self.agent.add_music_attachment(StagedAttachment {
            path,
            _directory: directory,
        })
    }

    pub(crate) fn attach_agent_music_reference(
        &mut self,
        value: &serde_json::Value,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.agent.can_attach_music() {
            let key = if self.agent.draft_attachments().len() >= ATTACHMENT_COUNT_LIMIT {
                Key::AgentAttachmentLimit
            } else {
                Key::AgentMusicUnavailable
            };
            return Err(key.get(ui_language()).into());
        }
        let directory = Arc::new(tempfile::tempdir().map_err(|error| error.to_string())?);
        let path = auris_session::music_reference::save_snapshot(value, directory.path(), label)?;
        let file = StagedAttachment {
            path,
            _directory: directory,
        };
        if self.agent.history.active.is_some() {
            self.agent.add_music_attachment(file)?;
        } else {
            let editor = self
                .editor
                .as_ref()
                .map_err(|_| crate::gpui_roll::open_project_first().to_owned())?;
            let location =
                Location::for_editor(editor, self.agent.path.as_deref().and_then(Path::parent))?;
            self.agent
                .history
                .request(Operation::Initialize(location))?;
            self.agent.pending_music_attachment = Some(file);
            self.watch_agent_if_needed(cx);
        }
        Ok(())
    }

    pub(super) fn pick_agent_attachment(&mut self, target: Target, cx: &mut Context<Self>) {
        if let Err(error) = self.agent.open_attachment_picker(target) {
            self.agent.status = Some(error);
        } else if self.agent.attachment_picker.is_some() {
            self.watch_agent_if_needed(cx);
        }
        cx.notify();
    }

    pub(super) fn render_draft_attachments(
        &self,
        access: Option<&Frame>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let active = self.agent.history.active.as_ref()?;
        let files = self.agent.draft_attachments();
        if files.is_empty() {
            return None;
        }
        let conversation = active.info.id.clone();
        let ready = self.agent.can_compose();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(Frame::attachment_notice(
                    access,
                    0,
                    Key::AgentAttachmentSendHint.get(ui_language()),
                ))
                .children(
                    self.agent
                        .attachment_audio_hint(files.iter().map(|file| &file.path))
                        .map(|hint| Frame::attachment_notice(access, 2, hint)),
                )
                .child(
                    div()
                        .id("agent-draft-attachments")
                        .overflow_y_scroll()
                        .max_h(px(84.))
                        .children(files.iter().enumerate().map(|(index, file)| {
                            let conversation = conversation.clone();
                            let path = file.path.clone();
                            let reference = file.clone();
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(control(
                                    access,
                                    button(("agent-preview-draft-file", index), "")
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_ellipsis()
                                                .child(file_name(&file.path)),
                                        ),
                                    (1 << 23) + 4 * index + 0,
                                    file_name(&file.path),
                                    false,
                                    cx,
                                    move |view, cx| {
                                        view.open_agent_file_preview(
                                            Source::Draft(reference.clone()),
                                            cx,
                                        );
                                    },
                                ))
                                .when(
                                    ready
                                        && !self.agent.busy
                                        && auris_agent::attachment_kind(&file.path)
                                            == Some(AttachmentKind::Midi),
                                    |row| {
                                        let file = file.clone();
                                        row.child(control(
                                            access,
                                            button(
                                                ("edit-melody", index),
                                                Key::AgentQueueEditShort.get(ui_language()),
                                            ),
                                            (1 << 23) + 4 * index + 1,
                                            format!(
                                                "{} · {}",
                                                Key::AgentQueueEditShort.get(ui_language()),
                                                file_name(&file.path)
                                            ),
                                            false,
                                            cx,
                                            move |view, cx| {
                                                view.begin_melody(Some(file.clone()), cx)
                                            },
                                        ))
                                    },
                                )
                                .children(ready.then(|| {
                                    control(
                                        access,
                                        button(
                                            ("agent-remove-attachment", index),
                                            Key::MenuRemove.get(ui_language()),
                                        ),
                                        (1 << 23) + 4 * index + 2,
                                        format!(
                                            "{} · {}",
                                            Key::MenuRemove.get(ui_language()),
                                            file_name(&file.path)
                                        ),
                                        false,
                                        cx,
                                        move |view, cx| {
                                            if view.agent.can_compose()
                                                && view.agent.history.active.as_ref().is_some_and(
                                                    |active| active.info.id == conversation,
                                                )
                                                && let Some(files) =
                                                    view.agent.attachments.get_mut(&conversation)
                                            {
                                                files.retain(|file| file.path != path);
                                                cx.notify();
                                            }
                                        },
                                    )
                                }))
                        })),
                ),
        )
    }
}
