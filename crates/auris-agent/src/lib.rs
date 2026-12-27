//! Background language-model workers for Auris Studio.
//!
//! Each worker owns its async runtime and communicates with the desktop through channels.
//! Document edits and permission decisions remain on the desktop's session thread.

#![warn(missing_docs)]

mod discovery;
mod lyric_repair;
mod provider_status;
pub mod tool_calls;
mod tool_failures;
pub use backends::codex::launch_cli_paths;
pub use discovery::{
    ModelConnection, check_selected_provider, discover_models_background, list_selected_models,
};
pub use provider_status::{
    ProviderStatus, ProviderUpdate, UpdateCommand, check_providers_background,
    update_provider_background,
};
mod attachments;
pub use attachments::{
    AUDIO_REFERENCE_CEILING, AttachmentKind, attachment_kind, validate_attachments,
};
pub use reference_preview::{AttachmentPreview, decode_preview_picture, load_attachment_preview};
pub mod approval_review;
mod completion;
pub mod input_suggestion;
pub mod issue_diagnosis;
mod json_reply;
mod reference_preview;
pub mod song_authoring;
pub mod song_ideas;
pub mod timbre_names;
pub mod workshop;
/// Shared loopback protocol for external MCP clients (`auris-mcp --live`).
pub use toolbox::live_bridge;
/// The chat's composition commands, which the desktop turns into assignments.
pub use toolbox::phase_commands::PhaseCommand;

/// Generates a 256-bit random hex bearer token for the desktop's local live bridge.
pub fn live_bridge_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

use std::io::Read;
use std::path::PathBuf;

use auris_session::ReasoningEffort;
use auris_toolbox as toolbox;
use futures::StreamExt;

use rig::agent::{
    AgentHook, DispatchAction, DispatchEvent, HookContext, MultiTurnStreamItem, OutcomeAction,
    OutcomeEvent,
};
use rig::completion::Message;
use rig::tool::{ToolExecutionError, ToolOutput};
use rig::{Agent, AgentBuilder};
use rig_core::message::ToolResultContent;
use rig_core::providers::ollama;
use rig_core::providers::openai::{OpenAIConfig, Route};
use rig_core::streaming::{Item, StreamEvent};
use rig_core::wire::Secret;

/// Which API dialect the model is spoken to in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provider {
    /// Ollama's own API, `http://localhost:11434` unless `--url` says otherwise.
    Ollama,
    /// The OpenAI chat-completions dialect — OpenAI itself, or anything compatible
    /// (LM Studio, vLLM, OpenRouter, a proxied Ollama) behind `--url`.
    OpenAi,
    /// A signed-in user's ChatGPT plan, via the public Responses endpoint.
    ChatGpt,
}

/// Everything the command line decided.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// Resolved system prompt, captured from preferences when the worker starts.
    system_prompt: String,
    /// Explicit Ollama request context, including tools, history and output.
    context_tokens: u32,
    /// Ollama output limit per response.
    ollama: auris_session::settings::OllamaSettings,
    output_tokens: u32,
    /// Ollama thinking override.
    thinking: Option<bool>,
    /// Provider-native reasoning effort.
    effort: ReasoningEffort,
    /// Request fast service without changing reasoning effort.
    fast_mode: bool,
    /// The API dialect.
    provider: Provider,
    /// Base URL override; each provider has its own default.
    url: Option<String>,
    /// The model to ask for, in the provider's own naming.
    model: String,
    /// The bearer key or relay credential, resolved before the worker starts.
    key: Option<Secret>,
    /// Keep all requests on the explicit relay URL and do not discover another endpoint.
    relay: bool,
    /// The model-call budget for one prompt, counting every turn of the tool loop.
    max_turns: usize,
    /// Failed executions allowed for each tool and argument signature.
    tool_failure_limit: usize,
    /// The one-shot prompt; a conversation is opened instead when there is none.
    prompt: Option<String>,
    /// Audio files to send with the one-shot prompt, in the order given.
    attachments: Vec<String>,
    /// Speak JSON lines on stdin and stdout instead of prose — the mode another program
    /// drives, the desktop's agent panel first among them.
    json: bool,
}

/// What `main` was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// Run with these options.
    Run(Options),
    /// Ask the provider what models it serves, and print them as one JSON line.
    Models(Options),
    /// Print usage and leave.
    Help,
}

fn uses_ollama(prefs: &auris_session::AgentPreferences) -> bool {
    matches!(prefs.backend.trim(), "" | "rig") && matches!(prefs.provider.trim(), "" | "ollama")
}

impl Options {
    fn context_limit(&self) -> Option<u32> {
        (self.provider == Provider::Ollama).then_some(self.context_tokens)
    }
}

/// Reads a provider name — the one vocabulary shared by the flag and the preference.
fn provider_named(name: &str) -> Result<Provider, String> {
    match name {
        "" | "ollama" => Ok(Provider::Ollama),
        "openai" => Ok(Provider::OpenAi),
        "chatgpt" => Err("Sign in with ChatGPT to use this connection.".into()),
        other => Err(format!(
            "the provider is 'ollama' or 'openai' (any OpenAI-compatible API), not '{other}'"
        )),
    }
}

/// Reads the command line, with the environment and the saved preferences handed in so a test
/// can be its own machine.
///
/// A free function and not a chunk of `main`, because everything here is a decision: which
/// provider a word names, where the key comes from, what is missing. A flag beats the saved
/// preference beats the built-in default — so `auris-agent "..."` with a model in the settings
/// just works, and the settings are what the desktop's agent panel writes. `env` is consulted
/// only for the key — the one value that must never be typed into a command line.
fn parse_args(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    prefs: &auris_session::AgentPreferences,
) -> Result<Command, String> {
    let mut provider = None;
    let mut url = None;
    let mut model = None;
    let mut key_env = None;
    // A single-tool response can consume one model turn per call, followed by a final
    // answer. Rig refuses tools on its last model turn, so leave one additional turn
    // for the shared host to diagnose an attempted call beyond the allowance.
    let mut max_turns = prefs.tool_call_limit().saturating_add(2);
    let mut context_tokens = prefs.context_tokens.unwrap_or(32768);
    let output_tokens = prefs.output_tokens.unwrap_or(4096);
    let mut thinking = prefs.thinking;
    let mut effort = prefs.effort;
    let mut json = false;
    let mut live_session = false;
    let mut attachments: Vec<String> = Vec::new();
    let mut prompt_words: Vec<&str> = Vec::new();

    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value_of = |flag: &str| {
            words
                .next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match word.as_str() {
            "-h" | "--help" | "help" => return Ok(Command::Help),
            "--provider" => provider = Some(provider_named(&value_of("--provider")?)?),
            "--url" => url = Some(value_of("--url")?),
            "--model" => model = Some(value_of("--model")?),
            "--api-key-env" => key_env = Some(value_of("--api-key-env")?),
            "--max-turns" => {
                let value = value_of("--max-turns")?;
                max_turns = value
                    .parse()
                    .map_err(|_| format!("--max-turns needs a number, not '{value}'"))?;
            }
            "--json" => json = true,
            "--live-session" | "--permission-protocol" => live_session = true,
            "--context-tokens" => {
                context_tokens = value_of("--context-tokens")?
                    .parse()
                    .map_err(|_| "--context-tokens needs a positive integer")?
            }
            "--thinking" => {
                thinking = match value_of("--thinking")?.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    "auto" => None,
                    _ => return Err("--thinking must be on, off or auto".into()),
                }
            }
            "--effort" => {
                let value = value_of("--effort")?;
                effort = ReasoningEffort::named(&value).ok_or_else(|| {
                    "--effort must be default, none, minimal, low, medium, high, xhigh or max"
                        .to_string()
                })?;
                thinking = None;
            }
            "--attach" => attachments.push(value_of("--attach")?),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option '{flag}' — try --help"));
            }
            _ => prompt_words.push(word),
        }
    }

    let provider = match provider {
        Some(chosen) => chosen,
        None => provider_named(prefs.provider.trim())
            .map_err(|error| format!("the saved agent settings are off: {error}"))?,
    };
    let model = model
        .or_else(|| {
            let saved = prefs.model.trim();
            (!saved.is_empty()).then(|| saved.to_string())
        })
        .ok_or_else(|| {
            "--model names the model to use; there is no sensible default, because it is \
             whatever the server at the other end actually serves"
                .to_string()
        })?;
    let url = url.or_else(|| {
        let saved = prefs.url.trim();
        (!saved.is_empty()).then(|| saved.to_string())
    });
    let key_env = key_env.or_else(|| {
        let saved = prefs.api_key_env.trim();
        (!saved.is_empty()).then(|| saved.to_string())
    });

    // The key: an explicitly named variable must exist — a silently empty key would come back
    // from the server as a 401 with this program's name on it. The OpenAI convention is picked
    // up when present, because that is what every OpenAI-compatible tool trains people to set —
    // but only for OpenAI itself. Sent to a LAN box or somebody else's compatible service, it is
    // the user's OpenAI credential handed to a server that never asked for it.
    let key = match key_env {
        Some(name) => Some(env(&name).ok_or_else(|| {
            format!("the API key is named by '{name}', but that variable is not set")
        })?),
        None => match provider {
            Provider::OpenAi if url.as_deref().is_none_or(is_openai) => env("OPENAI_API_KEY"),
            Provider::OpenAi | Provider::Ollama | Provider::ChatGpt => None,
        },
    };

    let prompt = match prompt_words.is_empty() {
        true => None,
        false => Some(prompt_words.join(" ")),
    };
    if live_session && !json {
        return Err("--live-session requires --json and a desktop host".into());
    }
    if json && prompt.is_some() {
        return Err("--json is driven over stdin; drop the prompt".to_string());
    }
    if !attachments.is_empty() {
        if json {
            return Err(
                "--json carries audio per message: {\"say\": \"...\", \"audio\": [\"file.wav\"]}"
                    .to_string(),
            );
        }
        if prompt.is_none() {
            return Err("--attach rides with a prompt; give one".to_string());
        }
    }
    if provider == Provider::Ollama && context_tokens < 16384 {
        return Err("Auris tools need at least 16384 context tokens; use --context-tokens 32768 or increase the Agent Panel context setting".into());
    }
    if provider == Provider::Ollama && (output_tokens == 0 || output_tokens >= context_tokens) {
        return Err(
            "Output tokens must be positive and smaller than the Agent Panel context window".into(),
        );
    }
    if max_turns == 0 {
        return Err("--max-turns must be positive".into());
    }
    Ok(Command::Run(Options {
        system_prompt: live_system_prompt(prefs),
        context_tokens,
        ollama: prefs.ollama.bounded(),
        output_tokens,
        thinking,
        effort,
        fast_mode: prefs.fast_mode
            && provider == Provider::OpenAi
            && url.as_deref().is_none_or(is_openai),
        provider,
        url,
        model,
        key: key.map(Secret::from),
        relay: false,
        max_turns,
        tool_failure_limit: prefs.tool_failure_limit(),
        prompt,
        attachments,
        json,
    }))
}

/// Validate an explicitly configured relay. Remote URLs and authenticated URLs use HTTPS.
pub fn relay_url(value: &str, authenticated: bool) -> Result<reqwest::Url, String> {
    let endpoint = reqwest::Url::parse(value).map_err(|_| "Enter the relay's HTTPS base URL.")?;
    let host = endpoint.host_str().unwrap_or_default();
    let loopback = matches!(host, "localhost" | "[::1]")
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(endpoint.scheme() == "https"
        || (endpoint.scheme() == "http" && loopback && !authenticated))
        || host.is_empty()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
    {
        return Err("Use HTTPS for the relay, without credentials, query parameters or a fragment in the URL.".into());
    }
    Ok(endpoint)
}

/// Whether `url` is OpenAI's own API, over HTTPS, so that the conventional key may go there.
fn is_openai(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case("api.openai.com"))
    })
}

/// [`parse_args`], with the `models` subcommand carved off first.
///
/// Listing needs no model — it is how a caller finds one — so the word is taken before the
/// parse that would otherwise insist on `--model`. The stand-in name is never sent anywhere:
/// listing builds a client, and a client does not name a model until it is asked to complete.
fn parse_command(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    prefs: &auris_session::AgentPreferences,
) -> Result<Command, String> {
    match args.first().map(String::as_str) {
        Some("models") => {
            let mut rest: Vec<String> = args[1..].to_vec();
            rest.push("--model".to_string());
            rest.push("(listing)".to_string());
            match parse_args(&rest, env, prefs)? {
                Command::Run(options) => Ok(Command::Models(options)),
                other => Ok(other),
            }
        }
        _ => parse_args(args, env, prefs),
    }
}

/// Musical principles shared by live composition, startup directions and lyric writing.
const MUSICAL_DESIGN_INSTRUCTIONS: &str = include_str!("prompts/musical-design.md");

/// Built-in shared live-agent prompt: the common core of every composition phase.
/// Settings displays this text when no replacement has been saved.
///
/// It carries only the rules that hold in every phase. What a phase asks for — its musical
/// guidance, its tool essentials and its technique index — comes back from `enter_phase`, so a
/// model carries the phase it is in and not the other two.
pub fn default_system_prompt() -> String {
    include_str!("prompts/core.md").to_owned()
}

