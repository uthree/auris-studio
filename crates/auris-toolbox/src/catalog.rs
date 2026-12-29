//! Shared wire schemas and on-demand help for model clients.
use super::*;

/// Explain a likely field mismatch after a saved-project tool rejects its arguments.
/// This is diagnostic help, not a substitute for deserialization or session validation.
pub fn argument_error_hint(name: &str, arguments: &serde_json::Value) -> Option<String> {
    let definition = tool_catalog().into_iter().find(|tool| tool.name == name)?;
    super::live_agent::argument_hint(&definition.parameters, arguments, "arguments")
}

/// A model-facing tool definition, shared by both transports.
pub struct ToolDefinition {
    /// Exact callable name.
    pub name: String,
    /// Instructions for choosing and using the tool.
    pub description: String,
    /// JSON Schema for the tool's arguments.
    pub parameters: serde_json::Value,
    /// Validated synchronous execution, shared by saved-project transports.
    pub call: Box<dyn Fn(serde_json::Value) -> Result<String, String> + Send + Sync>,
}

/// Builds a self-contained argument schema without presentation-only metadata.
///
/// Small model tool templates often display only the properties, leaving references to
/// definitions unreadable. Inline those definitions while keeping required fields, tagged
/// unions, limits and nullability intact. Recursive types retain their necessary references.
pub fn parameter_schema<T: schemars::JsonSchema>() -> serde_json::Value {
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .with(|settings| settings.inline_subschemas = true)
        .with_transform(schemars::transform::RecursiveTransform(
            |schema: &mut schemars::Schema| {
                schema.remove("title");
                schema.remove("$schema");
                // Rust numeric formats are annotations, not portable JSON Schema bounds.
                // Preserve string formats such as date-time and all numeric constraints.
                let numeric_type = match schema.get("type") {
                    Some(serde_json::Value::String(kind)) => {
                        matches!(kind.as_str(), "number" | "integer")
                    }
                    Some(serde_json::Value::Array(kinds)) => {
                        kinds
                            .iter()
                            .any(|kind| kind == "number" || kind == "integer")
                            && kinds
                                .iter()
                                .all(|kind| kind == "number" || kind == "integer" || kind == "null")
                    }
                    _ => false,
                };
                if numeric_type
                    && schema
                        .get("format")
                        .and_then(|value| value.as_str())
                        .is_some_and(|format| {
                            matches!(
                                format,
                                "float"
                                    | "double"
                                    | "int8"
                                    | "uint8"
                                    | "int16"
                                    | "uint16"
                                    | "int32"
                                    | "uint32"
                                    | "int64"
                                    | "uint64"
                                    | "int128"
                                    | "uint128"
                                    | "int"
                                    | "uint"
                                    | "isize"
                                    | "usize"
                            )
                        })
                {
                    schema.remove("format");
                }
                // Schemars keeps doc comments on unit enum variants by emitting oneOf/const.
                // A plain string enum is easier for tool templates and small models to follow.
                // Only collapse branches with no other validation constraints.
                let choices = schema
                    .get("oneOf")
                    .and_then(|value| value.as_array())
                    .and_then(|variants| {
                        if variants.is_empty() {
                            return None;
                        }
                        variants
                            .iter()
                            .map(|variant| {
                                let object = variant.as_object()?;
                                if object.keys().any(|key| {
                                    !matches!(
                                        key.as_str(),
                                        "const" | "type" | "description" | "title"
                                    )
                                }) || object.get("type").is_some_and(|value| value != "string")
                                {
                                    return None;
                                }
                                object.get("const")?.as_str().map(String::from)
                            })
                            .collect::<Option<Vec<_>>>()
                    });
                if let Some(choices) = choices {
                    schema.remove("oneOf");
                    schema.insert("type".into(), "string".into());
                    schema.insert("enum".into(), serde_json::json!(choices));
                }
                // Tool templates may ignore oneOf while deciding how to display a field.
                // Every branch already requires an object, so this adds no restriction.
                if schema.get("type").is_none()
                    && schema
                        .get("oneOf")
                        .and_then(|value| value.as_array())
                        .is_some_and(|variants| {
                            !variants.is_empty()
                                && variants.iter().all(|variant| {
                                    variant.get("type").is_some_and(|kind| kind == "object")
                                })
                        })
                {
                    schema.insert("type".into(), "object".into());
                }
            },
        ))
        .into_generator()
        .into_root_schema_for::<T>();
    let mut value = serde_json::to_value(schema).expect("derived schemas serialize");
    if let Some(object) = value.as_object_mut() {
        object.remove("$schema");
        object.remove("title");
    }
    value
}

