//! Flat model-facing operations, translated to the same permission-checked live commands.
use auris_session::live_agent::Command;
use serde_json::Value;

/// Describe permission and issue-reporting policy consistently for every live transport.
pub fn permission_context(policy: &auris_session::agent_policy::Policy) -> String {
    use auris_session::agent_policy::Mode;
    let behavior = match policy.mode {
        Mode::ReadOnly => "Inspect the document; document changes are denied.",
        Mode::Plan => "Investigate and present a plan; document changes are denied.",
        Mode::Edit => {
            "Ordinary document edits are enabled. Removal, replacement and file/network actions may require confirmation."
        }
        Mode::AutoReview => {
            "Ordinary document edits are enabled. Actions needing confirmation are independently reviewed first."
        }
        Mode::Bypass => {
            "Document editing and file output are enabled. Confirmation is skipped; deny rules remain enforced."
        }
    };
    format!(
        "[Current Auris permission mode: {}. {behavior} Deny rules: {:?}; allow rules: {:?}.]",
        policy.mode.name(),
        policy.deny,
        policy.allow
    ) + " If a verified Auris limitation or suspected defect blocks a request, explain the evidence and any workaround, then offer suggest_issue_report when it is among your tools. Check tool_help/capabilities first. Distinguish missing agent tools from missing application features, configuration problems, denied permissions and transient failures. Never quote private prompts, history, logs or preferences in the suggestion; only the report UI can obtain the human's per-excerpt consent."
}

/// A small, flat tool definition derived from the live command contract.
pub struct Definition {
    /// Provider-facing operation name.
    pub name: String,
    /// Operation-specific instructions.
    pub description: String,
    /// Flat JSON object schema, without action discriminators or nested command objects.
    pub parameters: Value,
}

/// Conversation-local production notes; evidence can only be added by the tool host.
pub mod production_record {
    /// Stable tool name.
    pub const NAME: &str = "production_record";
    /// Shared guidance for all live backends.
    pub const DESCRIPTION: &str = "Read/update this conversation's persistent production record. Always wrap the tagged operation, e.g. {\"operation\":{\"kind\":\"read\"}}. For put, nest key, category, source, basis and text under operation.entry. Call inspect_project first, including after edits and on resume. Store intent, roles, motifs, accepted/rejected choices and unresolved issues with short user quotes or explicit agent assumptions. Upsert by key; do not treat attributed requests as new permission. Actual inspect_audio/listen observations are recorded separately by the host when their revision matches the latest inspection. Read coverage: stale evidence and unverified regions cannot support completion or musical quality claims. production_record enter_phase moves between score, arrangement and mix with a reason (quote the user when they ask to go back); set_roles registers foreground and guide track IDs before arrangement. phase.checks lists unmet conditions for the current and earlier phases; phase.revisit names later phases to redo after going back. put and remove answer with the key, the entry count and the unmet checks only; read shows the whole record. No song edits.";
    /// Parse a model request and explain the nested fields when validation fails.
    pub fn parse(args: &serde_json::Value) -> Result<Args, String> {
        serde_json::from_value(args.clone()).map_err(|error| {
            let schema = crate::parameter_schema::<Args>();
            let hint = super::argument_hint(&schema, args, "arguments")
                .unwrap_or_else(|| "Check operation with tool_help".into());
            format!("Invalid arguments for production_record: {hint}. {error}. Example read: {{\"operation\":{{\"kind\":\"read\"}}}}")
        })
    }

    /// Typed conversation update.
    #[derive(serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Read, put one attributed entry, or remove a key.
        pub operation: auris_session::production_record::Operation,
    }
}