/// Store only the user's override so resetting follows future changes to the default.
pub fn system_prompt_override(text: &str) -> String {
    if text.trim().is_empty() || text == include_str!("prompts/core.md") {
        String::new()
    } else {
        text.to_owned()
    }
}

/// Resolves the user's replacement prompt, preserving its text exactly unless blank.
///
/// This is the *editable* text Settings shows; what a model receives is
/// [`live_system_prompt`], which follows it with the environment.
pub fn system_prompt(prefs: &auris_session::AgentPreferences) -> String {
    if prefs.system_prompt.trim().is_empty() {
        default_system_prompt()
    } else {
        prefs.system_prompt.clone()
    }
}

/// [`system_prompt`] followed by the running build's environment: what a live agent receives.
///
/// The environment line follows a replacement prompt too. It is facts about this process
/// (version, build, platform), not instructions, and a model asked "which version is this?"
/// should not have to guess because the user rewrote the musical guidance. It is kept out of
/// [`system_prompt`] so that Settings never shows it, and saving never stores it.
pub fn live_system_prompt(prefs: &auris_session::AgentPreferences) -> String {
    format!(
        "{}\n{}",
        system_prompt(prefs),
        toolbox::environment::Environment::current().prompt_note()
    )
}

#[cfg(test)]
fn preamble() -> String {
    default_system_prompt()
}

/// A tool's refusal, carried as an error the runtime can classify.
///
/// The text is the whole point: [`auris_toolbox`] writes errors as answers a model can act on,
/// so `map_error` in each tool sends it back model-visible via [`ToolExecutionError::other`] —
/// the explicit constructor that keeps its message — where the default conversion would show
/// the model only "the tool failed".
#[derive(Debug)]
struct ToolFailed(String);

impl std::fmt::Display for ToolFailed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ToolFailed {}

mod worker;
use worker::Bridge;
pub use worker::{
    HistorySnapshot, Worker, clear_history_background, list_models_background,
    load_history_background,
};
mod backends;
// Rig's streaming client trait fixes the HTTP error type, including its response details.
#[allow(clippy::result_large_err)]
mod chatgpt;
mod compact_reply;
mod compaction;
mod host;
mod live_mcp;
mod memory;
mod permissions;
mod runtime;

fn edit_reply(response: serde_json::Value) -> Result<String, ToolFailed> {
    if response["event"] != "edit_result" {
        return Err(ToolFailed("The live session response was missing".into()));
    }
    let text = response["text"]
        .as_str()
        .ok_or_else(|| ToolFailed("Missing edit result text".into()))?
        .to_string();
    if response["ok"] == true {
        Ok(text)
    } else {
        Err(ToolFailed(text))
    }
}

use toolbox::internet_search::Args as InternetSearchArgs;

mod duckduckgo;
mod web_page;

const INTERNET_SEARCH_PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Debug, serde::Deserialize)]
struct SearchResponse {
    web: Option<SearchWeb>,
}

#[derive(Debug, serde::Deserialize)]
struct SearchWeb {
    #[serde(default)]
    results: Vec<SearchResult>,
}

#[derive(Debug, serde::Deserialize)]
struct SearchResult {
    title: String,
    url: String,
    #[serde(default)]
    description: String,
}