fn definition<T: schemars::JsonSchema + serde::de::DeserializeOwned + 'static>(
    name: &'static str,
    description: &'static str,
    run: fn(&T) -> Result<String, String>,
) -> ToolDefinition {
    let mut parameters = parameter_schema::<T>();
    if let Some(project) = parameters
        .get_mut("properties")
        .and_then(|p| p.get_mut("project"))
    {
        project["description"] =
            "Project path or project_id from create_project/open_project.".into();
    }
    ToolDefinition {
        name: name.into(),
        description: description.into(),
        parameters,
        call: Box::new(move |value| {
            let args = serde_json::from_value(value)
                .map_err(|error| format!("Invalid arguments for {name}: {error}"))?;
            run(&args)
        }),
    }
}

/// No arguments, said as a schema — for the reference and listing tools.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

/// Complete project-tool catalog. Transport tests compare their registrations to this list.
pub fn tool_catalog() -> Vec<ToolDefinition> {
    let mut tools = vec![
        definition::<open_project::Args>(
            open_project::NAME,
            open_project::DESCRIPTION,
            open_project::run,
        ),
        definition::<setup_tracks::Args>(
            setup_tracks::NAME,
            setup_tracks::DESCRIPTION,
            setup_tracks::run,
        ),
        definition::<discover_tools::Args>(
            discover_tools::NAME,
            discover_tools::DESCRIPTION,
            discover_tools::run,
        ),
        ToolDefinition {
            name: script_tools::NAME.into(),
            description: script_tools::DESCRIPTION.into(),
            parameters: parameter_schema::<script_tools::SavedArgs>(),
            call: Box::new(|args| {
                let args = serde_json::from_value(args)
                    .map_err(|error| format!("Invalid arguments for script_tools: {error}"))?;
                script_tools::saved(&ToolGroups::default(), args)
            }),
        },
        definition::<read_report::Args>(
            read_report::NAME,
            read_report::DESCRIPTION,
            read_report::run,
        ),
        definition::<create_project::Args>(
            create_project::NAME,
            create_project::DESCRIPTION,
            create_project::run,
        ),
        definition::<capabilities::Args>(
            capabilities::NAME,
            capabilities::DESCRIPTION,
            capabilities::run,
        ),
        definition::<analyze_music::Args>(
            analyze_music::NAME,
            analyze_music::DESCRIPTION,
            analyze_music::run,
        ),
        definition::<analyze_chords::Args>(
            analyze_chords::NAME,
            analyze_chords::DESCRIPTION,
            analyze_chords::run,
        ),
        definition::<transcribe_audio::Args>(
            transcribe_audio::NAME,
            transcribe_audio::DESCRIPTION,
            transcribe_audio::run,
        ),
        definition::<inspect_composition::Args>(
            inspect_composition::NAME,
            inspect_composition::DESCRIPTION,
            inspect_composition::run,
        ),
        definition::<search_documentation::Args>(
            search_documentation::NAME,
            search_documentation::DESCRIPTION,
            search_documentation::run,
        ),
        definition::<configure_plugin_paths::Args>(
            configure_plugin_paths::NAME,
            configure_plugin_paths::DESCRIPTION,
            configure_plugin_paths::run,
        ),
        definition::<analyze::Args>(analyze::NAME, analyze::DESCRIPTION, analyze::run),
        definition::<analyze_drum_kit::Args>(
            analyze_drum_kit::NAME,
            analyze_drum_kit::DESCRIPTION,
            analyze_drum_kit::run,
        ),
        definition::<section_gain::Args>(
            section_gain::NAME,
            section_gain::DESCRIPTION,
            section_gain::run,
        ),
        definition::<teach_progression::Args>(
            teach_progression::NAME,
            teach_progression::DESCRIPTION,
            teach_progression::run,
        ),
        definition::<forget_progression::Args>(
            forget_progression::NAME,
            forget_progression::DESCRIPTION,
            forget_progression::run,
        ),
        definition::<NoArgs>(
            list_progressions::NAME,
            list_progressions::DESCRIPTION,
            |_| Ok(list_progressions::run()),
        ),
        definition::<accompany::Args>(accompany::NAME, accompany::DESCRIPTION, accompany::run),
        definition::<tool_help::Args>(tool_help::NAME, tool_help::DESCRIPTION, tool_help::run),
        definition::<convert_track_to_audio::Args>(
            convert_track_to_audio::NAME,
            convert_track_to_audio::DESCRIPTION,
            convert_track_to_audio::run,
        ),
    ];
    let common = crate::session_tools::definitions();
    tools.extend(common);
    tools
}

