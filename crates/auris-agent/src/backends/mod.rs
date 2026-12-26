//! Conversation runtimes. Provider-specific messages never cross the worker boundary.

use crate::*;
use std::path::Path;
pub(super) mod antigravity;
pub(super) mod claude;
pub(super) mod codex;
pub(super) mod opencode;

/// Most pictures one tool result carries into the transcript.
const RESULT_IMAGE_COUNT: usize = 4;
/// Largest base64 picture the transcript is handed; an inspection image is a few tens of KiB.
const RESULT_IMAGE_BYTES: usize = 4 << 20;

/// One picture in the form a `result` event carries it to the window:
/// `{"media_type": "image/png", "data": "<base64>"}`.
pub(crate) fn result_image(media_type: &str, data: &str) -> serde_json::Value {
    serde_json::json!({"media_type": media_type, "data": data})
}

/// The pictures in a tool result's content, whichever runtime reported it.
///
/// Accepts the Anthropic block (`source.data`, `source.media_type`), the MCP block (`data`,
/// `mimeType`) and ACP's wrapper around either (`{"type":"content","content":{…}}`). Anything
/// that is not a raster type a window can decode, or is too large to hold, is left out: the
/// picture is for the person reading the log, and the model already had it.
pub(crate) fn result_images(content: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut images = Vec::new();
    for part in content.as_array().into_iter().flatten() {
        let part = if part["type"] == "content" {
            &part["content"]
        } else {
            part
        };
        if part["type"] != "image" {
            continue;
        }
        let source = if part["source"].is_object() {
            &part["source"]
        } else {
            part
        };
        let Some(data) = source["data"].as_str() else {
            continue;
        };
        let media_type = source["media_type"]
            .as_str()
            .or_else(|| source["mimeType"].as_str())
            .unwrap_or_default();
        if data.is_empty()
            || data.len() > RESULT_IMAGE_BYTES
            || !matches!(
                media_type,
                "image/png" | "image/jpeg" | "image/gif" | "image/webp"
            )
        {
            continue;
        }
        images.push(result_image(media_type, data));
        if images.len() == RESULT_IMAGE_COUNT {
            break;
        }
    }
    images
}

fn native_project_directory(history: Option<&Path>) -> Option<&Path> {
    let history = history?;
    if history.file_name()? == ".auris-conversation.json" {
        return history.parent();
    }
    if history.file_name()? != "memory.json" {
        return None;
    }
    // Only project-local conversation stores identify a saved project. Recovery stores
    // remain private; unsaved conversations use the CLI's disposable working directory.
    let mut directory = history.parent()?.parent()?;
    for component in ["conversations", "agent", ".auris"] {
        if directory.file_name()? != component {
            return None;
        }
        directory = directory.parent()?;
    }
    Some(directory)
}

/// Whether a live conversation is given the CLI runtime's own shell and file tools.
///
/// Denying `cli_command` outright — a workshop composer's policy, or the user's own deny list —
/// starts the runtime without them, so the model is neither offered a shell nor told it has one.
/// Offering one and refusing it afterwards still costs the model a turn.
fn native_tools(prefs: &auris_session::AgentPreferences) -> bool {
    !prefs
        .policy
        .deny
        .iter()
        .any(|rule| rule == "*" || rule == "cli_command")
}

/// Whether a live CLI conversation inherits MCP servers configured in the host CLI.
fn inherit_cli_mcp(prefs: &auris_session::AgentPreferences) -> bool {
    prefs.inherit_cli_mcp
        && !prefs
            .policy
            .deny
            .iter()
            .any(|rule| rule == "*" || rule == "external_mcp")
}

/// Whether a live CLI conversation inherits skills installed in the host CLI.
fn inherit_cli_skills(prefs: &auris_session::AgentPreferences) -> bool {
    prefs.inherit_cli_skills
}