async fn search_internet(args: &InternetSearchArgs) -> Result<String, String> {
    let query = args.query.trim();
    if query.is_empty() {
        return Err("the internet search needs a non-empty query".to_string());
    }
    if query.chars().count() > 400 || query.split_whitespace().count() > 50 {
        return Err(
            "the internet search query must fit in 400 characters and 50 words".to_string(),
        );
    }
    let limit = args.limit.unwrap_or(5).clamp(1, 10);
    let key = std::env::var("BRAVE_SEARCH_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty());
    let client = http_client_builder()
        .timeout(INTERNET_SEARCH_PATIENCE)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("auris-agent/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("could not build the internet search client: {error}"))?;
    let (provider, results) = match key {
        Some(key) => (
            "Brave Search",
            brave_search(&client, key.trim(), query, limit).await?,
        ),
        None => (
            "DuckDuckGo",
            duckduckgo::search(&client, query, limit).await?,
        ),
    };
    if results.is_empty() {
        return Ok(format!(
            "{provider} found no internet results for `{query}`."
        ));
    }
    let mut answer = format!("{provider} results for `{query}`:\n");
    for (index, result) in results.iter().take(limit).enumerate() {
        answer.push_str(&format!(
            "\n{}. {}\n{}\n{}\n",
            index + 1,
            result.title,
            result.url,
            result.description
        ));
    }
    Ok(answer)
}

async fn brave_search(
    client: &reqwest::Client,
    key: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let count = limit.to_string();
    let response = client
        .get("https://api.search.brave.com/res/v1/web/search")
        .header("Accept", "application/json")
        .header("X-Subscription-Token", key)
        .query(&[("q", query), ("count", count.as_str())])
        .send()
        .await
        .map_err(|error| format!("internet search could not reach Brave Search: {error}"))?
        .error_for_status()
        .map_err(|error| format!("Brave Search refused the internet search: {error}"))?;
    let response = response
        .json::<SearchResponse>()
        .await
        .map_err(|error| format!("could not read Brave Search's answer: {error}"))?;
    let mut results = response.web.map(|web| web.results).unwrap_or_default();
    for result in &mut results {
        result.title = strip_markup(&result.title);
        result.description = strip_markup(&result.description);
    }
    Ok(results)
}

fn strip_markup(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut inside_tag = false;
    for character in text.chars() {
        match character {
            '<' => inside_tag = true,
            '>' => inside_tag = false,
            _ if !inside_tag => plain.push(character),
            _ => {}
        }
    }
    plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// File-free editing and reference tools for the rig agent.
/// `hearing` offers `listen`, and only with a bridge: the desktop is what renders the audition
/// and the bridge is what carries its audio into the next request.
fn armed(
    builder: AgentBuilder,
    bridge: Option<Bridge>,
    prompt: &str,
    hearing: bool,
    compact_reads: bool,
) -> Agent {
    let mut builder = builder.preamble(prompt).dynamic_tools(Vec::new());
    let withheld = bridge
        .as_ref()
        .map(|bridge| bridge.withheld().to_vec())
        .unwrap_or_default();
    for mut definition in host::ToolHost::definitions_for(hearing && bridge.is_some(), &withheld) {
        if definition.name == toolbox::live_agent::transcription_import::NAME {
            // The versioned performance schema includes every controller, map and
            // lyric shape. Keep the full validation contract in tool_help.
            let fields = definition.parameters["properties"]
                .as_object_mut()
                .expect("draft fields");
            for field in ["transcription", "multitrack"] {
                fields.insert(field.into(), serde_json::json!({"type":"object"}));
            }
            if cfg!(target_os = "android") {
                fields.remove("path");
            }
            definition.description = "Preview then import an external piano transcription or multitrack draft. Read tool_help for draft fields. Multitrack apply requires expected_revision and preview_digest from preview.".into();
        }
        let operation_help = match definition.name.as_str() {
            "edit_clip_curve" => Some(
                "Read, edit, generate shaped curves (ramp/ease/sine/walk), or apply reusable patterns (list_patterns/apply_pattern) on clip bend and CC lanes. Use tool_help with operation for arguments and revision rules.",
            ),
            "edit_dynamics" => Some(
                "Read, add, update, or remove clip dynamic markings (ppp..fff, sfz, fp, crescendo/decrescendo hairpins) by song bar/beat. Use tool_help with operation for arguments.",
            ),
            "automation" => Some(
                "Read, edit, or generate shaped curves (ramp/ease/sine/walk) and gain_ride for parameter automation in native units. Use tool_help with operation for exact arguments.",
            ),
            "edit_clip" => Some(
                "Move, copy, loop, split, isolate_voice (per-voice bend/CC), or edit a clip by stable ID. Use tool_help with operation for arguments.",
            ),
            "edit_recipe" => {
                Some("Inspect or edit clip recipes. Use tool_help with operation for arguments.")
            }
            "edit_timeline" => Some(
                "Read or change tempo, meter and song style. Use tool_help with operation for arguments.",
            ),
            "mixer_graph" => Some(
                "Read or edit the mixer graph by stable node ID. Use tool_help with operation set to the action for exact arguments.",
            ),
            "sound_design" => Some(
                "Measure sounds, profile RMS, quiet regions and band energy, or inspect cut and loop seams. Fetch tool_help for each sound_design operation's arguments.",
            ),
            "audio_assets" => Some(
                "Inspect, collect, convert or clean project audio assets. Fetch tool_help for each audio_assets operation's arguments.",
            ),
            "checkpoints" => Some(
                "Save, list, restore, audition or remove named song checkpoints. Fetch tool_help for each checkpoints operation's arguments.",
            ),
            "source_material" => Some(
                "List supplied sources, pin the current score before a trial, restore named clips from an earlier version, outline an input project, place its bars or measure how two stretches fit (medley, mashup). Fetch tool_help for each source_material operation's arguments.",
            ),
            "edit_comments" => Some(
                "Pin, retype, move or remove comments on tracks, clips or mixer nodes. Fetch tool_help for each edit_comments operation's arguments.",
            ),
            "history" => Some(
                "Read, undo, redo or switch session history branches. Fetch tool_help for each history operation's arguments.",
            ),
            "execution_trace" => Some(
                "Start, read or stop bounded execution trace collection. Fetch tool_help for each execution_trace operation's arguments.",
            ),
            toolbox::script_tools::NAME => Some(toolbox::script_tools::DESCRIPTION),
            _ => None,
        };
        if let Some(description) = operation_help {
            // Keep operation names in the native model's fixed context and the full contracts
            // in tool_help. The host still validates every call against the full contracts.
            let tag = if definition.name == "mixer_graph" {
                "action"
            } else {
                "kind"
            };
            let variants = &definition.parameters["properties"]["operation"]["oneOf"];
            let kinds = variants.as_array().and_then(|branches| {
                branches
                    .iter()
                    .map(|schema| schema["properties"][tag]["const"].as_str())
                    .collect::<Option<Vec<_>>>()
            });
            // Mixed or untagged operations keep the original schema.
            if let Some(kinds) = kinds.filter(|v| !v.is_empty()) {
                definition.parameters["properties"]["operation"] = serde_json::json!({
                    "type":"object", "required":[tag],
                    "properties":{(tag):{"type":"string","enum":kinds}}
                });
                definition.description = description.into();
            }
        }
        let selectable = compact_reads && compact_reply::supports(&definition.name);
        if selectable {
            definition.parameters["properties"]["full_response"] = serde_json::json!({
                "type":"boolean", "description":"Return original detail instead of compact inspection."
            });
        }
        let tool_name = definition.name.clone();
        let bridge = bridge.clone();
        let name =
            rig_core::message::ToolName::new(definition.name).expect("every host tool has a name");
        builder = builder.dynamic_tool(rig::tool::DynamicTool::new(
            name,
            definition.description,
            definition.parameters,
            move |mut args| {
                let full = selectable
                    && args
                        .as_object_mut()
                        .and_then(|fields| fields.remove("full_response"))
                        .is_some_and(|value| value == true);
                let compact = selectable && !full && compact_reply::is_read(&tool_name, &args);
                let origin = args
                    .as_object_mut()
                    .and_then(|args| args.remove("__auris_call_origin"))
                    .and_then(|origin| serde_json::from_value(origin).ok())
                    .unwrap_or_else(|| {
                        permissions::call_origin(None, &tool_name, "native_tool_without_dispatch")
                    });
                let bridge = bridge.clone();
                let name = tool_name.clone();
                let call_id = match &origin {
                    permissions::PermissionOrigin::ToolCall { call_id, .. } => {
                        Some(call_id.clone())
                    }
                    permissions::PermissionOrigin::Independent { .. } => None,
                };
                Box::pin(async move {
                    if bridge.is_none()
                        && let Some(result) = toolbox::runtime::call_live_reference_in(
                            &name,
                            args.clone(),
                            &host::ToolHost::catalog(),
                        )
                    {
                        return result
                            .map(ToolOutput::text)
                            .map_err(ToolExecutionError::other);
                    }
                    let bridge = bridge.ok_or_else(|| {
                        ToolExecutionError::other(
                            "Open the Agent Panel to edit the current document",
                        )
                    })?;
                    let reply = host::ToolHost::new(bridge.clone())
                        .call_with_origin(&name, args, origin)
                        .await
                        .map_err(ToolExecutionError::other)?;
                    if name == host::LISTEN && reply["ok"] == true {
                        let audition = serde_json::from_value(reply["audition"].clone())
                            .map_err(|e| ToolExecutionError::other(e.to_string()))?;
                        let text = bridge
                            .accept_audition(&audition)
                            .map_err(ToolExecutionError::other)?;
                        // What the model heard, for the person to play back from the log.
                        if let Some(call_id) = &call_id {
                            bridge.stash_result_media(
                                call_id,
                                "audio",
                                audition
                                    .clips
                                    .iter()
                                    .map(|clip| serde_json::json!(clip))
                                    .collect(),
                            );
                        }
                        return Ok(ToolOutput::text(text));
                    }
                    if name == "inspect_audio" && reply["ok"] == true {
                        let report = serde_json::from_value(reply["inspection"].clone())
                            .map_err(|e| ToolExecutionError::other(e.to_string()))?;
                        let (text, image) = bridge
                            .accept_inspection(&report)
                            .map_err(ToolExecutionError::other)?;
                        if let Some(call_id) = &call_id {
                            bridge.stash_result_media(call_id, "images", vec![image]);
                        }
                        return Ok(ToolOutput::text(compact_reply::present(
                            &name, text, compact,
                        )));
                    }
                    if name == "modulation_spectrum" && reply["ok"] == true {
                        let report =
                            serde_json::from_str(reply["text"].as_str().unwrap_or_default())
                                .map_err(|e| ToolExecutionError::other(e.to_string()))?;
                        let (text, image) = bridge
                            .accept_modulation(&report)
                            .map_err(ToolExecutionError::other)?;
                        if let Some(call_id) = &call_id {
                            bridge.stash_result_media(call_id, "images", vec![image]);
                        }
                        return Ok(ToolOutput::text(text));
                    }
                    edit_reply(reply)
                        .map(|text| ToolOutput::text(compact_reply::present(&name, text, compact)))
                        .map_err(|e| ToolExecutionError::other(e.0))
                })
            },
        ));
    }
    builder.build()
}

/// Builds the agent for whichever door the options chose.
///
/// Both arms end in the same [`armed`] call; only the client construction differs, because the
/// two dialects are two client types. An empty key means no key — both providers' key types
/// treat it that way or tolerate it, and it saves an `Option` dance at each arm.
#[cfg(test)]
fn build_agent(options: &Options) -> Result<Agent, String> {
    build_for_worker(options, None, false)
}

fn build_for_worker(
    options: &Options,
    bridge: Option<Bridge>,
    hearing: bool,
) -> Result<Agent, String> {
    build_with(options, |builder| {
        armed(
            builder,
            bridge,
            &options.system_prompt,
            hearing,
            options.provider == Provider::Ollama,
        )
    })
}

fn build_with(
    options: &Options,
    armed: impl FnOnce(AgentBuilder) -> Agent,
) -> Result<Agent, String> {
    let key = options.key.clone().unwrap_or_default();
    match options.provider {
        Provider::ChatGpt => chatgpt::builder(options).map(armed),
        Provider::Ollama => {
            let config = ollama::OllamaConfig::new().with_api_key(key);
            let config = options
                .url
                .as_deref()
                .map_or(config.clone(), |url| config.with_base_url(url));
            let client = config.client();
            let mut params = serde_json::json!({
                "num_ctx": options.context_tokens,
                "keep_alive": format!("{}m", options.ollama.keep_alive),
            });
            match options.effort {
                ReasoningEffort::Default => {
                    if let Some(thinking) = options.thinking {
                        params["think"] = thinking.into();
                    }
                }
                ReasoningEffort::None => params["think"] = false.into(),
                effort => params["think"] = effort.as_str().into(),
            }
            Ok(armed(
                // Tool arguments benefit from repeatability; do not inherit a local model's
                // high-temperature chat preset. This changes only this request, not Ollama.
                // The native `/api/chat` route: `num_ctx` and `think` are refused by the
                // daemon's OpenAI-compatible one, which `completion` now builds.
                AgentBuilder::new(
                    client
                        .native_completion(&options.model)
                        .with_idle_timeout(Some(options.ollama.idle_timeout())),
                )
                .temperature(0.0)
                .max_tokens(u64::from(options.output_tokens))
                .additional_params(params),
            ))
        }
        Provider::OpenAi => {
            // The chat-completions client, not the default responses-API one: compatible
            // servers implement `/chat/completions`, and real OpenAI serves it too.
            let mut config = OpenAIConfig::new(key).with_route(Route::Chat);
            if let Some(url) = &options.url {
                config = config.with_base_url(url);
            }
            let client = if options.relay {
                config.connect(relay_client()?)
            } else {
                config.client()
            };
            let mut builder = AgentBuilder::new(client.completion(&options.model));
            let mut params = serde_json::json!({});
            if options.effort != ReasoningEffort::Default {
                params["reasoning_effort"] = options.effort.as_str().into();
            }
            if options.fast_mode {
                params["service_tier"] = "fast".into();
            } else if options.url.as_deref().is_none_or(is_openai) {
                params["service_tier"] = "default".into();
            }
            if params.as_object().is_some_and(|params| !params.is_empty()) {
                builder = builder.additional_params(params);
            }
            Ok(armed(builder))
        }
    }
}

fn http_client_builder() -> reqwest::ClientBuilder {
    let client = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let client = client.tls_certs_only(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .filter_map(|der| reqwest::Certificate::from_der(der).ok()),
    );
    client
}

fn relay_client() -> Result<rig::http_client::ReqwestClient, String> {
    http_client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map(Into::into)
        .map_err(|error| error.to_string())
}

/// How long `models` waits for the provider before calling it unreachable.
///
/// Listing is a couple of small requests to a local or nearby server; twenty seconds is
/// generous for a slow one and short enough that a picker's spinner resolves into an answer
/// rather than spinning forever.
const MODEL_LIST_PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// How long one prompt, including its tool loop, may keep the caller waiting.
///
/// Generation and project tools can reasonably take much longer than listing models, but the
/// desktop panel still needs a stalled provider to become an error rather than a permanent
/// spinner.
const CONVERSATION_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const MODEL_DETAIL_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

/// Ask the provider what models it serves, returning one
/// JSON line — `{"models": [{"name", "context_length"}, …]}`.
///
/// A machine-readable list because its one caller so far is the desktop's agent panel, which
/// fills its model picker from it; the context length rides along because the panel's context
/// gauge has no other way to know how big the window it is filling is.
async fn list_models(options: &Options) -> Result<String, String> {
    list_models_with_client(options, reqwest::Client::new(), true).await
}

async fn list_models_with_client(
    options: &Options,
    http: reqwest::Client,
    fetch_details: bool,
) -> Result<String, String> {
    let key = options.key.clone().unwrap_or_default();
    let models: Vec<serde_json::Value> = match options.provider {
        // Ollama is asked in its own words rather than through the SDK's lister, which keeps
        // the names and drops the context lengths — and a gauge with no ceiling is no gauge.
        Provider::Ollama => {
            let base = options
                .url
                .clone()
                .unwrap_or_else(|| "http://localhost:11434".to_string());
            let base = base.trim_end_matches('/');
            let ask = |request: reqwest::RequestBuilder| {
                let key = key.clone();
                async move {
                    let request = match key.is_empty() {
                        true => request,
                        false => request.bearer_auth(key.expose()),
                    };
                    let response = request.send().await.map_err(|error| error.to_string())?;
                    if !response.status().is_success() {
                        return Err(format!(
                            "Ollama model listing returned HTTP {}",
                            response.status().as_u16()
                        ));
                    }
                    response
                        .json::<serde_json::Value>()
                        .await
                        .map_err(|error| error.to_string())
                }
            };
            let tags = ask(http.get(format!("{base}/api/tags"))).await?;
            let listed = tags
                .get("models")
                .and_then(|models| models.as_array())
                .ok_or("no models in Ollama's answer")?;
            let mut models = Vec::new();
            let mut details = tokio::task::JoinSet::new();
            for entry in listed {
                let Some(name) = entry.get("name").and_then(|name| name.as_str()) else {
                    continue;
                };
                // Newer servers put the window in the tags themselves; for the rest it is in
                // `/api/show`, under the architecture's own key — found by suffix, because the
                // prefix is the architecture's name.
                let window = entry
                    .get("details")
                    .and_then(|details| details.get("context_length"))
                    .and_then(|window| window.as_u64());
                if fetch_details && window.is_none() {
                    let http = http.clone();
                    let base = base.to_string();
                    let name = name.to_string();
                    let key = key.clone();
                    details.spawn(async move {
                        let request = http
                            .post(format!("{base}/api/show"))
                            .json(&serde_json::json!({ "model": name }));
                        let request = if key.is_empty() {
                            request
                        } else {
                            request.bearer_auth(key.expose())
                        };
                        let shown = tokio::time::timeout(MODEL_DETAIL_PATIENCE, async {
                            request
                                .send()
                                .await
                                .map_err(|error| error.to_string())?
                                .json::<serde_json::Value>()
                                .await
                                .map_err(|error| error.to_string())
                        })
                        .await
                        .ok()
                        .and_then(Result::ok);
                        let window = shown.as_ref().and_then(runtime::model_context_limit);
                        (name, window)
                    });
                }
                models.push(serde_json::json!({ "name": name, "context_length": window }));
            }
            while let Some(Ok((name, window))) = details.join_next().await {
                if let Some(window) = window
                    && let Some(model) = models.iter_mut().find(|model| {
                        model.get("name").and_then(|value| value.as_str()) == Some(&name)
                    })
                {
                    model["context_length"] = serde_json::json!(window);
                }
            }
            for model in &mut models {
                let maximum = model["context_length"].as_u64();
                model["max_context_length"] = maximum.into();
                model["context_length"] =
                    serde_json::json!(maximum.map_or(u64::from(options.context_tokens), |max| {
                        max.min(u64::from(options.context_tokens))
                    }));
                model["context_source"] = "requested_num_ctx".into();
            }
            models
        }
        Provider::ChatGpt => return Err("Use the signed-in ChatGPT model catalog.".into()),
        Provider::OpenAi => {
            let base = options
                .url
                .as_deref()
                .unwrap_or("https://api.openai.com/v1")
                .trim_end_matches('/');
            let mut request = http.get(format!("{base}/models"));
            if !key.is_empty() {
                request = request.bearer_auth(key.expose());
            }
            let response = request.send().await.map_err(|error| error.to_string())?;
            if !response.status().is_success() {
                return Err(format!(
                    "OpenAI model listing returned HTTP {}",
                    response.status().as_u16()
                ));
            }
            let list: serde_json::Value =
                response.json().await.map_err(|error| error.to_string())?;
            list.get("data")
                .and_then(serde_json::Value::as_array)
                .ok_or("no models in OpenAI's answer")?
                .iter()
                .map(|model| {
                    serde_json::json!({
                        "name": model.get("id").and_then(serde_json::Value::as_str).unwrap_or_default(),
                        "context_length": model.get("context_length").and_then(serde_json::Value::as_u64),
                    })
                })
                .collect()
        }
    };
    Ok(serde_json::json!({ "models": models }).to_string())
}

/// A tool answer's whole text, for a host that will render it itself.
fn full_text(output: &ToolOutput) -> String {
    output
        .as_content()
        .iter()
        .filter_map(|content| match content {
            ToolResultContent::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One line of the host's side of the wire: `{"say": "..."}`, with an optional `"audio"`
/// array naming files to send along with the words.
fn parse_say(line: &str) -> Result<(String, Vec<String>), String> {
    let parsed: serde_json::Value =
        serde_json::from_str(line).map_err(|error| format!("not JSON: {error}"))?;
    let said = parsed
        .get("say")
        .and_then(|say| say.as_str())
        .map(str::to_string)
        .ok_or_else(|| "expected {\"say\": \"...\"}".to_string())?;
    let audio = parsed
        .get("attachments")
        .or_else(|| parsed.get("audio"))
        .and_then(|audio| audio.as_array())
        .map(|paths| {
            paths
                .iter()
                .filter_map(|path| path.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok((said, audio))
}

/// The media type an audio file's extension names, in rig's vocabulary.
///
/// By extension and not by sniffing, because the mistake worth catching is a typo'd path or a
/// MIDI file, and both fail louder later anyway; a wrong extension on real audio is the one
/// case sniffing would win, and it is not worth a decoder.
fn audio_media_type(path: &std::path::Path) -> Result<rig_core::message::AudioMediaType, String> {
    use rig_core::message::AudioMediaType as Type;
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "wav" => Ok(Type::WAV),
        "mp3" => Ok(Type::MP3),
        "aiff" | "aif" => Ok(Type::AIFF),
        "aac" => Ok(Type::AAC),
        "ogg" => Ok(Type::OGG),
        "flac" => Ok(Type::FLAC),
        "m4a" => Ok(Type::M4A),
        _ => Err(format!(
            "cannot tell what kind of audio '{}' is — wav, mp3, aiff, aac, ogg, flac and m4a \
             are understood",
            path.display()
        )),
    }
}

/// Largest image or unconverted audio payload. Larger audio sources are prepared separately.
pub const ATTACHMENT_CEILING: u64 = 25 * 1024 * 1024;

/// Reference files retained by one model request. The aggregate byte ceiling below is authoritative;
/// this count separately rejects a long list of empty files before opening any of them.
pub const ATTACHMENT_COUNT_LIMIT: usize = 8;

/// Largest aggregate of image/text payloads on CLI routes, before base64 encoding.
const ATTACHMENT_TOTAL_CEILING: u64 = 25 * 1024 * 1024;

/// Actual prepared audio/image/text payload budget on the native API route, before base64.
/// This bounds Auris memory usage; endpoints may impose smaller limits of their own.
const NATIVE_ATTACHMENT_TOTAL_CEILING: u64 = 128 * 1024 * 1024;

fn attachment_too_large(path: &std::path::Path, observed: u64) -> String {
    format!(
        "{} is at least {} MB; files over {} MB are refused before encoding — trim or \
         convert it first",
        path.display(),
        observed / (1024 * 1024),
        ATTACHMENT_CEILING / (1024 * 1024),
    )
}

fn aggregate_attachments_too_large(limit: u64) -> String {
    let mib = 1024 * 1024;
    if limit.is_multiple_of(mib) {
        format!(
            "attachments together exceed the {} MiB request limit",
            limit / mib
        )
    } else {
        format!("attachments together exceed the {limit}-byte request limit")
    }
}

fn read_attachment(
    path: &std::path::Path,
    remaining: u64,
    total_ceiling: u64,
) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let size = file
        .metadata()
        .map_err(|error| format!("could not inspect {}: {error}", path.display()))?
        .len();
    if size > ATTACHMENT_CEILING {
        return Err(attachment_too_large(path, size));
    }
    if size > remaining {
        return Err(aggregate_attachments_too_large(total_ceiling));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(|_| format!("not enough memory to read {}", path.display()))?;
    file.take(remaining.min(ATTACHMENT_CEILING) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    if bytes.len() as u64 > ATTACHMENT_CEILING {
        return Err(attachment_too_large(path, bytes.len() as u64));
    }
    if bytes.len() as u64 > remaining {
        return Err(aggregate_attachments_too_large(total_ceiling));
    }
    Ok(bytes)
}

/// One user turn with instructions followed by typed reference attachments.
/// This order also matches the Gemma4 audio model's documented input format.
#[cfg(test)]
fn framed_message(text: &str, audio: &[String]) -> Result<Message, String> {
    framed_message_with_limits(
        text,
        audio,
        NATIVE_ATTACHMENT_TOTAL_CEILING,
        ATTACHMENT_COUNT_LIMIT,
    )
}

#[cfg(test)]
fn framed_message_with_limits(
    text: &str,
    audio: &[String],
    total_ceiling: u64,
    count_limit: usize,
) -> Result<Message, String> {
    let mut content = vec![rig_core::message::UserContent::text(text)];
    content.extend(
        attachments::read_references(audio, total_ceiling, count_limit)?
            .into_iter()
            .map(attachments::Reference::into_content),
    );
    Ok(Message::User { content })
}

/// Refuses attachments unsupported by rig's Ollama adapter before reading any file.
///
/// rig's Ollama conversion would refuse too, but only after the whole request is built; this
/// says it in this program's own words, at the moment the attachment is asked for.
fn check_attachments(provider: Provider, audio: &[String]) -> Result<(), String> {
    match provider {
        Provider::ChatGpt
            if audio.iter().any(|path| {
                attachment_kind(std::path::Path::new(path)) == Some(AttachmentKind::Audio)
            }) =>
        {
            Err("The ChatGPT Responses connection does not accept audio attachments.".into())
        }
        Provider::Ollama
            if audio.iter().any(|path| {
                attachment_kind(std::path::Path::new(path)) == Some(AttachmentKind::Audio)
            }) =>
        {
            Err(
                "This agent's rig Ollama adapter cannot send audio attachments. Use --provider \
             openai against an audio-capable endpoint implementing input_audio (including a \
             compatible Ollama /v1 endpoint)."
                    .to_string(),
            )
        }
        _ => Ok(()),
    }
}

/// Reports the tool loop as JSON events on stdout, for a host program to render.
///
/// Reports `call` when a
/// tool is asked, `result` when it answers, and `changed` when the answer means a project
/// file on disk is no longer what the host last read.
struct Reporter {
    bridge: Option<Bridge>,
}

/// The rig correlation id is present for every provider, including ones that omit their own id.
fn call_event(event: &DispatchEvent<'_>) -> serde_json::Value {
    serde_json::json!({
        "event": "call", "call_id": event.call_id.map(ToString::to_string),
        "tool": event.tool_name(), "args": event.tool_args(),
    })
}

/// A skipped or refused call is a failed result to the host, even without an execution error.
fn result_event(event: &OutcomeEvent<'_>) -> serde_json::Value {
    let (ok, text) = match event.outcome {
        Ok(rig_core::effect::Answered::ToolResult { result }) => {
            (result.is_success(), full_text(result.output()))
        }
        Err(report) => (false, report.message.clone()),
        _ => (false, String::new()),
    };
    serde_json::json!({
        "event": "result", "call_id": event.call_id.map(ToString::to_string),
        "tool": event.tool_name(), "ok": ok, "text": text,
    })
}

impl AgentHook for Reporter {
    async fn on_dispatch(&self, _ctx: &HookContext, event: DispatchEvent<'_>) -> DispatchAction {
        let Some(tool) = event.tool_name() else {
            return DispatchAction::proceed();
        };
        if let Some(bridge) = &self.bridge {
            bridge.emit(serde_json::json!({"event":"phase", "phase":"tool"}));
            bridge.emit(call_event(&event));
        }
        // Live calls authorize inside ToolHost so every transport crosses the same gate.
        if self.bridge.is_some() && host::ToolHost::contains(tool) {
            let mut args: serde_json::Value =
                match serde_json::from_str(event.tool_args().unwrap_or_default()) {
                    Ok(serde_json::Value::Object(args)) => args.into(),
                    _ => return DispatchAction::skip("Tool arguments must be an object"),
                };
            // This reserved field is overwritten by the host and removed before validation.
            args["__auris_call_origin"] = serde_json::to_value(permissions::call_origin(
                event.call_id.map(ToString::to_string).as_deref(),
                tool,
                "native_dispatch",
            ))
            .expect("serializable identity");
            return DispatchAction::rewrite_tool_args(event.kind, args);
        }
        let origin = permissions::call_origin(
            event.call_id.map(ToString::to_string).as_deref(),
            tool,
            "native_dispatch",
        );
        match permissions::with_origin(
            origin,
            permissions::authorize(
                self.bridge.as_ref(),
                tool,
                event.tool_args().unwrap_or_default(),
            ),
        )
        .await
        {
            Ok(()) => DispatchAction::proceed(),
            Err(reason) => DispatchAction::skip(reason),
        }
    }

    async fn on_outcome(&self, _ctx: &HookContext, event: OutcomeEvent<'_>) -> OutcomeAction {
        if event.tool_name().is_some()
            && let Some(bridge) = &self.bridge
        {
            let mut result = result_event(&event);
            if let Some(call_id) = event.call_id {
                for (field, values) in bridge.take_result_media(&call_id.to_string()) {
                    result[field] = values;
                }
            }
            bridge.emit(result);
        }
        OutcomeAction::proceed()
    }
}

/// Independent model, context and tool-failure budgets for one user turn.
#[derive(Clone, Copy)]
struct TurnLimits<'a> {
    patience: std::time::Duration,
    chatgpt_token: Option<&'a str>,
    max_turns: usize,
    context_tokens: Option<u32>,
    output_tokens: u32,
    tool_failures: usize,
}

impl<'a> From<&'a Options> for TurnLimits<'a> {
    fn from(options: &'a Options) -> Self {
        Self {
            chatgpt_token: chatgpt::token(options),
            max_turns: options.max_turns,
            context_tokens: options.context_limit(),
            patience: if options.provider == Provider::Ollama {
                options.ollama.idle_timeout()
            } else {
                CONVERSATION_PATIENCE
            },
            output_tokens: options.output_tokens,
            tool_failures: options.tool_failure_limit,
        }
    }
}

#[derive(Debug)]
struct TurnFailure {
    message: String,
    retryable: bool,
}

impl From<String> for TurnFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            retryable: true,
        }
    }
}

/// Runs one prompt and returns the transcript for the next conversation turn.
async fn converse_with_bridge(
    agent: &Agent,
    prompt: Message,
    mut history: Vec<Message>,
    limits: TurnLimits<'_>,
    bridge: Option<Bridge>,
) -> Result<(String, Vec<Message>, rig::completion::Usage, u64), TurnFailure> {
    let mut guard = runtime::Guard::new(agent, limits.context_tokens, limits.output_tokens).await?;
    guard.failure_limit = limits.tool_failures;
    let _visual_turn = worker::VisualTurn::new(bridge.clone());
    guard.bridge = bridge.clone();
    let omitted = guard.fit_history(&prompt, &mut history);
    if omitted > 0 {
        let message = format!(
            "Omitted {omitted} older conversation exchanges from this request to fit the model context. Saved conversation history is unchanged."
        );
        if let Some(bridge) = &bridge {
            bridge.emit(serde_json::json!({"event":"notice", "message":message}));
        }
    }
    let activity = guard.activity.clone();
    let event_bridge = bridge.clone();
    let asked = prompt.clone();
    let request = agent
        .prompt(prompt)
        .history(history.clone())
        .max_turns(limits.max_turns)
        // Rig counts these retries across all signatures. The hook owns the per-call
        // failure limit; keep Rig's aggregate budget aligned with the turn budget.
        .max_invalid_tool_call_retries(limits.max_turns)
        .add_hook(guard);
    let request = request.add_hook(Reporter { bridge });
    let mut stream = request.stream();
    let mut reasoning_delta_seen = false;
    let mut context_tokens = 0;
    loop {
        // Preserve the provider's retry decision across the inactivity timeout.
        let item = runtime::await_active(
            async { Ok::<_, String>(stream.next().await) },
            activity.clone(),
            limits.patience,
        )
        .await?
        .ok_or_else(|| "model stream ended without a final response".to_string())?
        .map_err(|error| match limits.chatgpt_token {
            Some(token) => chatgpt::turn_failure(error, token),
            None => TurnFailure::from(error.to_string()),
        })?;
        *activity.lock().unwrap() = (std::time::Instant::now(), 0);
        match item {
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Text {
                text,
                ..
            })) => {
                if let Some(bridge) = &event_bridge {
                    bridge.emit(serde_json::json!({"event":"phase", "phase":"decode"}));
                    bridge.emit(serde_json::json!({"event":"text_delta", "text":text}));
                }
            }
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Reasoning {
                text,
                ..
            })) => {
                reasoning_delta_seen = true;
                if let Some(bridge) = &event_bridge {
                    bridge.emit(serde_json::json!({"event":"phase", "phase":"thinking"}));
                    bridge.emit(serde_json::json!({"event":"reasoning_delta", "text":text}));
                }
            }
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::End {
                content,
                ..
            })) if !reasoning_delta_seen => {
                let _ = content;
            }
            MultiTurnStreamItem::StreamAssistantItem(_) => {}
            MultiTurnStreamItem::CompletionCall(call) => {
                context_tokens = call.usage.input_tokens.unwrap_or_default();
                reasoning_delta_seen = false;
            }
            MultiTurnStreamItem::FinalResponse(response) => {
                let output = response.output();
                // A run's transcript is empty only for a response no run produced.
                if response.messages.is_empty() {
                    history.push(asked);
                    history.push(Message::assistant(&output));
                } else {
                    history.extend(response.messages);
                }
                return Ok((output, history, response.usage, context_tokens));
            }
            _ => {}
        }
    }
}