/// Exact tool arguments, fetched when a model needs to correct a call.
pub mod tool_help {
    use super::*;
    /// The wire name.
    pub const NAME: &str = "tool_help";
    /// The model-facing description.
    pub const DESCRIPTION: &str = "Returns the argument schema, parameter explanations, examples, and related_docs topics for one tool. Set operation to an action/kind name for its exact schema with field explanations. Use before an unfamiliar edit or after an argument error; copy the field names and nesting, replacing example paths and selectors with the current project's values. Does not change files.";

    /// Embedded documentation topics relevant to one tool, surfaced on demand in `tool_help`.
    pub(crate) fn related_docs(name: &str) -> &'static [&'static str] {
        match name {
            "edit_notes" => &["note-ornaments", "shaping-notes", "independent-voices"],
            "edit_clip" => &["independent-voices", "piano-roll"],
            "set_performance" | "inspect_performance" => &["performance"],
            "set_instrument_params" | "inspect_instrument" => &[
                "named-techniques",
                "physical-instruments",
                "electric-guitar",
            ],
            "edit_clip_curve" => &["curve-generation", "curve-patterns", "independent-voices"],
            "edit_glissando" => &["piano-roll"],
            "edit_dynamics" => &["performance", "piano-roll"],
            "mixer_graph" => &["mixer-graph"],
            "automation" => &["curve-generation", "mixer-graph"],
            "write_lyrics" | "write_lyrics_batch" | "edit_lyrics" | "analyze_lyrics"
            | "repair_lyrics" | "lyric_accent" | "lyric_rhythm" | "sing" => &[
                "lyric-harness",
                "voicevox-pronunciation",
                "singing-backends",
            ],
            "list_voices"
            | "search_voices"
            | "set_singer_voice"
            | "measure_voice_range"
            | "inspect_singer" => &["singing-backends"],
            "edit_timeline" => &["song-timeline"],
            "setup_tracks" | "set_drum_assignment" | "search_drums" => {
                &["drums", "physical-instruments"]
            }
            "generate_phrase" | "generate_phrases" | "accompaniment" | "edit_recipe" => {
                &["composition", "agent-accompaniment"]
            }
            "script_tools" => &["agent-script-tools"],
            "sound_design" | "design_sfx" => &["sound-design-techniques"],
            "audio_assets" => &["agent-audio-assets"],
            "listen" => &["agent-listening"],
            "render" | "verify_render" => &["agent-audio-delivery"],
            "transcribe_audio" | "analyze_chords" | "import_transcription" => &["music-analysis"],
            _ => &[],
        }
    }
    /// The tool to explain.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Exact tool name, for example edit_clip, preview, automation or mixer_graph.
        pub name: String,
        /// Optional action/kind within the tool's operation field, for example set_strip.
        pub operation: Option<String>,
    }
    /// Returns only the requested tool's reference, keeping unrelated schemas out of context.
    pub fn run(args: &Args) -> Result<String, String> {
        let catalog = tool_catalog();
        let tool = catalog
            .iter()
            .find(|tool| tool.name == args.name)
            .ok_or_else(|| {
                format!(
                    "Unknown tool '{}'. Use discover_tools with a short query (for example edit_clip) to find its exact name.",
                    args.name.chars().take(80).collect::<String>()
                )
            })?;
        reference(args, &tool.name, &tool.description, &tool.parameters, false)
    }

    pub(crate) fn reference(
        args: &Args,
        name: &str,
        description: &str,
        parameters: &serde_json::Value,
        live: bool,
    ) -> Result<String, String> {
        if name == "edit_notes" && args.operation.as_deref() == Some("shape") {
            let mut schema = parameters.clone();
            let variants = schema
                .pointer_mut("/properties/input/oneOf/0/properties/edits/items/oneOf")
                .and_then(|v| v.as_array_mut())
                .ok_or("Missing inline edit schema")?;
            variants.retain(|v| v["properties"]["kind"]["const"] == "shape");
            if variants.is_empty() {
                return Err("Missing shape operation".into());
            }
            let mut example = serde_json::json!({"expected_revision":"copy-from-read_notes","input":{"kind":"inline","edits":[{"kind":"shape","clip":1,"settings":{"select":{"bars":[1,4]},"ramp":[0.4,0.9],"preview":true}}]}});
            if !live {
                example["project"] = "/absolute/path/Song/Song.auris".into()
            }
            return Ok(serde_json::json!({"name":name,"parameters":schema,"description":"Shape notes atomically. Use preview true on all edits first. Omit preview to write.","examples":[example]}).to_string());
        }
        let variants = parameters["properties"]["operation"]["oneOf"].as_array();
        let variant_name = |variant: &serde_json::Value| {
            ["action", "kind"]
                .into_iter()
                .find_map(|tag| variant["properties"][tag]["const"].as_str())
                .map(String::from)
        };
        let operations: Vec<_> = variants
            .into_iter()
            .flatten()
            .filter_map(variant_name)
            .collect();
        let mut schema = parameters.clone();
        if let Some(operation) = &args.operation {
            let selected = variants
                .into_iter()
                .flatten()
                .find(|variant| variant_name(variant).as_ref() == Some(operation))
                .ok_or_else(|| {
                    // A tool whose arguments are plain fields has no variants to list. Saying
                    // "choose from" and then nothing sent a real trial back for another guess.
                    if operations.is_empty() {
                        format!(
                            "{name} takes no operation; call tool_help with only name for its arguments"
                        )
                    } else {
                        format!(
                            "Unknown operation for {name}; choose from {}",
                            operations.join(", ")
                        )
                    }
                })?;
            schema["properties"]["operation"] = selected.clone();
        } else if !operations.is_empty() {
            // Operational tools have many variants; keep the overview compact until a specific
            // operation is requested. Plain tools (no `operation` field, such as `set_performance`
            // or `edit_notes`) keep their full field descriptions so parameter meanings are visible.
            crate::tool_exposure::compact_help_parameters(&mut schema);
        }
        let project = "/absolute/path/Song/Song.auris";
        let mut examples = match name {
            "script_tools" => serde_json::json!([
                {"operation":{"kind":"list","query":"compare"}},
                {"operation":{"kind":"inspect","name":"compare-timbres","version":"1"}},
                {"operation":{"kind":"register","manifest":{"name":"compare-timbres","version":"1","description":"Find the active project","runtime":"python","tools":["inspect_project"]},"source":"def main(auris, args):\n    return auris.call('inspect_project')"}},
                {"project":project,"operation":{"kind":"run","name":"compare-timbres","version":"1"}}
            ]),
            "sound_design" => serde_json::json!([
                {"project":project,"operation":{"kind":"analyze","source":{"kind":"file","path":"samples/kick.wav"},"profile":{}}},
                {"project":project,"operation":{"kind":"inspect_join","outgoing":{"source":{"kind":"clip","clip":2},"at_seconds":0.8},"incoming":{"source":{"kind":"clip","clip":2},"at_seconds":0.15}}},
                {"project":project,"operation":{"kind":"preview_instrument","track":1,"pitch":60,"profile":{}}}
            ]),
            "search_instruments" => serde_json::json!([
                {"project":project,"request":{"name":"piano","limit":5}},
                {"project":project,"request":{"targets":{"brightness":0.3,"attack":0.3,"sustain":0.8},"limit":5}},
                {"project":project,"request":{"audio":"samples/flute_melody.wav","limit":5}}
            ]),
            "mixer_graph" => serde_json::json!([
                {"project":project,"operation":{"action":"read"}},
                {"project":project,"operation":{"action":"set_strip","node":"track:1","gain_db":-6.0,"pan":0.25}},
                {"project":project,"operation":{"action":"add_output","source":"track:1","target":"track:2","gain_db":-12.0,"pre_fader":false}},
                {"project":project,"operation":{"action":"add_effect","input":"track:1","effect":"auris.fx.eq","params":{"hp_on":1.0,"hp_freq":90.0}}},
                {"project":project,"operation":{"action":"set_sidechain","effect":"effect:3","source":"track:2"}},
                {"project":project,"operation":{"action":"parameters","node":"effect:3"}},
                {"project":project,"operation":{"action":"set_parameters","node":"effect:3","params":{"threshold_db":-18.0,"ratio":4.0}}}
            ]),
            "set_instrument_params" => serde_json::json!([
                {"project":project,"edits":[{"track":1,"param":"technique","value":"Pizzicato"},{"track":2,"param":"finger_noise","value":0}]}
            ]),
            "set_performance" => serde_json::json!([
                {"project":project,"edits":[{"track":1,"preset":"funk_cutting_guitar","settings":{"strum":{"clock":"sixteenths","up_notes":3,"up_velocity":0.7}}},{"track":2,"preset":"piano_ballad","settings":{"legato":0.8,"voicing":0.6}}]}
            ]),
            "edit_clip_curve" => serde_json::json!([
                {"project":project,"clip":2,"curve":{"kind":"bend"},"operation":{"kind":"read"}},
                {"project":project,"clip":2,"curve":{"kind":"controller","number":11},"expected_revision":"copy-from-read","operation":{"kind":"generate","shape":{"start_tick":0,"end_tick":3840,"wave":"ease_in","from":0.4,"to":0.95,"resolution":16}}},
                {"project":project,"clip":2,"curve":{"kind":"bend"},"operation":{"kind":"list_patterns"}}
            ]),
            "add_track" => serde_json::json!([
                {"project":project,"name":"Reverb","kind":"bus"},
                {"project":project,"name":"Kit","kind":"drum"},
                {"project":project,"name":"Lead","kind":"instrument"}
            ]),
            "add_clip" => serde_json::json!([
                {"project":project,"track":1,"name":"Manual","start_bar":5,"bars":2},
                {"project":project,"track":1,"name":"Chorus","start_bar":17,"bars":8,"pickup_beats":1}
            ]),
            "listen" => serde_json::json!([
                {"project":project,"start_bar":1,"bars":4},
                {"project":project,"start_bar":1,"bars":4,"compare_to":"audition:copy-from-listen"}
            ]),
            "edit_clip" => serde_json::json!([
                {"project":project,"clip":2,"operation":{"kind":"resize","end_tick":30720}},
                {"project":project,"clip":2,"operation":{"kind":"copy","track":1,"start_tick":30720,"transpose":12}},
                {"project":project,"clip":2,"operation":{"kind":"loop","end_tick":61440}},
                {"project":project,"clip":2,"operation":{"kind":"isolate_voice","indices":[1,4],"expected_revision":"copy-from-read_notes"}}
            ]),
            "edit_glissando" => serde_json::json!([
                {"project":project,"clip":2,"operation":{"kind":"read"}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"write","path":[{"bar":4,"beat":3,"pitch":84},{"bar":4,"beat":4.5,"pitch":60}],"steps":"chord","velocity":0.8,"velocity_end":0.5,"legato":3.0}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"write","glissando":1,"steps":[0,2,4,7,9],"legato":2.0}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"bake","glissando":1}}
            ]),
            "edit_dynamics" => serde_json::json!([
                {"project":project,"clip":2,"operation":{"kind":"read"}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"write","bar":1,"beat":1,"mark_kind":"level","level":"p"}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"write","bar":2,"beat":1,"mark_kind":"crescendo","end_bar":4,"end_beat":1,"target":"f"}},
                {"project":project,"clip":2,"expected_revision":"copy-from-read","operation":{"kind":"remove","mark":1}}
            ]),
            "preview" => serde_json::json!([
                {"project":project,"range":{"start_bar":1,"bars":4}}
            ]),
            "automation" => serde_json::json!([
                {"project":project,"target":{"kind":"track_gain","track":1},"operation":{"kind":"read"}},
                {"project":project,"target":{"kind":"track_gain","track":1},"expected_revision":"copy-from-automation-read","operation":{"kind":"gain_ride","start_tick":76440,"full_tick":76640,"release_tick":76944,"end_tick":77280,"offset_db":-3}},
                {"project":project,"target":{"kind":"effect","node":"effect:2","param":"cutoff_hz"},"expected_revision":"copy-from-automation-read","operation":{"kind":"generate","shape":{"start_tick":0,"end_tick":15360,"wave":"ease_in","from":400,"to":6000,"resolution":16}}},
                {"project":project,"target":{"kind":"track_gain","track":1},"expected_revision":"copy-from-automation-read","operation":{"kind":"set","points":[{"at_tick":0,"value":-12}],"replace":false,"curve":"linear"}}
            ]),
            "history" => serde_json::json!([
                {"operation":{"kind":"read"}},
                {"operation":{"kind":"undo","group":1,"expected_revision":12}}
            ]),
            "compose_cue" => serde_json::json!([
                {"project":project,"cue":{"kind":"victory","lead":1,"chords":2,"bass":3,"seed":0}},
                {"project":project,"cue":{"kind":"item","seconds":2.5,"at_bar":9,"lead":1}}
            ]),
            "render" => serde_json::json!([
                {"project":project,"destination":{"kind":"mix","path":"renders/theme.ogg"}},
                {"project":project,"destination":{"kind":"sections","folder":"sfx/v1"},"format":"ogg","trim_silence":true,"mono":true,"normalize_peak_db":-1},
                {"project":project,"destination":{"kind":"mix","path":"bgm/field.ogg"},"intro_loop":true,"normalize_lufs":-16}
            ]),
            "design_sfx" => serde_json::json!([
                {"project":project,"track":1,"design":{"kind":"generate","category":"pickup","seed":7}},
                {"project":project,"track":1,"design":{"kind":"mutate","seed":8,"amount":0.1}}
            ]),
            "plugin_state" => serde_json::json!([
                {"project":project,"track":1,"operation":{"kind":"read"}},
                {"project":project,"track":1,"operation":{"kind":"write","expected_revision":"copy-from-read","encoding":"utf8","state":"complete state in the plugin's format"}}
            ]),
            "read_notes" => serde_json::json!([
                {"project":project,"clips":[{"clip":1},{"clip":2,"offset":128}]}
            ]),
            "edit_notes" => serde_json::json!([
                {"project":project,"expected_revision":"copy-from-read_notes","input":{"kind":"inline","edits":[{"kind":"patch","clip":1,"add":[{"pitch":60,"bar":1,"beat":1,"length_beats":1,"velocity":0.75}]}]}},
                {"project":project,"expected_revision":"copy-from-read_notes","input":{"kind":"inline","edits":[{"kind":"ornament","clip":1,"figure":"trill","indices":[0],"step_ticks":120,"interval":2}]}},
                {"project":project,"expected_revision":"copy-from-read_notes","input":{"kind":"inline","edits":[{"kind":"shape","clip":1,"settings":{"preview":true,"select":{"bars":[1,4]},"ramp":[0.45,0.9]}}]}}
            ]),
            "edit_lyrics" => serde_json::json!([
                {"project":project,"operation":{"kind":"write","lines":[{"text":"夜空に咲く光","start_bar":1,"start_beat":1,"end_bar":3,"end_beat":1}]}},
                {"project":project,"operation":{"kind":"clear","start_bar":1,"bars":4}}
            ]),
            "write_lyrics" => serde_json::json!([
                {"project":project,"clip":2,"text":"桜咲いた","reading":"さくらさいた"}
            ]),
            "write_lyrics_batch" => serde_json::json!([
                {"project":project,"writes":[{"clip":2,"text":"桜咲いた","reading":"さくらさいた"},{"clip":3,"text":"風が吹く","reading":"かぜがふく"}]}
            ]),
            "generate_phrase" => serde_json::json!([
                {"project":project,"track":4,"part":"drums","start_bar":1,"bars":8,"settings":{"groove":"eight-beat","density":0.5,"fill":0.5}},
                {"project":project,"track":2,"part":"chords","start_bar":1,"bars":8,"settings":{"voices":4,"strum":0,"density":0.5}}
            ]),
            "generate_phrases" => serde_json::json!([
                {"project":project,"phrases":[
                    {"track":4,"part":"drums","start_bar":1,"bars":8,"settings":{"groove":"eight-beat","density":0.45}},
                    {"track":4,"part":"drums","start_bar":9,"bars":8,"settings":{"groove":"open-rock","density":0.7,"fill":0.7}},
                    {"track":3,"part":"bass","start_bar":1,"bars":8,"settings":{"figure":"approach","density":0.5}},
                    {"track":2,"part":"chords","start_bar":1,"bars":8,"settings":{"figure":"charleston","voices":4,"strum":0,"foreground_clips":[10]}}
                ]}
            ]),
            _ => serde_json::json!([]),
        };
        if live {
            for example in examples.as_array_mut().unwrap() {
                example.as_object_mut().unwrap().remove("project");
            }
        }
        if let Some(operation) = &args.operation {
            examples.as_array_mut().unwrap().retain(|example| {
                let value = &example["operation"];
                value["action"].as_str().or_else(|| value["kind"].as_str()) == Some(operation)
            });
        }
        let mut payload = serde_json::json!({
            "name": name,
            "description": description,
            "parameters": schema,
            "operations": operations,
            "examples": examples,
        });
        let docs = related_docs(name);
        if !docs.is_empty() {
            payload["related_docs"] = serde_json::json!(docs);
        }
        if matches!(name, "set_performance" | "inspect_performance") {
            // Expose the canonical performance stage and parameter descriptions from `auris-core`
            // so the agent sees the exact same semantics shown in UI hover tooltips.
            let stages: serde_json::Map<String, serde_json::Value> =
                auris_session::prelude::PerformanceKind::ALL
                    .iter()
                    .map(|&kind| {
                        let params: serde_json::Map<String, serde_json::Value> = kind
                            .descriptors()
                            .into_iter()
                            .filter(|d| !d.description.is_empty())
                            .map(|d| (d.key.into_owned(), d.description.into_owned().into()))
                            .collect();
                        (
                            kind.key().to_string(),
                            serde_json::json!({
                                "description": kind.description(),
                                "parameters": params,
                            }),
                        )
                    })
                    .collect();
            payload["stages"] = serde_json::Value::Object(stages);
        }
        Ok(payload.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_for_a_tool_without_operations_says_so_instead_of_an_empty_choice_list() {
        let catalog = tool_catalog();
        let (plain, operational): (Vec<_>, Vec<_>) = catalog
            .iter()
            .partition(|tool| tool.parameters["properties"]["operation"]["oneOf"].is_null());
        assert!(!plain.is_empty() && !operational.is_empty());
        for tool in plain {
            let error = tool_help::run(&tool_help::Args {
                name: tool.name.clone(),
                operation: Some("analysis".into()),
            })
            .unwrap_err();
            assert_eq!(
                error,
                format!(
                    "{} takes no operation; call tool_help with only name for its arguments",
                    tool.name
                )
            );
        }
        let tool = operational[0];
        let error = tool_help::run(&tool_help::Args {
            name: tool.name.clone(),
            operation: Some("not-an-operation".into()),
        })
        .unwrap_err();
        assert!(
            error.starts_with(&format!(
                "Unknown operation for {}; choose from ",
                tool.name
            )) && error
                .split("choose from ")
                .nth(1)
                .is_some_and(|choices| !choices.is_empty()),
            "{error}"
        );
    }

    #[test]
    fn catalog_names_are_unique_and_help_preserves_each_exact_schema() {
        let catalog = tool_catalog();
        let names: std::collections::BTreeSet<_> =
            catalog.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names.len(), catalog.len());
        for tool in catalog {
            let help: serde_json::Value = serde_json::from_str(
                &tool_help::run(&tool_help::Args {
                    name: tool.name.clone(),
                    operation: None,
                })
                .unwrap(),
            )
            .unwrap();
            let mut expected = tool.parameters.clone();
            if !expected["properties"]["operation"]["oneOf"].is_null() {
                crate::tool_exposure::compact_help_parameters(&mut expected);
            }
            assert_eq!(help["parameters"], expected);
            if let Some(docs) = help.get("related_docs").and_then(|v| v.as_array()) {
                for topic in docs {
                    let topic = topic.as_str().expect("related_docs entries are strings");
                    assert!(
                        crate::search_documentation::has_topic(topic),
                        "tool {} references unknown doc topic {}",
                        tool.name,
                        topic
                    );
                }
            }
            if crate::session_tools::definitions()
                .iter()
                .any(|definition| definition.name == tool.name)
            {
                for example in help["examples"].as_array().unwrap() {
                    let mut example = example.clone();
                    example.as_object_mut().unwrap().remove("project");
                    assert!(
                        crate::live_agent::command(&tool.name, &example)
                            .unwrap()
                            .is_some(),
                        "{}",
                        tool.name
                    );
                }
            }
        }
    }

    #[test]
    fn operation_help_is_bounded_and_retains_exact_field_constraints() {
        let catalog = tool_catalog();
        let definition = catalog
            .iter()
            .find(|tool| tool.name == "mixer_graph")
            .unwrap();
        let request = tool_help::Args {
            name: "mixer_graph".into(),
            operation: Some("set_strip".into()),
        };
        let help = tool_help::run(&request).unwrap();
        assert!(help.len() < 6000, "{}", help.len());
        let help: serde_json::Value = serde_json::from_str(&help).unwrap();
        let original = definition.parameters["properties"]["operation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|variant| variant["properties"]["action"]["const"] == "set_strip")
            .unwrap();
        assert_eq!(help["parameters"]["properties"]["operation"], *original);
        assert_eq!(
            help["parameters"]["properties"]["project"],
            definition.parameters["properties"]["project"]
        );
        let invalid = tool_help::Args {
            operation: Some("guessed_action".into()),
            ..request
        };
        assert!(tool_help::run(&invalid).unwrap_err().contains("set_strip"));
    }

    #[test]
    fn canonical_creation_and_clip_edits_reject_guessed_fields() {
        for (name, args) in [
            ("add_track", serde_json::json!({"name":"Kit","drums":true})),
            ("add_clip", serde_json::json!({"track":1,"bars":1})),
            ("preview", serde_json::json!({"start_bar":1,"bars":1})),
            (
                "edit_clip",
                serde_json::json!({"clip":1,"operation":{"kind":"resize","end_tick":3840,"bar":2}}),
            ),
        ] {
            assert!(crate::live_agent::command(name, &args).is_err(), "{name}");
        }
        let root = crate::parameter_schema::<auris_session::live_agent::Command>();
        assert!(!root.to_string().contains("\"$ref\""));
    }
}