/// Access to an isolated original-audio copy for local analysis tools.
pub mod audio_attachment {
    /// Stable live tool name.
    pub const NAME: &str = "export_audio_attachment";
    /// Guidance shared by all live transports.
    pub const DESCRIPTION: &str = if cfg!(target_os = "android") {
        "Request a temporary, byte-exact analysis copy of an attached audio file in the current project workspace. Supply its attachment_id, never a path. Requires user confirmation each time. Returns a workspace-relative audio_path, byte count and SHA-256. Use workspace tools to inspect it. Re-export, expiry or conversation shutdown removes the temporary copy. It may travel with saved project copies. This does not prove listening or transcription."
    } else {
        "Get a separate local analysis copy of an attached original audio file. Supply attachment_id, never a source path. Returns an absolute audio_path, original byte SHA-256 and size without resampling or changing channels. Use local analysis code/tools when the model cannot hear audio. No project edit, automatic model download or audio upload. One current copy per attachment; re-export replaces the previous path, and conversation expiry removes it. Do not modify the returned copy or claim listening from file delivery alone. Use import_transcription for externally prepared note JSON."
    };
    /// An existing conversation-local source identity.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Exact attachment_id from this conversation's audio metadata.
        pub attachment: String,
    }
}

/// Import an external recognizer's events without impersonating a bundled model.
pub mod transcription_import {
    /// Stable live tool name.
    pub const NAME: &str = "import_transcription";
    /// Tool instructions shared by native APIs, Codex and Claude Code.
    pub const DESCRIPTION: &str = "Preview (preview=true) then import external notes as new tracks in one Undo. Supply exactly one of legacy piano transcription, versioned multitrack, or absolute local JSON path up to 32 MiB. Multitrack apply requires expected_revision and preview_digest returned by preview; any draft, sound_id, name or at_tick change requires re-preview. Version 1 contains source SHA-256/seconds, recognizer, tracks and MIDI notes. Version 2 additionally requires performance: explicit destination timeline policy, source tempo/meter anchors, per-part channel, linear semitone bends, normalized CC including terminal states, and written lyrics/readings/per-note IPA alignment. Read tool_help for full units and limits. Preserve destination maps unless replacement is explicitly selected. Unknown instruments remain declared in provenance; omitted sound_id uses a guide. Unsupported events and values are rejected. Provenance does not verify musical accuracy or authenticity.";
    /// Exactly one immutable recognized draft or explicitly claimed external piano draft.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Inline external piano note draft; omit multitrack/path.
        pub transcription: Option<auris_session::NoteTranscription>,
        /// Version-one note or version-two performance draft; omit transcription/path.
        pub multitrack: Option<auris_session::MultitrackTranscription>,
        /// Validate and preview the exact draft and timeline mapping without editing.
        #[serde(default)]
        pub preview: bool,
        /// Required for multitrack apply: exact destination revision returned by preview.
        pub expected_revision: Option<String>,
        /// Exact preview digest binding the draft, name, insertion and sound assignments.
        pub preview_digest: Option<String>,
        /// Absolute local JSON NoteTranscription file, up to 32 MiB; omit multitrack/transcription.
        pub path: Option<String>,
        /// Optional new piano track/clip name, up to 256 bytes.
        pub name: Option<String>,
        /// Nonnegative absolute insertion tick; defaults to zero.
        pub at_tick: Option<i64>,
    }
    impl Args {
        /// Reject ambiguous sources and invalid insertion metadata before file authorization.
        pub fn validate(&self) -> Result<(), String> {
            if [
                self.transcription.is_some(),
                self.multitrack.is_some(),
                self.path.is_some(),
            ]
            .into_iter()
            .filter(|present| *present)
            .count()
                != 1
            {
                return Err("Supply exactly one of transcription, multitrack or path".into());
            }
            if self
                .name
                .as_ref()
                .is_some_and(|name| name.trim().is_empty() || name.len() > 256)
                || self.at_tick.is_some_and(|tick| tick < 0)
            {
                return Err("Use a nonempty name up to 256 bytes and nonnegative at_tick".into());
            }
            Ok(())
        }
        /// Load once and validate before binding permissions to the exact immutable draft.
        pub fn command(
            self,
            control: &auris_session::AnalysisControl,
        ) -> Result<auris_session::live_agent::Command, String> {
            self.validate()?;
            let name = self.name.unwrap_or_else(|| "Transcription".into());
            let at_tick = self.at_tick.unwrap_or(0);
            if name.trim().is_empty() || name.len() > 256 || at_tick < 0 {
                return Err("Use a nonempty name up to 256 bytes and nonnegative at_tick".into());
            }
            let draft = match (self.transcription, self.path, self.multitrack) {
                (Some(transcription), None, None) => {
                    auris_session::TranscriptionDraft::Piano { transcription }
                }
                (None, Some(path), None) => auris_session::read_external_transcription_file(
                    std::path::Path::new(&path),
                    control,
                )
                .map_err(|e| e.to_string())?,
                (None, None, Some(transcription)) => {
                    auris_session::TranscriptionDraft::Multitrack { transcription }
                }
                _ => return Err("Supply exactly one of transcription, multitrack or path".into()),
            };
            draft.validate()?;
            Ok(auris_session::live_agent::Command::ImportTranscription {
                draft: Box::new(draft),
                name,
                at_tick,
                preview: self.preview,
                expected_revision: self.expected_revision,
                preview_digest: self.preview_digest,
            })
        }
    }
}

