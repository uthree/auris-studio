use std::{path::PathBuf, sync::mpsc, time::Duration};

use auris_agent::Worker;
use auris_i18n::{Key, Language};
use auris_session::{
    AgentPreferences, SfxDesign,
    live_agent::{Command, note_editing::NoteEdit},
    prelude::{TrackId, midi_name},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    editor::Editor,
    gpui::{Context, ScrollHandle, Task, div, prelude::*, px, rgb},
    gpui_roll::{PianoRoll, button, sfx_designer_ui::category_label},
    gpui_text_input::request_text,
};

const TOOLS: &[&str] = &[
    "inspect_project",
    "read_notes",
    "edit_notes",
    "add_track",
    "rename_track",
    "set_instrument",
    "add_clip",
    "inspect_instrument",
    "design_sfx",
];

const LANGUAGE: Language = Language::English;
#[derive(Clone, Serialize, Deserialize)]
struct Connection {
    server: String,
    model: String,
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            server: "http://127.0.0.1:11434".into(),
            model: String::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum Input {
    Server,
    Model,
    Prompt,
}

struct Approval {
    id: u64,
    label: &'static str,
    summary: String,
    command: Value,
    revision: Option<u64>,
    details: bool,
}

impl Approval {
    fn from_event(event: &Value, editor: &Editor) -> Option<Self> {
        let args = event["args"].as_object()?;
        if event["tool"] != "edit_project" || args.len() != 1 {
            return None;
        }
        let command = args.get("command")?.clone();
        let parsed: Command = serde_json::from_value(command.clone()).ok()?;
        let track_name = |id: u64| {
            editor.project().track(TrackId(id)).map_or_else(
                || format!("track #{id}"),
                |track| format!("“{}” (#{id})", track.name),
            )
        };
        let (label, summary) = match &parsed {
            Command::Inspect { .. } => (
                "project inspection",
                "Read the sketch structure and clip IDs.".into(),
            ),
            Command::ReadNotes { clips } => (
                "reading notes",
                format!("Read notes from {} clip(s).", clips.len()),
            ),
            Command::EditNotes { edits, .. } => ("editing notes", note_edit_summary(edits)),
            Command::AddTrack { name, kind } => (
                "adding a track",
                format!(
                    "Add an empty {} track named “{name}”.",
                    json!(kind).as_str()?
                ),
            ),
            Command::RenameTrack { track, name } => (
                "renaming a track",
                format!("Rename {} to “{name}”.", track_name(*track)),
            ),
            Command::SetInstrument { track, instrument } => {
                let instrument = editor
                    .session()
                    .registry()
                    .instruments()
                    .find(|descriptor| descriptor.id.as_ref() == instrument)?;
                (
                    "changing an instrument",
                    format!(
                        "Set {} to {}. This replaces its patch and instrument automation.",
                        track_name(*track),
                        instrument.name
                    ),
                )
            }
            Command::AddClip {
                track,
                name,
                start_bar,
                bars,
                pickup_beats,
            } => {
                let pickup = pickup_beats
                    .map_or_else(String::new, |beats| format!(" with a {beats}-beat pickup"));
                (
                    "adding a MIDI clip",
                    format!(
                        "Add “{name}” to {} at bar {start_bar} for {bars} bar(s){pickup}.",
                        track_name(*track),
                    ),
                )
            }
            Command::InspectInstrument { track, .. } => (
                "reading instrument parameters",
                format!("Read the current patch on {}.", track_name(*track)),
            ),
            Command::DesignSfx { track, design } => {
                let name = track_name(*track);
                match design {
                    SfxDesign::Generate { category, seed } => (
                        "generating a sound effect",
                        format!(
                            "Replace {name}'s patch with {} (seed {seed}).",
                            category_label(category)
                                .map_or(category.as_str(), |key| key.get(LANGUAGE))
                        ),
                    ),
                    SfxDesign::Mutate { seed, amount } => (
                        "varying a sound effect",
                        format!(
                            "Vary {name}'s current patch by up to {:.0}% of each control's range (seed {seed}).",
                            amount.unwrap_or(0.1).clamp(0.0, 1.0) * 100.0
                        ),
                    ),
                }
            }
            _ => return None,
        };
        Some(Self {
            id: event["id"].as_u64()?,
            label,
            summary,
            command,
            revision: parsed.is_mutating().then(|| editor.session().revision()),
            details: false,
        })
    }
}

fn note_edit_summary(edits: &[NoteEdit]) -> String {
    if let [
        NoteEdit::Patch {
            clip,
            add,
            remove,
            update,
        },
    ] = edits
        && remove.is_empty()
        && update.is_empty()
        && let [note] = add.as_slice()
    {
        return format!(
            "Add {} at bar {}, beat {} to clip {}.",
            midi_name(i32::from(note.pitch)),
            note.bar,
            note.beat,
            clip
        );
    }
    let mut added = 0;
    let mut updated = 0;
    let mut removed = 0;
    let mut replaced = 0;
    for edit in edits {
        match edit {
            NoteEdit::Patch {
                add,
                update,
                remove,
                ..
            } => {
                added += add.len();
                updated += update.len();
                removed += remove.len();
            }
            NoteEdit::Replace { .. } => replaced += 1,
        }
    }
    format!(
        "{} clip(s): add {added}, update {updated}, remove {removed} notes, replace all notes in {replaced} clip(s).",
        edits.len()
    )
}

pub(super) struct AgentPanel {
    settings: Connection,
    path: Option<PathBuf>,
    input: Option<(Input, mpsc::Receiver<Option<String>>)>,
    worker: Option<Worker>,
    pending: Option<Approval>,
    approved: Option<(Value, Option<u64>)>,
    busy: bool,
    messages: Vec<(&'static str, String)>,
    status: Option<String>,
    scroll: ScrollHandle,
}

impl AgentPanel {
    pub(super) fn new(path: Option<PathBuf>) -> Self {
        let settings = path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            settings,
            path,
            input: None,
            worker: None,
            pending: None,
            approved: None,
            busy: false,
            messages: Vec::new(),
            status: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn open_input(&mut self, input: Input) -> Result<(), String> {
        if self.busy || self.input.is_some() {
            return Ok(());
        }
        let (title, current) = match input {
            Input::Server => ("Ollama server URL", self.settings.server.as_str()),
            Input::Model => ("Ollama model name", self.settings.model.as_str()),
            Input::Prompt => ("Message to the agent", ""),
        };
        if matches!(input, Input::Prompt) && self.settings.model.is_empty() {
            return Err("Set the Ollama server and model first.".into());
        }
        let receiver = request_text(title, current, matches!(input, Input::Prompt))?;
        self.input = Some((input, receiver));
        self.status = None;
        Ok(())
    }

    fn apply_input(
        &mut self,
        input: Input,
        value: &str,
        editor: &mut Editor,
    ) -> Result<(), String> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(());
        }
        if matches!(input, Input::Prompt) {
            if self.worker.is_none() {
                let withheld_tools = auris_toolbox::live_agent::definitions()
                    .into_iter()
                    .map(|tool| tool.name)
                    .chain([auris_toolbox::internet_search::NAME.into()])
                    .filter(|name| !TOOLS.contains(&name.as_str()))
                    .collect();
                self.worker = Some(Worker::spawn(
                    AgentPreferences {
                        provider: "ollama".into(),
                        url: self.settings.server.clone(),
                        model: self.settings.model.clone(),
                        withheld_tools,
                        system_prompt: "Help the user edit the open Auris sketch. Inspect the project before editing. Use inline edit_notes with its expected revision. For a new playable sound effect, add an instrument track, set sound_id to auris.synth.sfx, design the patch with design_sfx, and add a MIDI clip and a middle C (60) note at the requested position. Use existing tracks if the user asks to change their sound. The host asks for approval for each project operation. Reply in the user's language.".into(),
                        ..Default::default()
                    },
                    None,
                    false,
                    None,
                )?);
            }
            self.send(json!({"say": value}))?;
            editor.begin_agent_request();
            self.busy = true;
            self.messages.push(("You", value.to_owned()));
            self.scroll.scroll_to_bottom();
            return Ok(());
        }