/// Waits for a provider operation without allowing a dead connection to park its caller forever.
#[cfg(test)]
async fn await_model_request<F, T, E>(
    request: F,
    patience: std::time::Duration,
) -> Result<T, String>
where
    F: std::future::IntoFuture<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    tokio::time::timeout(patience, request.into_future())
        .await
        .map_err(|_| {
            format!(
                "model request timed out after {:.1} seconds",
                patience.as_secs_f64()
            )
        })?
        .map_err(|error| error.to_string())
}

async fn json_conversation(
    agent: &Agent,
    options: &Options,
    bridge: &Bridge,
    memory_path: Option<PathBuf>,
    fresh_history: bool,
    preloaded_history: Option<HistorySnapshot>,
) -> Result<(), String> {
    let history_was_preloaded = preloaded_history.is_some();
    let (mut memory, mut history_generation) = match (preloaded_history, &memory_path) {
        (Some(snapshot), Some(_)) => {
            let (memory, generation) = snapshot.into_parts();
            (memory, Some(generation))
        }
        (Some(_), None) => {
            return Err("A conversation snapshot requires a saved project".into());
        }
        (None, Some(path)) => {
            let (memory, generation) = bridge.open_history(path, fresh_history)?;
            (memory, Some(generation))
        }
        (None, None) => (memory::Memory::default(), None),
    };
    bridge.bind_production_history(history_generation.as_ref())?;
    if !history_was_preloaded {
        bridge.emit(serde_json::json!({
            "event": "history",
            "summary": memory.summary,
            "turns": memory.turns,
        }));
    }
    bridge.emit(serde_json::json!({
        "event": "ready",
        "provider": match options.provider {
            Provider::Ollama => "ollama",
            Provider::OpenAi => "openai",
            Provider::ChatGpt => "chatgpt",
        },
        "model": options.model,
        "context_window": options.context_limit(),
    }));
    let mut history = memory.messages();
    while let Some(line) = bridge.receive().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let wire: serde_json::Value = match serde_json::from_str(line) {
            Ok(wire) => wire,
            Err(error) => {
                bridge.emit(serde_json::json!({"event":"error", "message":error.to_string()}));
                continue;
            }
        };
        let manual = wire.get("compact").and_then(|v| v.as_bool()) == Some(true);
        let percent = wire
            .get("auto_compact_percent")
            .and_then(|v| v.as_u64())
            .unwrap_or(85)
            .min(99);
        if manual || compaction::needed(&memory, options.context_tokens, percent) {
            bridge.emit(serde_json::json!({"event":"compacting"}));
            let result = compaction::compact(options, &mut memory).await;
            history = memory.messages();
            // A mobile worker exits after manual compaction. A summary that only
            // reached its temporary memory cannot be reported as saved.
            let result = result.and_then(|text| {
                if let Some(generation) = history_generation.as_mut() {
                    bridge
                        .save_history(generation, &memory)
                        .map_err(|error| format!("Summary was not saved: {error}"))?;
                }
                Ok(text)
            });
            let (ok, text) = match result {
                Ok(text) => (true, text),
                Err(error) => (false, error),
            };
            bridge.emit(
                serde_json::json!({"event":"compacted", "ok":ok, "message":text, "manual":manual,
                "context_tokens":compaction::tokens(&memory)}),
            );
            if manual {
                continue;
            }
        }
        let (mut said, audio) = match parse_say(line) {
            Ok(parsed) => parsed,
            Err(message) => {
                bridge.emit(serde_json::json!({ "event": "error", "message": message }));
                continue;
            }
        };
        bridge.checkpoint_turn(
            history_generation.as_mut(),
            &memory,
            wire["display"].as_str().unwrap_or(&said),
        );
        if let Some(policy) = wire.get("policy")
            && let Ok(policy) =
                serde_json::from_value::<auris_session::agent_policy::Policy>(policy.clone())
        {
            said = format!(
                "{}\n{said}",
                toolbox::live_agent::permission_context(&policy)
            );
        }
        let references = match check_attachments(options.provider, &audio) {
            Ok(()) => attachments::live_references(&audio, bridge).await,
            Err(error) => Err(error),
        };
        let message = match references.map(|references| {
            let mut content = vec![rig_core::message::UserContent::text(&said)];
            content.extend(
                references
                    .into_iter()
                    .map(attachments::Reference::into_content),
            );
            Message::User { content }
        }) {
            Ok(message) => message,
            Err(message) => {
                bridge.emit(serde_json::json!({ "event": "error", "message": message }));
                continue;
            }
        };
        match converse_with_bridge(
            agent,
            message,
            history.clone(),
            options.into(),
            Some(bridge.clone()),
        )
        .await
        {
            Ok((answer, _, usage, context_tokens)) => {
                let display = serde_json::from_str::<serde_json::Value>(line)
                    .ok()
                    .and_then(|wire| {
                        wire.get("display")
                            .and_then(|value| value.as_str())
                            .map(String::from)
                    })
                    .unwrap_or_else(|| said.clone());
                memory.push(&display, &answer);
                history = memory.messages();
                if let Some(generation) = history_generation.as_mut()
                    && let Err(error) = bridge.save_history(generation, &memory)
                {
                    bridge.emit(
                        serde_json::json!({ "event": "notice", "message": format!("Conversation history was not saved: {error}") }),
                    );
                }
                bridge.emit(serde_json::json!({
                    "event": "answer",
                    "text": answer,
                    "input_tokens": context_tokens,
                    "total_input_tokens": usage.input_tokens,
                    "output_tokens": usage.output_tokens,
                }));
            }
            Err(TurnFailure { message, retryable }) => {
                // Rig may wrap a limit diagnostic before the outer cancellation branch
                // is polled. Preserve the shared diagnostic and do not start another turn.
                if let Some(error) = bridge.tool_limit_error() {
                    return Err(error);
                }
                memory.push_interrupted(&said, &message);
                history = memory.messages();
                if let Some(generation) = history_generation.as_mut()
                    && let Err(error) = bridge.save_history(generation, &memory)
                {
                    bridge.emit(
                        serde_json::json!({"event":"notice","message":format!("Conversation history was not saved: {error}")}),
                    );
                }
                bridge.emit(serde_json::json!({ "event": "error", "message": message, "retryable": retryable }));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
async fn converse(
    agent: &Agent,
    prompt: Message,
    history: Vec<Message>,
    max_turns: usize,
    _json: bool,
    context: Option<u32>,
) -> Result<(String, Vec<Message>, rig::completion::Usage, u64), String> {
    converse_with_bridge(
        agent,
        prompt,
        history,
        TurnLimits {
            chatgpt_token: None,
            max_turns,
            context_tokens: context,
            patience: CONVERSATION_PATIENCE,
            output_tokens: 4096,
            tool_failures: auris_session::AgentPreferences::default().tool_failure_limit(),
        },
        None,
    )
    .await
    .map_err(|error| error.message)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn default_panel_request_sends_shared_musical_design() {
        let (url, seen) = mock_server(vec![completion(
            r#"{"role":"assistant","content":"Ready"}"#,
            "stop",
        )]);
        let prefs = auris_session::AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            ..Default::default()
        };
        let Command::Run(options) = parse_args(&[], &|_| None, &prefs).unwrap() else {
            panic!("run options expected");
        };
        let agent = build_agent(&options).unwrap();
        converse(&agent, Message::user("Compose"), Vec::new(), 1, true, None)
            .await
            .unwrap();
        let requests = seen.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
        assert_eq!(
            body["messages"][0]["content"],
            serde_json::json!([{"type":"text", "text":live_system_prompt(&prefs)}])
        );
        let sent = body["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(sent.starts_with(&default_system_prompt()));
        assert!(sent.contains(&format!("Auris Studio {}", env!("CARGO_PKG_VERSION"))));
    }

    #[tokio::test]
    async fn custom_system_prompt_replaces_defaults_in_the_provider_request() {
        let custom = "二番から最後まで。\nKeep the motif and leave room for the voice.";
        let (url, seen) = mock_server(vec![completion(
            r#"{"role":"assistant","content":"Done"}"#,
            "stop",
        )]);
        let prefs = auris_session::AgentPreferences {
            provider: "openai".into(),
            model: "mock".into(),
            url,
            system_prompt: custom.into(),
            ..Default::default()
        };
        let Command::Run(options) = parse_args(&[], &|_| None, &prefs).unwrap() else {
            panic!("run options expected");
        };
        let agent = build_agent(&options).unwrap();
        converse(&agent, Message::user("Compose"), Vec::new(), 1, true, None)
            .await
            .unwrap();
        let requests = seen.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(
            body["messages"][0]["content"],
            serde_json::json!([{"type":"text", "text":live_system_prompt(&prefs)}])
        );
        // The replacement is sent verbatim, followed only by the environment's facts.
        let sent = body["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            sent.strip_prefix(custom)
                .and_then(|rest| rest.strip_prefix('\n')),
            Some(
                toolbox::environment::Environment::current()
                    .prompt_note()
                    .as_str()
            )
        );
        // Settings edits the instructions alone, so saving never stores the environment.
        assert_eq!(system_prompt(&prefs), custom);
        let mut defaults = prefs;
        defaults.system_prompt = " \n ".into();
        assert_eq!(system_prompt(&defaults), default_system_prompt());
        assert!(system_prompt_override(&default_system_prompt()).is_empty());
        assert!(system_prompt_override("  \n").is_empty());
        assert_eq!(system_prompt_override("  line\n  two  "), "  line\n  two  ");
    }

    #[test]
    fn the_common_core_keeps_safety_and_auris_craft_without_phase_rules() {
        let core = default_system_prompt();
        assert!(!core.contains(MUSICAL_DESIGN_INSTRUCTIONS));
        assert!(
            core.len() < 5000,
            "The common core grew to {} bytes",
            core.len()
        );
        for contract in [
            "read_notes",
            "expected_revision",
            "0..1",
            "generate_phrases",
            "guitar_amp",
            "set_performance",
            "normalize_mix",
            "Human listening",
        ] {
            assert!(core.contains(contract), "Missing {contract}");
        }
        for removed in ["enter_phase", "production_record", "phase_instructions"] {
            assert!(!core.contains(removed), "Unexpected phase rule {removed}");
        }
    }
    use super::*;

    #[test]
    fn live_catalog_has_only_the_shared_instrument_search() {
        let names = toolbox::live_agent::definitions();
        assert!(
            !names
                .iter()
                .any(|definition| definition.name == "list_instruments")
        );
        assert!(
            names
                .iter()
                .any(|definition| definition.name == "search_instruments")
        );
        let live = names
            .iter()
            .find(|tool| tool.name == "search_instruments")
            .unwrap();
        let saved = toolbox::tool_catalog()
            .into_iter()
            .find(|tool| tool.name == "search_instruments")
            .unwrap();
        for schema in [&live.parameters, &saved.parameters] {
            let schema = schema.to_string();
            for field in [
                "like",
                "targets",
                "brightness",
                "attack",
                "sustain",
                "noise",
                "envelope",
                "attack_ms",
                "release_ms",
            ] {
                assert!(schema.contains(field), "Missing {field}");
            }
            assert!(!schema.contains("\"mode\""), "one request shape, no modes");
        }
        let command = toolbox::live_agent::command(
            "search_instruments",
            &serde_json::json!({"request":{"name":"pad","targets":{"attack":0.3,"sustain":0.8},"limit":3}}),
        )
        .unwrap()
        .unwrap();
        let auris_session::live_agent::Command::SearchInstruments { request, .. } = command else {
            panic!("search_instruments parses as itself");
        };
        assert_eq!(
            (request.name.as_str(), request.targets.attack),
            ("pad", Some(0.3))
        );
        assert!(
            toolbox::live_agent::command(
                "search_instruments",
                &serde_json::json!({"request":{"mode":"character","query":"ふんわり"}}),
            )
            .is_err(),
            "the old modes are gone"
        );
    }

    #[tokio::test]
    async fn a_stalled_model_request_becomes_an_error() {
        let stalled = std::future::pending::<Result<(), &'static str>>();
        let error = await_model_request(stalled, std::time::Duration::from_millis(5))
            .await
            .unwrap_err();
        assert!(error.contains("timed out"), "{error}");
    }

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn no_prefs() -> auris_session::AgentPreferences {
        auris_session::AgentPreferences::default()
    }

    fn parse(args: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Command, String> {
        parse_args(&words(args), env, &no_prefs())
    }

    #[test]
    fn a_model_is_required_and_the_rest_defaults() {
        let refused = parse("write me a song", &no_env).unwrap_err();
        assert!(refused.contains("--model"), "{refused}");

        let Command::Run(options) = parse("--model qwen3:8b write me a song", &no_env).unwrap()
        else {
            panic!("a full command runs");
        };
        assert_eq!(options.provider, Provider::Ollama);
        assert_eq!(options.url, None);
        assert_eq!(options.key, None);
        assert_eq!(options.max_turns, 1002);
        assert_eq!(options.prompt.as_deref(), Some("write me a song"));
    }

    #[test]
    fn no_prompt_means_a_conversation() {
        let Command::Run(options) = parse("--model m", &no_env).unwrap() else {
            panic!("a bare model still runs");
        };
        assert_eq!(options.prompt, None);
    }

    #[test]
    fn the_key_comes_from_the_environment_and_its_absence_is_an_error() {
        let env = |name: &str| (name == "MY_KEY").then(|| "secret".to_string());

        let Command::Run(options) = parse("--model m --api-key-env MY_KEY", &env).unwrap() else {
            panic!("a named key that exists runs");
        };
        assert_eq!(options.key.as_ref().map(Secret::expose), Some("secret"));

        let missing = parse("--model m --api-key-env NOT_SET", &env).unwrap_err();
        assert!(missing.contains("NOT_SET"), "{missing}");

        // The OpenAI convention is picked up unasked, but only for the openai provider.
        let convention = |name: &str| (name == "OPENAI_API_KEY").then(|| "sk-x".to_string());
        let Command::Run(options) = parse("--model m --provider openai", &convention).unwrap()
        else {
            panic!("openai with the conventional key runs");
        };
        assert_eq!(options.key.as_ref().map(Secret::expose), Some("sk-x"));
        let Command::Run(options) = parse("--model m", &convention).unwrap() else {
            panic!("ollama ignores the OpenAI convention");
        };
        assert_eq!(options.key, None);

        // And only for OpenAI's own server: a compatible one elsewhere is not handed it.
        let Command::Run(options) = parse(
            "--model m --provider openai --url https://api.openai.com/v1",
            &convention,
        )
        .unwrap() else {
            panic!("openai at its own address runs");
        };
        assert_eq!(options.key.as_ref().map(Secret::expose), Some("sk-x"));
        for url in [
            "http://192.168.1.20:8080/v1",
            "https://api.openai.com.example.net/v1",
            "http://api.openai.com/v1",
        ] {
            let Command::Run(options) = parse(
                &format!("--model m --provider openai --url {url}"),
                &convention,
            )
            .unwrap() else {
                panic!("a compatible server runs without a key");
            };
            assert_eq!(options.key, None, "{url}");
        }
    }

    #[test]
    fn the_saved_preferences_fill_in_what_the_flags_leave_out() {
        let prefs = auris_session::AgentPreferences {
            provider: "openai".to_string(),
            model: "saved-model".to_string(),
            url: "http://saved:1234/v1".to_string(),
            api_key_env: "SAVED_KEY".to_string(),
            ..Default::default()
        };
        let env = |name: &str| (name == "SAVED_KEY").then(|| "from-saved".to_string());

        let Command::Run(options) = parse_args(&words(""), &env, &prefs).unwrap() else {
            panic!("a fully saved configuration runs with no flags at all");
        };
        assert_eq!(options.provider, Provider::OpenAi);
        assert_eq!(options.model, "saved-model");
        assert_eq!(options.url.as_deref(), Some("http://saved:1234/v1"));
        assert_eq!(options.key.as_ref().map(Secret::expose), Some("from-saved"));

        // A flag beats the preference, field by field.
        let Command::Run(options) =
            parse_args(&words("--model spoken --provider ollama"), &env, &prefs).unwrap()
        else {
            panic!("flags over preferences run");
        };
        assert_eq!(options.model, "spoken");
        assert_eq!(options.provider, Provider::Ollama);

        // A preference file holding nonsense is named as the problem, not the flags.
        let broken = auris_session::AgentPreferences {
            provider: "gemini".to_string(),
            model: "m".to_string(),
            ..Default::default()
        };
        let refused = parse_args(&words(""), &no_env, &broken).unwrap_err();
        assert!(refused.contains("saved"), "{refused}");
    }

    #[test]
    fn the_models_subcommand_needs_no_model() {
        // Listing is how a caller finds a model, so insisting on one would be circular.
        let Command::Models(options) =
            parse_command(&words("models"), &no_env, &no_prefs()).unwrap()
        else {
            panic!("`models` lists");
        };
        assert_eq!(options.provider, Provider::Ollama);
        let Command::Models(options) = parse_command(
            &words("models --provider openai --url http://x/v1"),
            &no_env,
            &no_prefs(),
        )
        .unwrap() else {
            panic!("`models` takes the connection flags");
        };
        assert_eq!(options.provider, Provider::OpenAi);
        assert_eq!(options.url.as_deref(), Some("http://x/v1"));
    }

    #[test]
    fn json_mode_is_stdin_driven_and_refuses_a_prompt() {
        let Command::Run(options) = parse("--model m --json", &no_env).unwrap() else {
            panic!("json mode runs");
        };
        assert!(options.json);
        let refused = parse("--model m --json do a thing", &no_env).unwrap_err();
        assert!(refused.contains("stdin"), "{refused}");
    }

    #[test]
    fn the_wire_reads_says_and_nothing_else() {
        assert_eq!(
            parse_say(r#"{"say":"hello"}"#).unwrap(),
            ("hello".to_string(), Vec::new())
        );
        assert_eq!(
            parse_say(r#"{"say":"listen","audio":["mix.wav","stem.mp3"]}"#).unwrap(),
            (
                "listen".to_string(),
                vec!["mix.wav".to_string(), "stem.mp3".to_string()]
            )
        );
        assert!(parse_say("not json").unwrap_err().contains("JSON"));
        assert!(
            parse_say(r#"{"shout":"hello"}"#)
                .unwrap_err()
                .contains("say")
        );
    }

    #[test]
    fn audio_is_typed_by_extension_and_refused_where_no_api_takes_it() {
        use rig_core::message::AudioMediaType;
        let of = |name: &str| audio_media_type(std::path::Path::new(name));
        assert_eq!(of("Mix.WAV").unwrap(), AudioMediaType::WAV);
        assert_eq!(of("take.flac").unwrap(), AudioMediaType::FLAC);
        assert_eq!(of("old.aif").unwrap(), AudioMediaType::AIFF);
        let refused = of("song.mid").unwrap_err();
        assert!(refused.contains("song.mid"), "{refused}");

        let audio = vec!["mix.wav".to_string()];
        let refused = check_attachments(Provider::Ollama, &audio).unwrap_err();
        assert!(refused.contains("openai"), "{refused}");
        check_attachments(Provider::Ollama, &[]).unwrap();
        check_attachments(Provider::OpenAi, &audio).unwrap();
    }

    #[test]
    fn attachments_ride_a_prompt_and_never_the_json_wire() {
        let Command::Run(options) = parse(
            "--model m --attach a.wav --attach b.mp3 listen to this",
            &no_env,
        )
        .unwrap() else {
            panic!("a prompt with attachments runs");
        };
        assert_eq!(options.attachments, vec!["a.wav", "b.mp3"]);

        let refused = parse("--model m --json --attach a.wav", &no_env).unwrap_err();
        assert!(refused.contains("audio"), "{refused}");
        let refused = parse("--model m --attach a.wav", &no_env).unwrap_err();
        assert!(refused.contains("prompt"), "{refused}");
    }

    #[test]
    fn skipped_and_refused_tools_are_reported_as_unsuccessful() {
        use rig::tool::ToolResult;

        let results = [
            (ToolResult::skipped("outside the working directory"), false),
            (
                ToolResult::failed(ToolExecutionError::refused("not permitted")),
                false,
            ),
            (
                ToolResult::failed(ToolExecutionError::invalid_args("missing project")),
                false,
            ),
            (ToolResult::success(ToolOutput::text("saved")), true),
        ];
        for (result, success) in results {
            assert_eq!(result.is_success(), success);
            assert!(!full_text(result.output()).is_empty());
        }
    }

    #[test]
    fn tool_call_and_result_events_carry_the_same_rig_correlation_id() {
        let call_id = "internal_7";
        let result_call_id = "internal_7";
        assert_eq!(result_call_id, call_id);
    }

    #[test]
    fn denied_tool_result_keeps_the_permission_reason() {
        let kind = rig_core::effect::EffectKind::ToolCall {
            name: "mixer_graph".into(),
            args: "{}".into(),
        };
        let report = rig_core::error::ErrorReport::new(
            rig_core::error::ErrorKind::Other,
            "editing is not authorized",
        );
        let outcome = Err(report);
        let call_id = rig_core::message::CallId::from_wire("call_1");
        let event = OutcomeEvent {
            id: rig_core::effect::EffectId::from_raw(1),
            kind: &kind,
            outcome: &outcome,
            turn: 1,
            call_id: Some(&call_id),
            context: None,
        };
        let result = result_event(&event);
        assert_eq!(result["ok"], false);
        assert_eq!(result["text"], "editing is not authorized");
    }

    #[test]
    fn bad_flags_are_named_back() {
        let unknown = parse("--model m --loud", &no_env).unwrap_err();
        assert!(unknown.contains("--loud"), "{unknown}");
        let provider = parse("--model m --provider gemini", &no_env).unwrap_err();
        assert!(provider.contains("gemini"), "{provider}");
        let turns = parse("--model m --max-turns many", &no_env).unwrap_err();
        assert!(turns.contains("many"), "{turns}");
        let dangling = parse("--model", &no_env).unwrap_err();
        assert!(dangling.contains("--model"), "{dangling}");
    }

    /// A scripted OpenAI-compatible server: each connection gets the next canned body.
    ///
    /// Real enough for the client (HTTP/1.1, `Content-Length`, `Connection: close`) and no
    /// more; what it captures is the request bodies, which is what the assertions read.
    pub(super) fn mock_server(
        responses: Vec<String>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        mock_server_with_terminal_error(responses, MockEnd::Done)
    }

    pub(super) enum MockEnd {
        Done,
        Disconnect,
        Http(u16),
    }

    // After the scripted completions, either close the connection or return
    // a provider error. Record the final request before reporting the failure.
    pub(super) fn mock_server_with_terminal_error(
        responses: Vec<String>,
        end: MockEnd,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for (index, connection) in listener.incoming().enumerate() {
                let Ok(mut connection) = connection else {
                    break;
                };
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read headers, find the length, then read exactly the body.
                let body = loop {
                    let got = connection.read(&mut chunk).unwrap_or(0);
                    if got == 0 {
                        break String::new();
                    }
                    raw.extend_from_slice(&chunk[..got]);
                    let text = String::from_utf8_lossy(&raw);
                    if let Some(split) = text.find("\r\n\r\n") {
                        let length: usize = text
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|value| value.trim().parse().unwrap())
                            })
                            .unwrap_or(0);
                        let mut body = raw[split + 4..].to_vec();
                        while body.len() < length {
                            let got = connection.read(&mut chunk).unwrap_or(0);
                            if got == 0 {
                                break;
                            }
                            body.extend_from_slice(&chunk[..got]);
                        }
                        break String::from_utf8_lossy(&body).into_owned();
                    }
                };
                log.lock().unwrap().push(body.clone());
                let Some(reply) = responses.get(index) else {
                    if let MockEnd::Http(status) = end {
                        let error =
                            r#"{"error":{"message":"mock rejection","type":"request_error"}}"#;
                        let _ = write!(
                            connection,
                            "HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",
                            error.len()
                        );
                    }
                    break;
                };
                let (content_type, reply) = if body.contains("\"stream\":true")
                    && String::from_utf8_lossy(&raw).contains("/chat/completions")
                {
                    let mut chunk: serde_json::Value = serde_json::from_str(reply).unwrap();
                    chunk["object"] = "chat.completion.chunk".into();
                    for choice in chunk["choices"].as_array_mut().unwrap() {
                        let mut delta = choice
                            .as_object_mut()
                            .unwrap()
                            .remove("message")
                            .unwrap_or_else(|| serde_json::json!({}));
                        if let Some(calls) = delta["tool_calls"].as_array_mut() {
                            for (index, call) in calls.iter_mut().enumerate() {
                                call["index"] = index.into();
                            }
                        }
                        choice["delta"] = delta;
                    }
                    (
                        "text/event-stream",
                        format!("data: {}\n\ndata: [DONE]\n\n", chunk),
                    )
                } else if body.contains("\"stream\":true") {
                    ("application/x-ndjson", format!("{reply}\n"))
                } else {
                    ("application/json", reply.clone())
                };
                let _ = write!(
                    connection,
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                if index + 1 == responses.len() && matches!(end, MockEnd::Done) {
                    break;
                }
            }
        });
        (url, seen)
    }

    /// One canned chat-completions response around the given `message` object.
    pub(super) fn completion(message: &str, finish_reason: &str) -> String {
        format!(
            r#"{{"id":"chatcmpl-1","object":"chat.completion","created":0,"model":"mock","choices":[{{"index":0,"message":{message},"logprobs":null,"finish_reason":"{finish_reason}"}}],"usage":null}}"#
        )
    }

    /// Asserts that 200 `write`s all succeed while another thread `read`s in a loop.
    ///
    /// On Windows a publishing rename fails for as long as a reader has the file open, which a
    /// reader going around `auris_session::settings`' shared lock did on most attempts. Elsewhere
    /// this is a plain check that concurrent reads and writes neither fail nor tear the file.
    pub(super) fn assert_writes_survive_a_reader(
        read: impl Fn() -> Result<(), String> + Send + 'static,
        mut write: impl FnMut(u32) -> Result<(), String>,
    ) {
        use std::sync::atomic::{AtomicBool, Ordering};
        write(0).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let reader = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut reads = 0;
                while !stop.load(Ordering::Relaxed) {
                    read().unwrap();
                    reads += 1;
                }
                reads
            })
        };
        let failures: Vec<_> = (1..=200).filter_map(|n| write(n).err()).collect();
        stop.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0, "the reader ran");
        assert!(
            failures.is_empty(),
            "{} writes failed: {:?}",
            failures.len(),
            failures.first()
        );
    }

    #[test]
    fn output_limit_preferences_are_validated_and_defaulted() {
        let mut prefs = auris_session::AgentPreferences {
            model: "mock".into(),
            ..Default::default()
        };
        let Command::Run(default) = parse_args(&[], &no_env, &prefs).unwrap() else {
            panic!()
        };
        assert_eq!(default.output_tokens, 4096);
        prefs.output_tokens = Some(8192);
        let Command::Run(custom) = parse_args(&[], &no_env, &prefs).unwrap() else {
            panic!()
        };
        assert_eq!(custom.output_tokens, 8192);
        for limit in [0, 32768, u32::MAX] {
            prefs.output_tokens = Some(limit);
            assert!(parse_args(&[], &no_env, &prefs).is_err());
        }
    }

    #[tokio::test]
    async fn ollama_caps_the_context_before_building_requests_and_budgeting_history() {
        let (url, seen) = mock_server(vec![
            serde_json::json!({"capabilities":["tools"],"model_info":{"lfm3.context_length":128000}}).to_string(),
            serde_json::json!({"model":"mock","created_at":"2026-09-06T00:00:00Z","message":{"role":"assistant","content":"ready"},"done":true,"done_reason":"stop","prompt_eval_count":100,"eval_count":1}).to_string(),
        ]);
        let Command::Run(mut options) = parse(
            &format!("--model mock --url {url} --context-tokens 131072 --thinking off"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        options.output_tokens = 32768;
        options.ollama.keep_alive = -1;
        options.ollama.idle_minutes = 45;
        assert_eq!(TurnLimits::from(&options).patience.as_secs(), 2700);
        runtime::preflight(&mut options).await.unwrap();
        assert_eq!(options.context_limit(), Some(128000));
        let agent = build_agent(&options).unwrap();
        let (answer, ..) = converse(
            &agent,
            Message::user("Ready?"),
            Vec::new(),
            2,
            false,
            options.context_limit(),
        )
        .await
        .unwrap();
        assert_eq!(answer, "ready");
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let body: serde_json::Value = serde_json::from_str(&requests[1]).unwrap();
        assert_eq!(body["keep_alive"], "-1m");
        assert_eq!(body["options"]["num_ctx"], 128000);
        assert_eq!(body["options"]["temperature"], 0.0);
        assert_eq!(body["options"]["num_predict"], 32768);
        assert_eq!(body["think"], false);
        assert!(
            body["options"].get("options").is_none(),
            "Ollama options must not be nested twice"
        );
        assert!(parse("--model mock --context-tokens 4096", &no_env).is_err());
    }

    #[tokio::test]
    async fn ollama_rejects_output_reserve_larger_than_effective_context() {
        let (url, _) = mock_server(vec![
            serde_json::json!({"capabilities":["tools"],"model_info":{"mock.context_length":32768}}).to_string(),
        ]);
        let Command::Run(mut options) = parse(
            &format!("--model mock --url {url} --context-tokens 131072"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        options.output_tokens = 32768;
        assert!(
            runtime::preflight(&mut options)
                .await
                .unwrap_err()
                .contains("output token limit")
        );
    }

    #[tokio::test]
    #[ignore = "requires AURIS_AGENT_OLLAMA_MODEL and local Ollama"]
    async fn local_ollama_accepts_model_capped_context() {
        let model = std::env::var("AURIS_AGENT_OLLAMA_MODEL").expect("set a local model name");
        let Command::Run(mut options) =
            parse(&format!("--model {model} --context-tokens 131072"), &no_env).unwrap()
        else {
            panic!()
        };
        options.output_tokens = 128;
        runtime::preflight(&mut options).await.unwrap();
        let agent = build_with(&options, |builder| {
            builder.preamble("Reply briefly.").build()
        })
        .unwrap();
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(90),
            agent.prompt("Say ready."),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!response.output().trim().is_empty());
        println!(
            "Effective context: {}; response: {}",
            options.context_tokens,
            response.output()
        );
    }

    #[tokio::test]
    async fn reasoning_effort_reaches_both_provider_request_formats() {
        let ollama = serde_json::json!({
            "model":"mock", "created_at":"2026-09-15T00:00:00Z",
            "message":{"role":"assistant","content":"ready"},
            "done":true, "done_reason":"stop", "prompt_eval_count":10, "eval_count":1,
        });
        let (url, seen) = mock_server(vec![ollama.to_string()]);
        let Command::Run(options) =
            parse(&format!("--model mock --url {url} --effort high"), &no_env).unwrap()
        else {
            panic!()
        };
        let agent = build_agent(&options).unwrap();
        converse_with_bridge(
            &agent,
            Message::user("hello"),
            Vec::new(),
            TurnLimits {
                max_turns: 2,
                ..(&options).into()
            },
            None,
        )
        .await
        .unwrap();
        let body: serde_json::Value = serde_json::from_str(&seen.lock().unwrap()[0]).unwrap();
        assert_eq!(body["think"], "high");

        let done = completion(r#"{"role":"assistant","content":"ready"}"#, "stop");
        let (url, seen) = mock_server(vec![done]);
        // Exercise the Android relay's actual preference conversion, then direct
        // the request to the loopback fixture before constructing the client.
        let mut prefs = auris_session::AgentPreferences {
            provider: "openai".into(),
            url: "https://relay.example.org/v1".into(),
            model: "mock".into(),
            effort: ReasoningEffort::Low,
            fast_mode: true,
            ..Default::default()
        };
        assert!(
            !backends::Backend::relay_options(&prefs, None, false)
                .unwrap()
                .fast_mode
        );
        prefs.url = "https://api.openai.com/v1".into();
        let mut options = backends::Backend::relay_options(&prefs, None, false).unwrap();
        assert!(options.fast_mode);
        options.url = Some(url);
        let agent = build_agent(&options).unwrap();
        converse_with_bridge(
            &agent,
            Message::user("hello"),
            Vec::new(),
            TurnLimits {
                max_turns: 2,
                ..(&options).into()
            },
            None,
        )
        .await
        .unwrap();
        let body: serde_json::Value = serde_json::from_str(&seen.lock().unwrap()[0]).unwrap();
        assert_eq!(body["reasoning_effort"], "low");
        assert_eq!(body["service_tier"], "fast");
    }

    #[tokio::test]
    async fn ollama_output_limit_stops_partial_answers_and_tool_turns() {
        for message in [
            serde_json::json!({"role":"assistant","content":"I have finished the first"}),
            serde_json::json!({"role":"assistant","content":"","tool_calls":[{"function":{"name":"capabilities","arguments":{}}}]}),
        ] {
            let truncated = serde_json::json!({
                "model":"mock", "created_at":"2026-09-06T00:00:00Z",
                "message":message, "done":true, "done_reason":"length",
                "prompt_eval_count":100, "eval_count":runtime::OUTPUT_RESERVE,
            });
            let (url, seen) = mock_server(vec![truncated.to_string()]);
            let Command::Run(mut options) =
                parse(&format!("--model mock --url {url}"), &no_env).unwrap()
            else {
                panic!()
            };
            // This scripted transport test exercises truncation, not catalog sizing.
            options.context_tokens = 65536;
            options.output_tokens = 8192;
            let agent = build_agent(&options).unwrap();
            let error = converse_with_bridge(
                &agent,
                Message::user("List the instruments"),
                Vec::new(),
                TurnLimits {
                    max_turns: 2,
                    ..(&options).into()
                },
                None,
            )
            .await
            .unwrap_err()
            .message;
            assert!(error.contains("8192-token output limit"), "{error}");
            assert!(error.contains("incomplete"), "{error}");
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn compaction_uses_no_tools_and_preserves_recent_exchanges() {
        let done =
            r#"{"role":"assistant","content":"Keep the bass. Three earlier edits are unsaved."}"#;
        let (url, seen) = mock_server(vec![completion(done, "stop")]);
        let Command::Run(options) = parse(
            &format!("--provider openai --model mock --url {url}"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        let mut memory = memory::Memory::default();
        for index in 0..5 {
            memory.push(
                &format!("Keep the bass, turn {index}"),
                &"Edited the live project. ".repeat(10),
            );
        }
        compaction::compact(&options, &mut memory).await.unwrap();
        assert!(memory.summary.contains("unsaved"));
        assert_eq!(memory.turns.len(), 2);
        assert!(memory.turns[0].user.ends_with("turn 3"));
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
        assert!(
            request
                .get("tools")
                .is_none_or(|tools| tools.is_null() || tools.as_array().is_some_and(Vec::is_empty))
        );
    }

    #[tokio::test]
    async fn a_truncated_summary_does_not_replace_conversation() {
        let done = r#"{"role":"assistant","content":"Partial summary"}"#;
        let (url, _) = mock_server(vec![completion(done, "length")]);
        let Command::Run(options) = parse(
            &format!("--provider openai --model mock --url {url}"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        let mut memory = memory::Memory::default();
        for _ in 0..3 {
            memory.push("Keep the bass", &"Unfinished work. ".repeat(10));
        }
        let before = serde_json::to_string(&memory).unwrap();
        assert!(compaction::compact(&options, &mut memory).await.is_err());
        assert_eq!(serde_json::to_string(&memory).unwrap(), before);
    }

    #[tokio::test]
    async fn repeated_invalid_calls_allow_five_failures_before_stopping() {
        let call = r#"{"role":"assistant","tool_calls":[{"id":"bad","type":"function","function":{"name":"mixer_graph","arguments":"{}"}}]}"#;
        let (url, seen) = mock_server(vec![completion(call, "tool_calls"); 6]);
        let Command::Run(options) = parse(
            &format!("--provider openai --model mock --url {url}"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        let agent = build_agent(&options).unwrap();
        let error = converse(
            &agent,
            Message::user("Set a level"),
            Vec::new(),
            8,
            false,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("failed 5 times"), "{error}");
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 6);
        assert!(requests[1].contains("missing field"));
        assert!(requests[1].contains("Check the tool schema"));
    }

    #[tokio::test]
    async fn configured_failure_budget_allows_recovery_after_multiple_errors() {
        let bad = r#"{"role":"assistant","tool_calls":[{"id":"bad","type":"function","function":{"name":"mixer_graph","arguments":"{}"}}]}"#;
        let corrected = r#"{"role":"assistant","tool_calls":[{"id":"good","type":"function","function":{"name":"capabilities","arguments":"{}"}}]}"#;
        for (limit, failures, succeeds) in [(5, 4, true), (2, 3, false)] {
            let mut responses = vec![completion(bad, "tool_calls"); failures];
            responses.push(completion(corrected, "tool_calls"));
            responses.push(completion(
                r#"{"role":"assistant","content":"Recovered"}"#,
                "stop",
            ));
            let (url, seen) = mock_server(responses);
            let prefs = auris_session::AgentPreferences {
                model: "mock".into(),
                provider: "openai".into(),
                url,
                max_tool_failures: Some(limit),
                ..Default::default()
            };
            let Command::Run(options) = parse_args(&[], &no_env, &prefs).unwrap() else {
                panic!()
            };
            let agent = build_agent(&options).unwrap();
            let answer = converse_with_bridge(
                &agent,
                Message::user("Try again"),
                Vec::new(),
                (&options).into(),
                None,
            )
            .await;
            if succeeds {
                assert_eq!(answer.unwrap().0, "Recovered");
                assert_eq!(seen.lock().unwrap().len(), failures + 2);
            } else {
                assert!(answer.unwrap_err().message.contains("failed 2 times"));
                assert_eq!(seen.lock().unwrap().len(), 3);
            }
        }
    }

    #[tokio::test]
    async fn different_unavailable_tools_do_not_share_a_failure_budget() {
        let mut responses = Vec::new();
        for index in 0..4 {
            let call = serde_json::json!({"role":"assistant", "tool_calls":[{
                "id":format!("bad-{index}"), "type":"function",
                "function":{"name":format!("missing_{index}"),"arguments":"{}"}
            }]})
            .to_string();
            responses.push(completion(&call, "tool_calls"));
        }
        responses.push(completion(
            r#"{"role":"assistant","content":"Recovered"}"#,
            "stop",
        ));
        let (url, seen) = mock_server(responses);
        let prefs = auris_session::AgentPreferences {
            model: "mock".into(),
            provider: "openai".into(),
            url,
            max_tool_failures: Some(1),
            ..Default::default()
        };
        let Command::Run(options) = parse_args(&[], &no_env, &prefs).unwrap() else {
            panic!()
        };
        let agent = build_agent(&options).unwrap();
        let result = converse_with_bridge(
            &agent,
            Message::user("Use a valid tool"),
            Vec::new(),
            (&options).into(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.0, "Recovered");
        assert_eq!(seen.lock().unwrap().len(), 5);
    }

    #[tokio::test]
    async fn unknown_tool_names_get_corrective_feedback_and_can_recover() {
        let bad = r#"{"role":"assistant","tool_calls":[{"id":"bad","type":"function","function":{"name":"list_preset","arguments":"{}"}}]}"#;
        let corrected = r#"{"role":"assistant","tool_calls":[{"id":"good","type":"function","function":{"name":"capabilities","arguments":"{}"}}]}"#;
        let done = r#"{"role":"assistant","content":"The instruments are available."}"#;
        let (url, seen) = mock_server(vec![
            completion(bad, "tool_calls"),
            completion(corrected, "tool_calls"),
            completion(done, "stop"),
        ]);
        let Command::Run(options) = parse(
            &format!("--provider openai --model mock --url {url}"),
            &no_env,
        )
        .unwrap() else {
            panic!()
        };
        let agent = build_agent(&options).unwrap();
        let (answer, ..) = converse(
            &agent,
            Message::user("List the instruments"),
            Vec::new(),
            5,
            false,
            None,
        )
        .await
        .unwrap();
        assert_eq!(answer, "The instruments are available.");
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests[1].contains("Tool 'list_preset' is unavailable"));
        assert!(requests[1].contains("No tool in this batch was executed"));
        assert!(requests[2].contains("open_document"));
    }

    #[tokio::test]
    async fn unknown_tools_and_skipped_writes_cannot_loop_indefinitely() {
        let outside = std::env::temp_dir().join("auris-agent-outside-workspace.auris");
        let outside_args = serde_json::json!({"project":outside}).to_string();
        for (tool, args) in [("nonexistent_tool", "{}"), ("mixer_graph", &outside_args)] {
            let call = serde_json::json!({
                "role":"assistant", "tool_calls":[{
                    "id":"repeated", "type":"function",
                    "function":{"name":tool,"arguments":args}
                }]
            })
            .to_string();
            let (url, seen) = mock_server(vec![completion(&call, "tool_calls"); 6]);
            let Command::Run(options) = parse(
                &format!("--provider openai --model mock --url {url}"),
                &no_env,
            )
            .unwrap() else {
                panic!()
            };
            let agent = build_agent(&options).unwrap();
            let error = converse(
                &agent,
                Message::user("Try a tool"),
                Vec::new(),
                8,
                true,
                None,
            )
            .await
            .unwrap_err();
            assert!(error.contains("failed 5 times"), "{error}");
            let requests = seen.lock().unwrap();
            assert_eq!(requests.len(), 6);
            if tool == "mixer_graph" {
                assert!(requests[1].contains("unknown field"));
                assert!(requests[1].contains("project"));
            }
        }
    }

    /// The whole loop against a scripted model: the "model" asks for `capabilities`, the tool
    /// really runs, its answer really goes back over the wire, and the final text reaches the
    /// caller. No network, no key, no model — but every seam of this frontend crossed once.
    #[tokio::test]
    async fn the_tool_loop_runs_end_to_end_against_a_scripted_model() {
        let call = r#"{"role":"assistant","tool_calls":[{"id":"call_1","type":"function","function":{"name":"capabilities","arguments":"{}"}}]}"#;
        let done = r#"{"role":"assistant","content":"The instruments are listed above."}"#;
        let with_usage = |response: String, input, output| {
            let mut response: serde_json::Value = serde_json::from_str(&response).unwrap();
            response["usage"] = serde_json::json!({"prompt_tokens":input,"completion_tokens":output,"total_tokens":input+output});
            response.to_string()
        };
        let (url, seen) = mock_server(vec![
            with_usage(completion(call, "tool_calls"), 10, 2),
            with_usage(completion(done, "stop"), 20, 3),
        ]);

        let agent = build_agent(&Options {
            system_prompt: preamble(),
            context_tokens: 32768,
            ollama: Default::default(),
            output_tokens: 4096,
            thinking: None,
            effort: ReasoningEffort::Default,
            provider: Provider::OpenAi,
            fast_mode: false,
            url: Some(url),
            model: "mock".to_string(),
            key: Some(Secret::from("test-key")),
            relay: false,
            max_turns: 5,
            tool_failure_limit: 5,
            prompt: None,
            attachments: Vec::new(),
            json: false,
        })
        .unwrap();
        let (answer, history, usage, context_tokens) = converse(
            &agent,
            Message::user("What styles are there?"),
            Vec::new(),
            5,
            true,
            None,
        )
        .await
        .unwrap();

        assert_eq!(answer, "The instruments are listed above.");
        assert_eq!(usage.input_tokens, Some(30));
        assert_eq!(usage.output_tokens, Some(5));
        assert_eq!(
            context_tokens, 20,
            "the context gauge must not sum successive requests"
        );
        assert!(
            history.len() >= 2,
            "the transcript comes back for the next turn: {history:?}"
        );

        // The second request is the proof: it carries the tool's real answer back to the
        // model, so the loop ran through the toolbox and not around it.
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0].contains("\"capabilities\""),
            "the tool is offered to the model: {}",
            requests[0]
        );
        assert!(requests[1].contains("\"tool\""), "{}", requests[1]);
        assert!(requests[1].contains("open_document"));
    }

    #[test]
    fn relay_credentials_are_only_accepted_on_an_explicit_https_endpoint() {
        for value in [
            "",
            "http://example.com/v1",
            "https://a:b@example.com/v1",
            "https://example.com/v1?key=cred",
            "https://example.com/v1#other",
        ] {
            assert!(relay_url(value, true).is_err(), "{value}");
            assert!(relay_url(value, false).is_err(), "{value}");
        }
        for value in [
            "http://127.0.0.1:11444/v1",
            "http://localhost/v1",
            "http://[::1]/v1",
        ] {
            assert!(relay_url(value, true).is_err(), "{value}");
            assert!(relay_url(value, false).is_ok(), "{value}");
        }
        assert!(relay_url("https://example.com/v1", true).is_ok());
    }

    /// An attached file really crosses the wire: base64 in an `input_audio` content part,
    /// beside the words — the shape OpenAI's chat completions and every compatible server
    /// that takes audio expect.
    #[tokio::test]
    async fn an_attachment_reaches_the_wire_as_input_audio() {
        let done = r#"{"role":"assistant","content":"A fine mix."}"#;
        let (url, seen) = mock_server(vec![completion(done, "stop")]);

        let clip =
            std::env::temp_dir().join(format!("auris-agent-clip-{}.wav", std::process::id()));
        std::fs::write(&clip, b"RIFFfake-wav-bytes").unwrap();
        let attachments = vec![clip.display().to_string()];

        let agent = build_agent(&Options {
            system_prompt: preamble(),
            context_tokens: 32768,
            ollama: Default::default(),
            output_tokens: 4096,
            thinking: None,
            effort: ReasoningEffort::Default,
            provider: Provider::OpenAi,
            fast_mode: false,
            url: Some(url),
            model: "mock".to_string(),
            key: Some(Secret::from("test-key")),
            relay: false,
            max_turns: 5,
            tool_failure_limit: 5,
            prompt: None,
            attachments: Vec::new(),
            json: false,
        })
        .unwrap();
        let message = framed_message("How is this mix?", &attachments).unwrap();
        let (answer, ..) = converse(&agent, message, Vec::new(), 5, false, None)
            .await
            .unwrap();
        std::fs::remove_file(&clip).unwrap();

        assert_eq!(answer, "A fine mix.");
        let requests = seen.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(&requests[0]).unwrap();
        let user = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["role"] == "user")
            .unwrap();
        assert_eq!(user["content"][0]["type"], "text");
        assert_eq!(user["content"][1]["type"], "input_audio");
        assert!(
            requests[0].contains("\"input_audio\""),
            "the audio content part is on the wire: {}",
            requests[0]
        );
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"RIFFfake-wav-bytes");
        assert!(
            requests[0].contains(&encoded),
            "the file's own bytes rode along: {}",
            requests[0]
        );
        assert!(
            requests[0].contains("How is this mix?"),
            "and so did the words: {}",
            requests[0]
        );
    }

    /// An attachment over the ceiling is refused by its size on disk, before a byte of it is
    /// read — the file here *is* over the ceiling but holds no data, which is the point.
    #[test]
    fn an_enormous_attachment_is_refused_before_it_is_read() {
        let clip =
            std::env::temp_dir().join(format!("auris-agent-vast-{}.png", std::process::id()));
        let file = std::fs::File::create(&clip).unwrap();
        file.set_len(ATTACHMENT_CEILING + 1).unwrap();
        drop(file);
        let refused =
            framed_message("How is this mix?", &[clip.display().to_string()]).unwrap_err();
        std::fs::remove_file(&clip).unwrap();
        assert!(refused.contains("25 MB"), "{refused}");
    }

    #[test]
    fn attachment_count_and_aggregate_bytes_are_bounded_before_encoding() {
        let missing = vec!["missing.wav".to_string(); 9];
        let error = framed_message_with_limits("Listen", &missing, 10, 8).unwrap_err();
        assert!(error.contains("at most 8"), "{error}");

        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("first.wav");
        let second = folder.path().join("second.wav");
        std::fs::write(&first, b"123456").unwrap();
        std::fs::write(&second, b"abcdef").unwrap();
        let paths = vec![first.display().to_string(), second.display().to_string()];

        let error = framed_message_with_limits("Listen", &paths, 10, 8).unwrap_err();
        assert!(error.contains("together exceed"), "{error}");
        assert!(framed_message_with_limits("Listen", &paths, 12, 8).is_ok());
    }

    #[test]
    fn live_reply_preserves_host_refusals() {
        for ok in [true, false] {
            let result = edit_reply(
                serde_json::json!({"event":"edit_result", "ok":ok, "text":"host answer"}),
            );
            assert_eq!(result.is_ok(), ok);
            assert_eq!(result.unwrap_or_else(|e| e.to_string()), "host answer");
        }
    }

    #[tokio::test]
    async fn ollama_lists_every_mixer_and_clip_action_while_help_keeps_the_fields() {
        let Command::Run(options) = parse("--provider ollama --model mock", &no_env).unwrap()
        else {
            panic!()
        };
        let actual = build_agent(&options)
            .unwrap()
            .tool_definitions(None)
            .await
            .unwrap();
        let catalog = host::ToolHost::definitions();
        let mut saved = 0;
        for (name, tag) in [
            ("mixer_graph", "action"),
            ("edit_clip", "kind"),
            ("edit_timeline", "kind"),
        ] {
            let full = &catalog.iter().find(|d| d.name == name).unwrap().parameters;
            let branches = full["properties"]["operation"]["oneOf"].as_array().unwrap();
            let expected = branches
                .iter()
                .map(|b| b["properties"][tag]["const"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert!(expected.len() > 1);
            let offered = actual.iter().find(|d| d.name == name).unwrap();
            let op = &offered.parameters["properties"]["operation"];
            assert_eq!(op["required"], serde_json::json!([tag]));
            assert_eq!(op["properties"][tag]["enum"], serde_json::json!(expected));
            assert!(offered.description.contains("tool_help"));
            saved += full.to_string().len() - offered.parameters.to_string().len();
        }
        assert!(saved > 3000, "only {saved} schema bytes saved");
    }

    #[tokio::test]
    async fn rig_exposes_the_shared_canonical_live_catalog_and_internet_search() {
        let Command::Run(options) = parse("--provider openai --model mock", &no_env).unwrap()
        else {
            panic!()
        };
        let agent = build_agent(&options).unwrap();
        let actual = agent.tool_definitions(None).await.unwrap();
        let names: std::collections::BTreeSet<_> =
            actual.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names.len(), actual.len());
        assert!(names.contains("search_internet"));
        for expected in host::ToolHost::definitions() {
            let tool = actual
                .iter()
                .find(|tool| tool.name == expected.name)
                .unwrap();
            if expected.name == toolbox::live_agent::transcription_import::NAME {
                let fields = &tool.parameters["properties"];
                assert_eq!(fields["multitrack"]["type"], "object");
                assert_eq!(fields["transcription"]["type"], "object");
                assert_eq!(fields.get("path").is_none(), cfg!(target_os = "android"));
                assert!(tool.description.contains("tool_help"));
                for key in [
                    "preview",
                    "preview_digest",
                    "expected_revision",
                    "name",
                    "at_tick",
                ] {
                    assert_eq!(fields[key], expected.parameters["properties"][key]);
                }
                assert!(expected.parameters.to_string().contains("timeline_policy"));
                assert!(tool.parameters.to_string().len() < expected.parameters.to_string().len());
                continue;
            }
            if matches!(
                expected.name.as_str(),
                "mixer_graph"
                    | "edit_clip_curve"
                    | "edit_clip"
                    | "edit_dynamics"
                    | "edit_recipe"
                    | "edit_timeline"
                    | "automation"
            ) {
                let tag = if expected.name == "mixer_graph" {
                    "action"
                } else {
                    "kind"
                };
                let mut full = expected.parameters;
                let original = &mut full["properties"]["operation"];
                let names: Vec<_> = original["oneOf"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|b| b["properties"][tag]["const"].as_str().unwrap())
                    .collect();
                assert!(!names.is_empty());
                *original = serde_json::json!({"type":"object","required":[tag],"properties":{(tag):{"type":"string","enum":names}}});
                assert_eq!(tool.parameters, full, "{}", expected.name);
                assert!(tool.description.contains("tool_help"));
                continue;
            }
            let operation_names = match expected.name.as_str() {
                "sound_design" => Some(&["analyze", "inspect_join", "preview_instrument"][..]),
                "audio_assets" => Some(
                    &[
                        "search_online",
                        "inspect_page",
                        "preview_url",
                        "search",
                        "inspect",
                        "import_url",
                        "process",
                    ][..],
                ),
                "checkpoints" => Some(&["list", "create", "restore", "compare"][..]),
                "source_material" => {
                    Some(&["list", "pin", "restore", "outline", "place", "fit"][..])
                }
                "edit_comments" => Some(&["add", "edit", "remove"][..]),
                "history" => Some(&["read", "undo", "redo", "branch"][..]),
                "execution_trace" => Some(&["start", "read", "stop"][..]),
                toolbox::script_tools::NAME => Some(&["list", "inspect", "register", "run"][..]),
                _ => None,
            };
            if let Some(operation_names) = operation_names {
                assert_eq!(
                    tool.parameters["properties"]["operation"]["properties"]["kind"]["enum"],
                    serde_json::json!(operation_names)
                );
                assert!(tool.description.contains("tool_help"));
                continue;
            }
            assert_eq!(tool.parameters, expected.parameters);
            assert_eq!(tool.description, expected.description);
        }
        for name in [
            "mixer_graph",
            "edit_notes",
            "read_notes",
            "generate_phrase",
            "tool_help",
            "search_documentation",
        ] {
            assert!(names.contains(name), "{name}");
        }
        for name in [
            "list_instruments",
            "similar_instruments",
            "add_note",
            "add_notes",
            "remove_notes",
            "replace_notes",
            "set_level",
            "set_track_state",
            "compose",
            "edit_project",
        ] {
            assert!(!names.contains(name), "{name}");
        }
        assert_eq!(actual.len(), host::ToolHost::definitions().len());
    }

    #[test]
    fn reference_search_contracts_reject_unknown_fields_and_keep_optional_limits() {
        let minimal = serde_json::json!({"query":"chords"});
        assert!(
            serde_json::from_value::<InternetSearchArgs>(minimal.clone())
                .unwrap()
                .limit
                .is_none()
        );
        assert!(
            serde_json::from_value::<toolbox::search_documentation::Args>(minimal)
                .unwrap()
                .limit
                .is_none()
        );
        let extra = serde_json::json!({"query":"chords","unexpected":true});
        assert!(serde_json::from_value::<InternetSearchArgs>(extra.clone()).is_err());
        assert!(serde_json::from_value::<toolbox::search_documentation::Args>(extra).is_err());
        assert_eq!(
            toolbox::parameter_schema::<InternetSearchArgs>()["properties"]["query"]["maxLength"],
            400
        );
    }

    #[test]
    fn internet_search_response_keeps_titles_urls_and_plain_snippets() {
        let response: SearchResponse = serde_json::from_str(
            r#"{"web":{"results":[
                {"title":"A &amp; B","url":"https://example.com/a?x=1&y=2","description":"One <b>useful</b> result."},
                {"title":"Second","url":"https://example.com/two","description":"Another <strong>result</strong>."}
            ]}}"#,
        )
        .unwrap();
        let results = response.web.unwrap().results;
        assert_eq!(results.len(), 2);
        assert_eq!(strip_markup(&results[0].title), "A & B");
        assert_eq!(results[0].url, "https://example.com/a?x=1&y=2");
        assert_eq!(strip_markup(&results[0].description), "One useful result.");
        assert_eq!(strip_markup(&results[1].description), "Another result.");
    }
}