/// Small per-action schemas replace the model-facing tagged union. The advanced TOML command
/// remains an internal command, but is not offered to the model.
pub fn definitions() -> Vec<Definition> {
    // Keep enum simplification, inlining and numeric annotations identical to the MCP catalog.
    let root = super::parameter_schema::<Command>();
    let mut tools = Vec::new();
    if let Some(branches) = root["oneOf"].as_array() {
        for branch in branches {
            let Some(action) = branch["properties"]["action"]["const"].as_str() else {
                continue;
            };
            if action == transcription_import::NAME {
                tools.push(Definition {
                    name: transcription_import::NAME.into(),
                    description: transcription_import::DESCRIPTION.into(),
                    parameters: super::parameter_schema::<transcription_import::Args>(),
                });
                continue;
            }
            let mut parameters = branch.clone();
            let description = parameters["description"]
                .as_str()
                .unwrap_or(action)
                .to_owned();
            parameters.as_object_mut().unwrap().remove("description");
            parameters["properties"]
                .as_object_mut()
                .unwrap()
                .remove("action");
            if let Some(required) = parameters["required"].as_array_mut() {
                required.retain(|value| value != "action");
            }
            if action == "edit_notes" {
                parameters = super::parameter_schema::<super::score_input::Args>();
            }
            tools.push(Definition {
                name: if action == "inspect" {
                    "inspect_project".into()
                } else {
                    action.into()
                },
                description,
                parameters,
            });
        }
    }
    tools.push(Definition {
        name: audio_attachment::NAME.into(),
        description: audio_attachment::DESCRIPTION.into(),
        parameters: super::parameter_schema::<audio_attachment::Args>(),
    });
    tools.extend(super::runtime::live_references());
    tools.push(Definition {
        name: super::script_tools::NAME.into(),
        description: super::script_tools::DESCRIPTION.into(),
        parameters: super::parameter_schema::<super::script_tools::Args>(),
    });
    tools.push(Definition {
        name: production_record::NAME.into(),
        description: production_record::DESCRIPTION.into(),
        parameters: super::parameter_schema::<production_record::Args>(),
    });
    tools
}

/// Full live catalog including the conversation and network tools served
/// by the worker. Apply provider and frontend restrictions before offering it.
pub fn worker_catalog() -> Vec<Definition> {
    let mut catalog = definitions();
    catalog.push(Definition {
        name: super::conversation_recall::NAME.into(),
        description: super::conversation_recall::DESCRIPTION.into(),
        parameters: super::parameter_schema::<super::conversation_recall::Args>(),
    });
    catalog.push(Definition {
        name: super::internet_search::NAME.into(),
        description: super::internet_search::DESCRIPTION.into(),
        parameters: super::parameter_schema::<super::internet_search::Args>(),
    });
    catalog.push(Definition {
        name: super::web_page::NAME.into(),
        description: super::web_page::DESCRIPTION.into(),
        parameters: super::parameter_schema::<super::web_page::Args>(),
    });
    catalog
}