fn cli_preamble(prefs: &auris_session::AgentPreferences) -> String {
    let recovery = format!(
        "Tool errors are feedback, not task completion. After a recoverable argument or state error, inspect tool_help/current IDs, correct the call and continue the unfinished request. The configured allowance is up to {} failed attempts for the same tool and arguments; success resets that count. Failed calls do not consume the separate musical polishing budget. Preserve earlier successful edits, and never retry a permission refusal or cancellation.",
        prefs.tool_failure_limit()
    );
    let mut extras = String::new();
    if inherit_cli_mcp(prefs) {
        extras.push_str("\nHost CLI MCP servers are also available in this conversation. Edit the open song through Auris live MCP tools so unsaved changes and undo stay coherent; external MCP tool calls are outside Auris Undo and follow the user's approval policy.");
    }
    if inherit_cli_skills(prefs) {
        extras.push_str("\nHost CLI skills are also available in this conversation.");
    }
    if !native_tools(prefs) {
        return format!(
            "{}\n{recovery}\nOnly the Auris live tools{} are available: this conversation has no shell or file tools, so do not look for the auris CLI or the .auris file.{extras}",
            crate::live_system_prompt(prefs),
            if inherit_cli_mcp(prefs) || inherit_cli_skills(prefs) {
                " and inherited host CLI capabilities"
            } else {
                ""
            }
        );
    }
    format!(
        "{}\n{recovery}\nNative shell and file tools are available for the user's external-file and scripting tasks. Edit the open song through Auris live MCP tools so unsaved changes and undo stay coherent. Never rewrite its .auris file behind the window. External file writes and shell effects are durable and are not covered by Auris Undo. Request approvals when needed; never work around a refusal. Use explicit persistent paths for requested deliverables; temporary working files are removed when this conversation ends. Keep runtime discovery scoped to the project and dedicated runtime queries. For Python, prefer a project-local uv environment; Get-Command, uv python list --only-installed and uv python find locate executables without enumerating home or hidden configuration directories. Do not scan personal folders to find a runtime.{extras}",
        crate::live_system_prompt(prefs)
    )
}

/// Earlier conversation for a CLI worker that replaces an ephemeral conversation: a bounded
/// selection, not the transcript ([`memory::Memory::handoff`]).
fn memory_context(memory: &memory::Memory) -> String {
    memory.handoff()
}

/// The provider session a CLI backend resumes for this conversation, and what it is told first.
///
/// Only a saved project's own conversation is resumed: its folder is a stable working directory,
/// which Claude Code keys its sessions by, and its history is not a private recovery store.
pub(super) struct NativeResume {
    /// The backend's name in [`memory::Memory::native`].
    backend: &'static str,
    /// The session to resume, when one was saved.
    pub(super) previous: Option<String>,
    /// Whether the conversation may keep a provider session at all.
    pub(super) enabled: bool,
}

impl NativeResume {
    pub(super) fn new(backend: &'static str, memory: &memory::Memory, enabled: bool) -> Self {
        Self {
            backend,
            previous: enabled
                .then(|| {
                    memory
                        .native_thread(backend)
                        .map(|thread| thread.id.clone())
                })
                .flatten(),
            enabled,
        }
    }

    /// What the first request carries: only the missed turns when `resumed` is the saved
    /// session, otherwise the bounded selection of the whole conversation.
    pub(super) fn opening_context(&self, memory: &memory::Memory, resumed: Option<&str>) -> String {
        match (resumed, memory.native_thread(self.backend)) {
            (Some(id), Some(thread)) if thread.id == id => memory.delta_since(thread.seen),
            _ => memory_context(memory),
        }
    }

    /// Note, after a turn, that session `id` has seen the conversation so far.
    pub(super) fn record(&self, memory: &mut memory::Memory, id: Option<&str>) {
        match id {
            Some(id) if self.enabled => memory.record_native(self.backend, id),
            _ => memory.forget_native(self.backend),
        }
    }
}

/// A runtime owns the entire model/tool loop, not just a completion API client.
pub(crate) enum Backend {
    Rig(Options),
    Codex(auris_session::AgentPreferences),
    Claude(auris_session::AgentPreferences),
    OpenCode(auris_session::AgentPreferences),
    Antigravity(auris_session::AgentPreferences),
}

impl Backend {
    pub(crate) fn from_preferences(
        prefs: &auris_session::AgentPreferences,
    ) -> Result<Self, String> {
        match prefs.backend.as_str() {
            "" | "rig" => {
                let Command::Run(options) =
                    parse_command(&[], &|name| std::env::var(name).ok(), prefs)?
                else {
                    return Err("Expected agent settings".into());
                };
                Ok(Self::Rig(options))
            }
            "codex" => Ok(Self::Codex(prefs.clone())),
            "claude" => Ok(Self::Claude(prefs.clone())),
            "opencode" => Ok(Self::OpenCode(prefs.clone())),
            "antigravity" => Ok(Self::Antigravity(prefs.clone())),
            other => Err(format!("Unknown agent backend: {other}")),
        }
    }

    pub(crate) fn for_relay(
        prefs: &auris_session::AgentPreferences,
        credential: Option<String>,
    ) -> Result<Self, String> {
        if prefs.provider == "chatgpt" {
            let token = credential.ok_or("Sign in with ChatGPT to use this connection.")?;
            return Self::for_chatgpt(prefs, token);
        }
        Self::relay_options(prefs, credential, false).map(Self::Rig)
    }