        let mut settings = self.settings.clone();
        match input {
            Input::Server => {
                let url = url::Url::parse(value).map_err(|_| "Enter a valid Ollama server URL.")?;
                if url.scheme() != "http"
                    || url.host().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(
                        "Enter an HTTP Ollama URL without credentials or query parameters.".into(),
                    );
                }
                settings.server = value.to_owned();
            }
            Input::Model => settings.model = value.to_owned(),
            Input::Prompt => unreachable!(),
        }
        if let Some(path) = self.path.as_ref() {
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().expect("settings directory"))
                    .map_err(|error| error.to_string())?;
            serde_json::to_writer(file.as_file_mut(), &settings)
                .map_err(|error| error.to_string())?;
            file.persist(path).map_err(|error| error.to_string())?;
        }
        self.settings = settings;
        self.worker = None;
        self.messages.clear();
        Ok(())
    }

    fn send(&self, message: Value) -> Result<(), String> {
        self.worker
            .as_ref()
            .ok_or("The agent is disconnected")?
            .send(&message.to_string())
    }

    fn reject(&self, id: &Value, reason: &str) -> Result<(), String> {
        self.send(json!({"event":"permission_result", "id":id, "ok":false, "reason":reason}))
    }

    fn decide(&mut self, allow: bool) -> Result<(), String> {
        let Some(approval) = self.pending.take() else {
            return Ok(());
        };
        if allow {
            self.send(json!({"event":"permission_result", "id":approval.id, "ok":true}))?;
            self.approved = Some((approval.command, approval.revision));
        } else {
            self.reject(&json!(approval.id), "The user declined this operation.")?;
        }
        Ok(())
    }

    fn finish(&mut self, editor: &mut Editor) {
        if self.busy {
            editor.end_agent_request();
        }
        self.busy = false;
        self.pending = None;
        self.approved = None;
    }

    pub(super) fn stop(&mut self, editor: &mut Editor) {
        self.worker = None;
        self.finish(editor);
    }

    fn receive(&mut self, editor: &mut Editor, event: Value) -> Result<(), String> {
        match event["event"].as_str().unwrap_or_default() {
            "permission" => {
                if let Some(approval) = Approval::from_event(&event, editor) {
                    self.pending = Some(approval);
                    self.scroll.scroll_to_bottom();
                } else {
                    self.reject(
                        &event["id"],
                        "This tool is unavailable in the Android sketch editor.",
                    )?;
                }
            }
            "edit" => {
                let command = event["command"].clone();
                let result = match self.approved.take() {
                    Some((approved, _)) if approved != command => {
                        Err("This operation has no matching approval.".into())
                    }
                    Some((_, Some(revision))) if revision != editor.session().revision() => {
                        Err("The project changed while this operation was awaiting approval. Inspect it again before editing.".into())
                    }
                    Some(_) => {
                        let command: Result<Command, _> = serde_json::from_value(command);
                        let lock = event.get("lock").cloned().map(serde_json::from_value).transpose();
                        match (command, lock) {
                            (Ok(command), Ok(lock)) => editor.agent_command(command, lock.as_ref()),
                            (Err(error), _) | (_, Err(error)) => Err(error.to_string()),
                        }
                    }
                    None => Err("This operation has no matching approval.".into()),
                };
                self.send(json!({"event":"edit_result", "ok":result.is_ok(), "text":result.unwrap_or_else(|error| error)}))?;
            }
            "answer" => {
                if let Some(text) = event["text"].as_str() {
                    self.messages.push(("Agent", text.to_owned()));
                    self.scroll.scroll_to_bottom();
                }
                self.finish(editor);
            }
            "error" | "ended" => {
                if let Some(text) = event["message"].as_str() {
                    self.status = Some(text.to_owned());
                }
                self.stop(editor);
            }
            _ => {}
        }
        Ok(())
    }

    fn poll(&mut self, editor: &mut Editor) {
        if let Some((input, receiver)) = &self.input {
            let input = *input;
            match receiver.try_recv() {
                Ok(value) => {
                    self.input = None;
                    if let Some(value) = value
                        && let Err(error) = self.apply_input(input, &value, editor)
                    {
                        self.stop(editor);
                        self.status = Some(error);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.input = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        while let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(event) => {
                    if let Err(error) = self.receive(editor, event) {
                        self.status = Some(error);
                        self.stop(editor);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.stop(editor),
            }
        }
    }
}

impl PianoRoll {
    fn agent_input(&mut self, input: Input, cx: &mut Context<Self>) {
        if let Err(error) = self.agent.open_input(input) {
            self.agent.status = Some(error);
        } else if self.agent.input.is_some() && self.agent_poll.is_none() {
            self.agent_poll = Some(self.watch_agent(cx));
        }
        cx.notify();
    }

    fn watch_agent(&self, cx: &mut Context<Self>) -> Task<()> {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(55)).await;
                if view
                    .update(cx, |view, cx| {
                        if let Ok(editor) = &mut view.editor {
                            view.agent.poll(editor);
                        }
                        cx.notify();
                        if view.agent.input.is_some() || view.agent.busy {
                            return true;
                        }
                        if let Some(task) = view.agent_poll.take() {
                            task.detach();
                        }
                        false
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
            }
        })
    }

    pub(super) fn render_agent(&self, cx: &Context<Self>) -> impl IntoElement {
        let setup = div().flex().flex_wrap().gap(px(6.)).children(
            [
                ("agent-server", Input::Server, "Server".to_owned()),
                (
                    "agent-model",
                    Input::Model,
                    if self.agent.settings.model.is_empty() {
                        "Choose model".into()
                    } else {
                        self.agent.settings.model.clone()
                    },
                ),
            ]
            .map(|(id, input, label)| {
                button(id, label)
                    .on_click(cx.listener(move |view, _, _, cx| view.agent_input(input, cx)))
            }),
        );
        let transcript = div()
            .id("agent-messages")
            .track_scroll(&self.agent.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(self.agent.messages.iter().map(|(role, message)| {
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .p(px(8.))
                    .bg(rgb(0x292e39))
                    .child(*role)
                    .child(message.clone())
            }))
            .children(
                self.agent
                    .pending
                    .as_ref()
                    .filter(|approval| approval.details)
                    .map(|approval| {
                        div().flex_shrink_0().p(px(8.)).bg(rgb(0x292e39)).child(
                            serde_json::to_string_pretty(&approval.command).unwrap_or_default(),
                        )
                    }),
            );
        let approval = self.agent.pending.as_ref().map(|approval| {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(6.))
                .p(px(8.))
                .bg(rgb(0x292e39))
                .child(format!("Allow {}?", approval.label))
                .child(approval.summary.clone())
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .children(
                            [(Key::AgentAllowOnce, true), (Key::AgentDenyOnce, false)].map(
                                |(key, allow)| {
                                    let label = key.get(LANGUAGE);
                                    button(label, label)
                                        .bg(rgb(if allow { 0x26635f } else { 0x553942 }))
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            if let Err(error) = view.agent.decide(allow) {
                                                if let Ok(editor) = &mut view.editor {
                                                    view.agent.stop(editor);
                                                }
                                                view.agent.status = Some(error);
                                            }
                                            cx.notify();
                                        }))
                                },
                            ),
                        )
                        .child(
                            button(
                                "agent-approval-details",
                                if approval.details {
                                    "Hide details"
                                } else {
                                    "Details"
                                },
                            )
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(approval) = &mut view.agent.pending {
                                    approval.details = !approval.details;
                                    if approval.details {
                                        view.agent.scroll.scroll_to_bottom();
                                    }
                                }
                                cx.notify();
                            })),
                        ),
                )
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(setup)
            .child(
                div()
                    .text_size(px(12.))
                    .child(self.agent.settings.server.clone()),
            )
            .child(transcript)
            .children(approval)
            .children(self.agent.status.clone())
            .child(if self.agent.busy {
                div().child(button("agent-stop", "Stop response").on_click(cx.listener(
                    |view, _, _, cx| {
                        if let Ok(editor) = &mut view.editor {
                            view.agent.stop(editor);
                        }
                        cx.notify();
                    },
                )))
            } else {
                div()
                    .flex()
                    .gap(px(6.))
                    .child(button("agent-compose", "Write message").on_click(
                        cx.listener(|view, _, _, cx| view.agent_input(Input::Prompt, cx)),
                    ))
                    .child(
                        button("agent-undo", "Undo").on_click(cx.listener(|view, _, _, cx| {
                            view.edit(
                                |editor| {
                                    editor.undo();
                                    Ok(())
                                },
                                cx,
                            );
                        })),
                    )
            })
    }
}