/// Translate a flat tool into a validated canonical command. `None` identifies a reference tool.
/// Unknown fields and attempts to supply the action discriminator are rejected.
pub fn command(tool: &str, args: &Value) -> Result<Option<Command>, String> {
    if tool == production_record::NAME {
        production_record::parse(args)?;
        return Ok(None);
    }
    if tool == "edit_notes" {
        let args: super::score_input::Args = serde_json::from_value(args.clone())
            .map_err(|e| format!("Invalid arguments for edit_notes: {e}"))?;
        if args.source_path().is_some() {
            return Err(
                "File input must be loaded and authorized by the tool host before editing".into(),
            );
        }
        return args.command().map(Some);
    }
    if !definitions()
        .iter()
        .any(|definition| definition.name == tool)
        || super::runtime::live_references()
            .iter()
            .any(|definition| definition.name == tool)
        || matches!(
            tool,
            transcription_import::NAME | audio_attachment::NAME | super::script_tools::NAME
        )
    {
        return Ok(None);
    }
    let action = if tool == "inspect_project" {
        "inspect"
    } else {
        tool
    };
    let mut object = args
        .as_object()
        .ok_or("Expected a flat argument object")?
        .clone();
    if object.contains_key("action") || object.contains_key("command") {
        return Err("Pass the fields directly, without action or command wrappers".into());
    }
    object.insert("action".into(), action.into());
    serde_json::from_value(Value::Object(object))
        .map(Some)
        .map_err(|error| {
            let Some(definition) = definitions().into_iter().find(|item| item.name == tool) else {
                return error.to_string();
            };
            let hint = argument_hint(&definition.parameters, args, "arguments")
                .unwrap_or_else(|| format!("Use tool_help with name {tool} for exact arguments"));
            format!("Invalid arguments for {tool}: {hint}. {error}")
        })
}

// Serde's internally tagged enum buffers its fields, losing their paths on failure. These
// schema-derived hints run only after deserialization fails; they are not a schema validator
// or an alternative acceptance gate. Serde and the session remain authoritative.
pub(crate) fn argument_hint(schema: &Value, value: &Value, path: &str) -> Option<String> {
    hint(schema, value, path, false)
}

/// Explain an already rejected call using only the local schema and array positions.
/// Unknown keys and supplied values can contain private text and must stay out of logs.
pub fn rejected_input_hint(tool: &str, args: &Value) -> Option<String> {
    let definition = definitions().into_iter().find(|d| d.name == tool)?;
    let reason = hint(&definition.parameters, args, "arguments", true)?;
    Some(format!("{}: {reason}", definition.name))
}