    pub(crate) fn for_chatgpt(
        prefs: &auris_session::AgentPreferences,
        access_token: String,
    ) -> Result<Self, String> {
        chatgpt::options(prefs, access_token).map(Self::Rig)
    }

    pub(crate) fn relay_options(
        prefs: &auris_session::AgentPreferences,
        credential: Option<String>,
        listing: bool,
    ) -> Result<crate::Options, String> {
        if !matches!(prefs.backend.as_str(), "" | "rig") || prefs.provider != "openai" {
            return Err("The relay requires an OpenAI-compatible connection".into());
        }
        let endpoint = crate::relay_url(&prefs.url, credential.is_some())?;
        if credential
            .as_deref()
            .is_some_and(|key| key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()))
        {
            return Err(
                "The relay token must contain visible ASCII characters without spaces.".into(),
            );
        }
        let args = if listing {
            vec!["models".into()]
        } else {
            vec![]
        };
        let mut options = match parse_command(&args, &|_| None, prefs)? {
            Command::Run(options) | Command::Models(options) => options,
            _ => return Err("Expected agent settings".into()),
        };
        options.url = Some(endpoint.to_string());
        options.key = credential.map(Secret::from);
        options.relay = true;
        Ok(options)
    }

    pub(crate) async fn run(
        self,
        bridge: &Bridge,
        history_path: Option<PathBuf>,
        fresh: bool,
        history: Option<HistorySnapshot>,
        cancelled: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<(), String> {
        match self {
            Self::OpenCode(prefs) => {
                opencode::run(&prefs, bridge, history_path, fresh, history, cancelled).await
            }
            Self::Antigravity(prefs) => {
                antigravity::run(&prefs, bridge, history_path, fresh, history, cancelled).await
            }
            Self::Claude(prefs) => {
                claude::run(&prefs, bridge, history_path, fresh, history, cancelled).await
            }
            Self::Codex(prefs) => {
                codex::run(&prefs, bridge, history_path, fresh, history, cancelled).await
            }
            Self::Rig(mut options) => tokio::select! {
                biased;
                _ = cancelled => Ok(()),
                result = async {
                    let vision = runtime::preflight(&mut options).await?;
                    let hearing = runtime::hears(&options).await;
                    bridge.set_hearing(hearing);
                    let agent = build_for_worker(&options, Some(bridge.clone()), hearing)?;
                    bridge.set_vision(vision);
                    json_conversation(&agent, &options, bridge, history_path, fresh, history).await
                } => result,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_images_read_every_runtime_shape_and_skip_what_a_window_cannot_show() {
        let content = serde_json::json!([
            {"type":"text","text":"Mel power"},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":"QQ=="}},
            {"type":"image","data":"Qg==","mimeType":"image/jpeg"},
            {"type":"content","content":{"type":"image","data":"Qw==","mimeType":"image/webp"}},
            {"type":"image","data":"RA==","mimeType":"image/svg+xml"},
            {"type":"image","data":"","mimeType":"image/png"},
        ]);
        assert_eq!(
            result_images(&content),
            vec![
                result_image("image/png", "QQ=="),
                result_image("image/jpeg", "Qg=="),
                result_image("image/webp", "Qw=="),
            ]
        );
        assert!(result_images(&serde_json::json!("plain text")).is_empty());
        let many = serde_json::Value::Array(
            (0..9)
                .map(|_| serde_json::json!({"type":"image","data":"QQ==","mimeType":"image/png"}))
                .collect(),
        );
        assert_eq!(result_images(&many).len(), RESULT_IMAGE_COUNT);
    }

    #[test]
    fn native_project_directory_uses_the_project_outside_conversation_storage() {
        assert_eq!(
            native_project_directory(Some(Path::new(
                "Song/.auris/agent/conversations/id/memory.json"
            ))),
            Some(Path::new("Song"))
        );
    }

    #[test]
    fn native_project_directory_keeps_unsaved_recovery_storage_private() {
        assert_eq!(
            native_project_directory(Some(Path::new(
                "config/agent-recovery/workspace/id/memory.json"
            ))),
            None
        );
    }

    #[test]
    fn native_project_directory_supports_legacy_history_and_unsaved_scratch() {
        assert_eq!(
            native_project_directory(Some(Path::new("Song/.auris-conversation.json"))),
            Some(Path::new("Song"))
        );
        assert_eq!(native_project_directory(None), None);
    }
}