fn hint(schema: &Value, value: &Value, path: &str, private: bool) -> Option<String> {
    if let Some(branches) = schema.get("anyOf").and_then(Value::as_array)
        && branches
            .iter()
            .all(|branch| hint(branch, value, path, private).is_some())
    {
        return Some(format!(
            "{path} has an invalid argument type; use tool_help for its schema"
        ));
    }
    if let Some(branches) = schema.get("oneOf").and_then(Value::as_array) {
        for tag in ["action", "kind"] {
            let choices = branches
                .iter()
                .map(|branch| branch["properties"][tag]["const"].as_str())
                .collect::<Option<Vec<_>>>();
            if let Some(choices) = choices.filter(|choices| !choices.is_empty()) {
                if let Some(index) = value
                    .get(tag)
                    .and_then(Value::as_str)
                    .and_then(|selected| choices.iter().position(|choice| *choice == selected))
                {
                    return hint(&branches[index], value, path, private);
                }
                return Some(format!(
                    "{path}.{tag} must be one of {}; use a flat tagged object",
                    choices.join(", ")
                ));
            }
        }
    }
    if let Some(kind) = schema.get("type") {
        let matches = |kind: &Value| match kind.as_str() {
            Some("string") => value.is_string(),
            Some("object") => value.is_object(),
            Some("array") => value.is_array(),
            Some("integer") => value.is_u64() || value.is_i64(),
            Some("number") => value.is_number(),
            Some("boolean") => value.is_boolean(),
            Some("null") => value.is_null(),
            _ => true,
        };
        let valid = kind
            .as_array()
            .map_or_else(|| matches(kind), |kinds| kinds.iter().any(matches));
        if !valid {
            let choices = schema
                .get("enum")
                .map(|choices| format!("; choose one of {choices}"))
                .unwrap_or_default();
            return Some(format!("{path} must be {kind}{choices}"));
        }
    }
    if let Some(choices) = schema.get("enum").and_then(Value::as_array)
        && !choices.contains(value)
    {
        return Some(format!("{path} must be one of {}", schema["enum"]));
    }
    if let Some(object) = value.as_object() {
        if let Some(required) = schema["required"].as_array() {
            for field in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(field) {
                    return Some(format!(
                        "{path}.{field} is required; use tool_help for exact fields"
                    ));
                }
            }
        }
        if let Some(properties) = schema["properties"].as_object() {
            for (field, value) in object {
                match properties.get(field) {
                    Some(field_schema) => {
                        if let Some(hint) =
                            hint(field_schema, value, &format!("{path}.{field}"), private)
                        {
                            return Some(hint);
                        }
                    }
                    None if schema["additionalProperties"] == false => {
                        if private {
                            return Some(format!(
                                "{path} contains an unexpected field; allowed fields: {}",
                                properties.keys().cloned().collect::<Vec<_>>().join(", ")
                            ));
                        }
                        return Some(format!(
                            "{path}.{field} is not accepted; allowed fields: {}",
                            properties
                                .keys()
                                .map(String::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    None => {}
                }
            }
        }
    }
    if let Some(values) = value.as_array()
        && let Some(items) = schema.get("items")
    {
        for (index, value) in values.iter().enumerate() {
            if let Some(hint) = hint(items, value, &format!("{path}[{index}]"), private) {
                return Some(hint);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_input_hint_keeps_schema_paths_but_never_supplied_text() {
        use serde_json::json;
        let tool = production_record::NAME;
        for (args, expected) in [
            (json!({}), "arguments.operation is required"),
            (json!({"operation":"private"}), "arguments.operation.kind"),
            (
                json!({"operation":{"kind":"private"}}),
                "arguments.operation.kind",
            ),
            (
                json!({"operation":{"kind":"put","entry":{"key":"private"}}}),
                "arguments.operation.entry.",
            ),
            (
                json!({"operation":{"kind":"remove","key":false}}),
                "arguments.operation.key",
            ),
            (
                json!({"operation":{"kind":"read"},"private":"private"}),
                "unexpected field",
            ),
        ] {
            let hint = rejected_input_hint(tool, &args).unwrap();
            assert!(hint.contains(expected), "{hint}");
            assert!(!hint.contains("private"), "{hint}");
            assert!(
                production_record::parse(&args)
                    .err()
                    .unwrap()
                    .contains("Example read")
            );
        }
        assert!(production_record::parse(&json!({"operation":{"kind":"read"}})).is_ok());
        assert!(rejected_input_hint("private", &json!({})).is_none());
        let hint = rejected_input_hint("read_notes", &json!({"track":"private"})).unwrap();
        assert!(hint.contains("arguments.clips is required"), "{hint}");
    }

    #[test]
    fn offer_choices_is_a_flat_read_only_question_for_the_window_only() {
        let definition = definitions()
            .into_iter()
            .find(|d| d.name == "offer_choices")
            .expect("offer_choices is offered to live agents");
        for field in ["question", "options", "multiple"] {
            assert!(
                definition.parameters["properties"].get(field).is_some(),
                "{field}"
            );
        }
        let args = serde_json::json!({"question":"Which?","options":[{"label":"A"},{"label":"B"}],"multiple":true});
        let command = command("offer_choices", &args).unwrap().unwrap();
        assert!(!command.is_mutating() && !command.needs_worker());
        let operation = auris_session::agent_policy::Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"offer_choices","question":"Which?","options":[{"label":"A"},{"label":"B"}]}}),
        )
        .unwrap();
        assert_eq!(operation.name, "edit_project.offer_choices");
        assert!(
            crate::session_tools::definitions()
                .iter()
                .all(|tool| tool.name != "offer_choices"),
            "a saved-project client has no window to draw the card"
        );
    }

    #[test]
    fn recipe_constraints_survive_the_native_controller_schema() {
        let mut tool = definitions()
            .into_iter()
            .find(|t| t.name == "edit_recipe")
            .unwrap();
        crate::tool_exposure::compact_parameters(&mut tool.parameters);
        let patch = tool.parameters["properties"]["operation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["properties"]["kind"]["const"] == "patch")
            .unwrap();
        let settings = &patch["properties"]["settings"]["properties"];
        for name in ["density", "intensity", "dynamics", "syncopation", "fill"] {
            assert_eq!(
                settings[name]["minimum"], 0.0,
                "missing lower bound for {name}"
            );
            assert_eq!(
                settings[name]["maximum"], 1.0,
                "missing upper bound for {name}"
            );
        }
        assert_eq!(settings["octave"]["minimum"], -2);
        assert_eq!(settings["octave"]["maximum"], 2);
        // Swing and held length are performance controls, so the writing tool does not offer them.
        assert!(settings["swing"].is_null());
        assert!(settings["gate"].is_null());
        let mut grooves = auris_session::prelude::groove_catalog()
            .iter()
            .map(|groove| serde_json::Value::String(groove.name.to_owned()))
            .collect::<Vec<_>>();
        // groove may be omitted like every other setting, so the sent schema drops its null.
        assert_eq!(
            settings["groove"]["enum"],
            serde_json::Value::Array(grooves.clone())
        );
        assert!(
            !patch["properties"]["settings"]["required"]
                .as_array()
                .is_some_and(|required| required.iter().any(|name| name == "groove")),
            "groove is optional"
        );
        grooves.push(serde_json::Value::Null);

        let accompaniment = definitions()
            .into_iter()
            .find(|t| t.name == "accompaniment")
            .unwrap();
        let generate = accompaniment.parameters["properties"]["operation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|branch| branch["properties"]["kind"]["const"] == "generate")
            .unwrap();
        let accompaniment_settings =
            &generate["properties"]["parts"]["items"]["properties"]["settings"]["properties"];
        // The full schema, as tool_help shows it, still names null.
        assert_eq!(
            accompaniment_settings["groove"]["enum"],
            serde_json::Value::Array(grooves)
        );
        assert!(
            !generate["properties"]["parts"]["items"]["properties"]["settings"]["required"]
                .as_array()
                .is_some_and(|required| required.iter().any(|name| name == "groove")),
            "groove is optional"
        );
        // Optional settings are sent without null: omitting one says the same thing.
        assert_eq!(
            settings["subdivision"]["enum"],
            serde_json::json!(["eighth", "sixteenth", "eighth-triplet", "sixteenth-triplet"])
        );
        assert_eq!(
            settings["strum"]["enum"],
            serde_json::json!([0, 16, 32, 64, 128])
        );
        assert!(settings["low_root"].is_object());
        assert!(accompaniment_settings["strum"].is_object());
        assert_eq!(settings["rhythm"]["pattern"], "^[xXo.~ \\t|-]*$");
        assert_eq!(settings["rhythm"]["maxLength"], 4096);
        let description = crate::tool_exposure::concise_description(&tool.description);
        assert!(description.contains("Rhythm must use repeating grid steps"));
        assert!(description.contains("set_performance gate and swing_percent"));
    }

    #[test]
    fn invalid_nested_operations_return_field_guidance_without_dumping_schemas() {
        let error = command(
            "mixer_graph",
            &serde_json::json!({"operation":{"set_strip":{"track":2,"gain_db":-6}}}),
        )
        .unwrap_err();
        assert!(error.contains("arguments.operation.action"), "{error}");
        assert!(error.contains("set_strip"), "{error}");
        assert!(error.len() < 1000, "{}", error.len());
        let missing = command("mixer_graph", &serde_json::json!({})).unwrap_err();
        assert!(
            missing.contains("arguments.operation is required"),
            "{missing}"
        );
        assert!(missing.len() < 300, "{}", missing.len());
    }

    #[test]
    fn permission_context_explains_only_the_selected_mode() {
        use auris_session::agent_policy::{Mode, Policy};
        for mode in [
            Mode::ReadOnly,
            Mode::Plan,
            Mode::Edit,
            Mode::AutoReview,
            Mode::Bypass,
        ] {
            let text = permission_context(&Policy {
                mode,
                ..Default::default()
            });
            assert!(text.contains(mode.name()));
            assert_eq!(
                text.contains("document changes are denied"),
                matches!(mode, Mode::ReadOnly | Mode::Plan)
            );
            if matches!(mode, Mode::Edit | Mode::AutoReview | Mode::Bypass) {
                assert!(!text.contains("read-only"));
            }
        }
    }

    #[test]
    fn performance_edits_publish_bounded_units_and_partial_typed_settings() {
        let tools = definitions();
        let schema = &tools
            .iter()
            .find(|t| t.name == "set_performance")
            .unwrap()
            .parameters;
        let settings = &schema["properties"]["settings"]["properties"];
        assert_eq!(settings["gate"]["minimum"], 0.05);
        assert_eq!(settings["swing_percent"]["minimum"], 50);
        assert_eq!(settings["swing_percent"]["maximum"], 75);
        assert_eq!(settings["reset"]["maxItems"], 12);
        assert_eq!(settings["voicing"]["maximum"], 1);
        assert_eq!(settings["legato"]["maximum"], 1);
        assert_eq!(schema["properties"]["edits"]["maxItems"], 64);
        assert!(schema["properties"].get("preset").is_some());
        let parsed = command(
            "set_performance",
            &serde_json::json!({"clip":2,"settings":{"gate":0.5,"expression":{"delay_ms":-12}}}),
        )
        .unwrap()
        .unwrap();
        assert!(matches!(parsed, Command::SetPerformance { .. }));
        let batch = command(
            "set_performance",
            &serde_json::json!({"edits":[{"track":1,"preset":"piano_pop_comp","settings":{"legato":0.4}}]}),
        )
        .unwrap()
        .unwrap();
        assert!(matches!(batch, Command::SetPerformance { .. }));
        assert!(
            command(
                "set_performance",
                &serde_json::json!({"clip":2,"settings":{"pitch":{"unknown":1}}}),
            )
            .is_err()
        );
    }

    #[test]
    fn harmonize_arpeggiate_and_note_repeat_are_exposed_in_live_tool_schema_and_help() {
        let tools = definitions();
        let schema = &tools
            .iter()
            .find(|t| t.name == "set_performance")
            .unwrap()
            .parameters;
        let settings = &schema["properties"]["settings"]["properties"];
        assert!(settings.get("harmonize").is_some());
        assert!(settings.get("arpeggiate").is_some());
        assert!(settings.get("note_repeat").is_some());

        for payload in [
            serde_json::json!({"clip":1,"settings":{"harmonize":{"mode":"scale","interval":-3,"velocity":0.75}}}),
            serde_json::json!({"clip":1,"settings":{"arpeggiate":{"rate":"sixteenth","pattern":"up_down","octaves":2}}}),
            serde_json::json!({"clip":1,"settings":{"note_repeat":{"rate":"thirty_second","min_length":"quarter","curve":"crescendo"}}}),
        ] {
            let parsed = command("set_performance", &payload).unwrap().unwrap();
            assert!(matches!(parsed, Command::SetPerformance { .. }));
        }

        for tool_name in ["set_performance", "inspect_performance"] {
            let help_json = crate::catalog::tool_help::run(&crate::catalog::tool_help::Args {
                name: tool_name.into(),
                operation: None,
            })
            .unwrap();
            let help: serde_json::Value = serde_json::from_str(&help_json).unwrap();
            let stages = &help["stages"];
            for stage in ["harmonize", "arpeggiate", "note_repeat"] {
                assert!(
                    stages.get(stage).is_some(),
                    "{tool_name} help missing stage {stage}"
                );
                assert!(
                    stages[stage]["parameters"]
                        .as_object()
                        .is_some_and(|p| !p.is_empty()),
                    "{tool_name} help stage {stage} has no parameter descriptions"
                );
            }
        }
    }

    #[test]
    fn generated_phrases_are_available_as_flat_live_commands() {
        let args = serde_json::json!({"track":1,"part":"lead","start_bar":3,"bars":4,"seed":42});
        assert!(command("generate_phrase", &args).unwrap().is_some());
        let tools = definitions();
        let tool = tools
            .iter()
            .find(|tool| tool.name == "generate_phrase")
            .unwrap();
        assert_eq!(tool.parameters["properties"]["bars"]["maximum"], 1024);
        assert_eq!(
            tool.parameters["properties"]["part"]["enum"]
                .as_array()
                .unwrap()
                .len(),
            9
        );
        assert!(tool.parameters["properties"].get("project").is_none());
    }

    #[test]
    fn live_composition_and_vocal_workflows_are_callable_without_saved_project_arguments() {
        for (name, args) in [
            (
                "edit_harmony",
                serde_json::json!({"start_bar":1,"bars":4,"key":"D major","chords":"| I | IV | V | I |"}),
            ),
            (
                "edit_harmony",
                serde_json::json!({"start_bar":1,"bars":8,"chords":["I","vi","IV","V"]}),
            ),
            (
                "edit_harmony",
                serde_json::json!({"start_bar":5,"bars":8,"section":"Chorus"}),
            ),
            ("list_voices", serde_json::json!({})),
            ("inspect_singer", serde_json::json!({"track":1})),
            (
                "set_singer_voice",
                serde_json::json!({"track":1,"voice":"/voices/test.voicevox.json","speaker":"First"}),
            ),
            (
                "write_lyrics",
                serde_json::json!({"clip":2,"text":"桜","reading":"さくら"}),
            ),
            ("sing", serde_json::json!({"track":1,"seed":42})),
        ] {
            let definitions = definitions();
            assert!(
                definitions.iter().any(|tool| tool.name == name),
                "missing {name}"
            );
            assert!(command(name, &args).unwrap().is_some(), "unresolved {name}");
        }
    }

    #[test]
    fn automatic_transcription_is_absent_and_import_accepts_external_notes_only() {
        assert!(
            !definitions()
                .iter()
                .any(|d| matches!(d.name.as_str(), "transcribe_audio" | "create_piano_cover"))
        );
        let definition = definitions()
            .into_iter()
            .find(|d| d.name == transcription_import::NAME)
            .unwrap();
        assert!(
            definition.parameters["properties"]
                .get("draft_id")
                .is_none()
        );
        assert!(
            serde_json::from_value::<transcription_import::Args>(
                serde_json::json!({"draft_id":"old-draft"})
            )
            .is_err()
        );
    }

    #[test]
    fn track_kind_is_a_string_enum_and_array_errors_explain_the_field() {
        let tool = definitions()
            .into_iter()
            .find(|tool| tool.name == "add_track")
            .unwrap();
        assert_eq!(tool.parameters["properties"]["kind"]["type"], "string");
        assert_eq!(
            tool.parameters["properties"]["kind"]["enum"],
            serde_json::json!(["instrument", "drum", "singer", "audio", "bus"])
        );
        assert!(
            command(
                "add_track",
                &serde_json::json!({"name":"Drums", "kind":"drum"})
            )
            .unwrap()
            .is_some()
        );
        let error = command(
            "add_track",
            &serde_json::json!({"name":"Drums", "kind":["drum"]}),
        )
        .unwrap_err();
        assert!(
            error.contains("kind") && error.contains("string") && error.contains("drum"),
            "{error}"
        );
    }

    #[test]
    fn missing_unknown_and_wrongly_wrapped_fields_are_actionable() {
        for (args, expected) in [
            (
                serde_json::json!({"name":"Drums"}),
                "arguments.kind is required",
            ),
            (
                serde_json::json!({"name":"Drums","kind":"drum","instrument":"kit"}),
                "arguments.instrument is not accepted",
            ),
            (
                serde_json::json!({"name":"Drums","kind":"percussion"}),
                "kind must be one of",
            ),
            (
                serde_json::json!({"command":{"name":"Drums","kind":"drum"}}),
                "without action or command wrappers",
            ),
            (
                serde_json::json!([{"name":"Drums","kind":"drum"}]),
                "flat argument object",
            ),
        ] {
            let error = command("add_track", &args).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        assert!(
            command("list_instruments", &serde_json::json!({}))
                .unwrap()
                .is_none()
        );
    }
}
