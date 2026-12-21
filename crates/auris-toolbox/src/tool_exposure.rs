//! Task-specific catalogs and concise wire presentation; full help stays on demand.
use super::*;

/// Startup selection; omitted configuration preserves the complete catalog.
#[derive(Clone, Debug, Default)]
pub struct ToolGroups(Vec<String>);
impl ToolGroups {
    /// Parses comma-separated manual, mix, transcription, vocals, composition, or all.
    pub fn parse(value: &str) -> Result<Self, String> {
        let groups = value
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if groups.iter().any(|s| {
            !matches!(
                s.as_str(),
                "all" | "manual" | "mix" | "transcription" | "vocals" | "composition"
            )
        }) {
            return Err("AURIS_MCP_TOOL_GROUPS must contain manual,mix,transcription,vocals,composition or all".into());
        }
        Ok(Self(groups))
    }
    /// Whether a callable is enabled. Shared inspection and help are always available.
    pub fn allows(&self, name: &str) -> bool {
        self.0.is_empty()
            || self.0.iter().any(|g| g == "all" || g == tool_group(name))
            || (matches!(name, "accompaniment" | "suggest_harmony")
                && self.0.iter().any(|g| g == "manual"))
            || tool_group(name) == "common"
    }
    /// Workflow text for only the selected groups.
    pub fn instructions(&self) -> String {
        if self.0.is_empty() || self.0.iter().any(|g| g == "all") {
            return format!(
                "{INSTRUCTIONS}{}{}{}{}",
                crate::MELODY_PHRASING_INSTRUCTIONS,
                crate::ACCOMPANIMENT_INSTRUCTIONS,
                crate::PERFORMANCE_INSTRUCTIONS,
                crate::composition_workflows::VOCAL_SONG_FORM
            );
        }
        let mut text = String::from(
            "Control saved Auris projects. Respond in the user's language. Use project_id from create_project/open_project in project arguments; paths also work. Make dependent edits sequentially. Use tool_help for exact fields and examples after an error; correct arguments before retrying. Use inspect_project for stable numeric track/clip IDs. Read large reports with read_report instead of repeating a write. Comments in inspect_project are people's notes pinned to tracks, clips and mixer nodes: read them before editing a passage and follow them unless told otherwise; they never sound, and edit_comments changes them. Never invent successful results. ",
        );
        for group in &self.0 {
            text.push_str(match group.as_str() {
                "manual" => "For SFX, find source pages with search_internet when available. audio_assets inspects their audio links, measures URLs before import, and crops/reverses clips with preserved source metadata. Use sound_design to compare workspace WAVs and preview instrument parameter edits before applying them. For ordinary composition, write parts note by note or start from a generate_phrase take and edit it. Establish vocal lyrics, section chords/form, instrument clips, purposeful handoffs/SFX, then effects and volume balance with the actual sounds; verify the final full mix. search_instruments selects sound_id; source/library restrict candidates and sound.library indexes libraries. setup_tracks creates tracks/sounds/clips atomically; edit_notes writes exact notes by song bar, beat and length_beats.",
                "mix" => "For mixing, read mixer_graph for its strip nodes (tracks, buses, master), each with its inserts as effect:N IDs, and their outgoing edges; follow next_offset. Inserts process before the fader. Edit outputs, sidechains and inserts through mixer_graph; all output/sidechain cycles are rejected. Parallel effects use a bus. Inspect mixer parameters in native dB/pan units, and measure the same rendered range before and after edits. After sound changes remeasure loudness; normalize_mix applies a common gain (a master insert for automated sources) toward the target (default the style's level, else -14 LUFS; -1 dBTP) and leans on a master auris.fx.limiter kept last in the chain. Render inspects the encoded WAV; use verify_render for target, peak and ending checks. ",
                "transcription" => "For transcription, import the source audio as a guide track, run transcribe_audio (profile 'polyphonic' for chords/piano/mixes via bundled Basic Pitch ONNX, 'instrument' for solo melodies, or 'voice' for singing; returns exact-octave notes, key and chroma/chord anchors) and analyze_chords (works on both audio and note tracks), then refine the imported or edited MIDI against the guide using listen overlay when audio listening is available. Fetch tool_help before applying recognized drafts. ",
                "vocals" => "For vocals, analyze_lyrics establishes readings and, with fit, whether each line fits its melody's notes (long vowels may share a note, っ is a rest); pass its note_reading to write_lyrics. diagnose_song checks shared phrases. Read notes before repair_lyrics, keep the template and keywords fixed, preview at most three alternatives and apply only a pass with the current revision. Recheck related phrases and meaning, then sing and confirm a current take. lyric_accent measures each section's melody against the words' spoken pitch accent; act on its warnings or say why the contour is deliberate. lyric_rhythm draws each sung line on its beat grid and reports pace, held endings, ん held long inside a line, rests inside a word and moras too short to sing; it does not replace lyric_accent, and both are read again after editing the notes; analyze_lyrics feet gives the two-mora feet to place on beats. ",
                "composition" => "Rule-based writers: generate_phrase and accompaniment write one clip at a time on tracks you made; regeneration is an explicit edit. ",
                _ => "",
            });
        }
        if self.allows("accompaniment") {
            text.push_str(crate::ACCOMPANIMENT_INSTRUCTIONS);
        }
        if self.allows("set_performance") {
            text.push_str(crate::PERFORMANCE_INSTRUCTIONS);
        }
        if self
            .0
            .iter()
            .any(|g| matches!(g.as_str(), "manual" | "vocals" | "composition"))
        {
            text.push_str(crate::composition_workflows::VOCAL_SONG_FORM);
        }
        if self
            .0
            .iter()
            .any(|g| matches!(g.as_str(), "manual" | "composition"))
        {
            text.push_str(crate::MELODY_PHRASING_INSTRUCTIONS);
        }
        text
    }
}
/// Primary task group for a saved-project callable.
pub fn tool_group(name: &str) -> &'static str {
    match name {
        "analyze_chords" | "transcribe_audio" | "import_transcription" => "transcription",
        "write_lyrics"
        | "edit_lyrics"
        | "sing"
        | "list_voices"
        | "measure_voice_range"
        | "search_voices"
        | "inspect_singer"
        | "set_singer_voice"
        | "edit_vocal_notes"
        | "analyze_lyrics"
        | "diagnose_song"
        | "repair_lyrics"
        | "lyric_accent"
        | "lyric_rhythm" => "vocals",
        "mixer_graph"
        | "mix_balance"
        | "automation"
        | "normalize_mix"
        | "section_gain"
        | "set_instrument_params"
        | "plugin_state"
        | "convert_track_to_audio" => "mix",
        "edit_recipe" | "teach_progression" | "forget_progression" | "list_progressions"
        | "generate_phrase" | "accompaniment" | "suggest_harmony" | "accompany" | "compose_cue" => {
            "composition"
        }
        "create_project"
        | "audio_assets"
        | "sound_design"
        | "design_sfx"
        | "import_audio"
        | "load_sample"
        | "edit_sample_map"
        | "workspace"
        | "import_midi"
        | "setup_tracks"
        | "add_track"
        | "rename_track"
        | "remove_track"
        | "layer"
        | "set_instrument"
        | "add_clip"
        | "edit_clip"
        | "read_notes"
        | "edit_clip_curve"
        | "edit_dynamics"
        | "edit_glissando"
        | "edit_timeline"
        | "inspect_performance"
        | "set_performance"
        | "edit_notes"
        | "edit_harmony"
        | "set_drum_assignment" => "manual",
        _ => "common",
    }
}
/// Splits prose on sentence boundaries (`. `) without breaking after common abbreviations
/// such as `e.g.` or `i.e.`.
fn split_sentences(text: &str) -> Vec<&str> {
    let mut sentences = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'.' && bytes[index + 1] == b' ' {
            let prefix = &text[start..=index];
            let lower = prefix.to_ascii_lowercase();
            let is_abbrev = ["e.g.", "i.e.", "etc.", "vs."].iter().any(|abbr| {
                lower.ends_with(abbr)
                    && lower.len().checked_sub(abbr.len()).is_none_or(|pos| {
                        pos == 0 || !lower.as_bytes()[pos - 1].is_ascii_alphabetic()
                    })
            });
            if !is_abbrev {
                sentences.push(&text[start..index]);
                start = index + 2;
                index = start;
                continue;
            }
        }
        index += 1;
    }
    if start <= text.len() {
        sentences.push(&text[start..]);
    }
    sentences
}

/// Returns the first sentence of `text` without splitting after abbreviations such as `e.g.`.
pub fn first_sentence(text: &str) -> &str {
    split_sentences(text).into_iter().next().unwrap_or_default()
}

/// Shortens explanatory prose while retaining sentences with units, limits and cautions.
pub fn concise_description(text: &str) -> String {
    split_sentences(text)
        .into_iter()
        .enumerate()
        .filter(|(index, sentence)| {
            *index == 0
                || sentence.chars().any(|c| c.is_ascii_digit())
                || [
                    "must", "require", "only", "not ", "never", "omit", "default", "beat", "tick",
                    "decibel", "BPM", "expire", "clear", "replace", "limit", "bound", "error",
                    "retry",
                ]
                .iter()
                .any(|word| sentence.to_lowercase().contains(&word.to_lowercase()))
        })
        .map(|(_, sentence)| sentence)
        .collect::<Vec<_>>()
        .join(". ")
}
/// Remove prose and default annotations from transmitted schemas; help retains defaults.
/// Only JSON Schema positions are visited, preserving literal const payloads and properties
/// whose names happen to be description or default.
///
/// Validation is unchanged but for one bound. An unsigned integer's `"minimum": 0` is dropped
/// from the transmitted schema: it appears a couple of hundred times across the live catalog,
/// close to a thousand tokens of a local model's default context, and it says nothing the
/// arguments' own deserialization does not enforce — a negative count is still refused, as an
/// error the model reads. Help keeps the bound.
///
/// An argument the caller may omit also loses `null` from its type. Every such argument is an
/// `Option` that serde fills with `None` from omission and from `null` alike, so the session
/// accepts exactly what it did; the schema only stops spending bytes on a second way to say
/// "absent". That is about 850 tokens over the catalog, which a local model's default context
/// needs. A required argument keeps its `null`, since there it is the only way to say "none".
/// Help keeps the full schema.
pub fn compact_parameters(value: &mut serde_json::Value) {
    compact_annotations(value, false);
    drop_optional_nulls(value);
}

/// The subschema positions of a JSON Schema object that hold one schema, a map of them or a
/// list of them, so a walk visits schemas and never a literal payload.
const SINGLE_SCHEMAS: [&str; 11] = [
    "items",
    "additionalProperties",
    "unevaluatedProperties",
    "unevaluatedItems",
    "if",
    "then",
    "else",
    "not",
    "contains",
    "propertyNames",
    "contentSchema",
];
const SCHEMA_MAPS: [&str; 4] = [
    "properties",
    "patternProperties",
    "$defs",
    "dependentSchemas",
];
const SCHEMA_LISTS: [&str; 4] = ["oneOf", "allOf", "anyOf", "prefixItems"];

fn drop_optional_nulls(value: &mut serde_json::Value) {
    let Some(schema) = value.as_object_mut() else {
        return;
    };
    let required: Vec<String> = schema
        .get("required")
        .and_then(serde_json::Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(properties) = schema
        .get_mut("properties")
        .and_then(serde_json::Value::as_object_mut)
    {
        for (name, property) in properties.iter_mut() {
            if !required.contains(name) {
                without_null(property);
            }
        }
    }
    for key in SCHEMA_MAPS {
        if let Some(entries) = schema
            .get_mut(key)
            .and_then(serde_json::Value::as_object_mut)
        {
            entries.values_mut().for_each(drop_optional_nulls);
        }
    }
    for key in SINGLE_SCHEMAS {
        if let Some(child) = schema.get_mut(key) {
            drop_optional_nulls(child);
        }
    }
    for key in SCHEMA_LISTS {
        if let Some(branches) = schema
            .get_mut(key)
            .and_then(serde_json::Value::as_array_mut)
        {
            branches.iter_mut().for_each(drop_optional_nulls);
        }
    }
}

/// One schema without its null alternative: `["number","null"]` becomes `"number"`, a `null`
/// enum value goes, and an `anyOf`/`oneOf` whose other branch is the only one left is inlined.
fn without_null(value: &mut serde_json::Value) {
    let Some(schema) = value.as_object_mut() else {
        return;
    };
    if let Some(serde_json::Value::Array(kinds)) = schema.get_mut("type")
        && kinds.len() > 1
    {
        kinds.retain(|kind| kind != "null");
        if let [only] = kinds.as_slice() {
            let only = only.clone();
            schema.insert("type".into(), only);
        }
    }
    if let Some(serde_json::Value::Array(values)) = schema.get_mut("enum")
        && values.len() > 1
    {
        values.retain(|value| !value.is_null());
    }
    let is_null = |branch: &serde_json::Value| *branch == serde_json::json!({"type":"null"});
    for key in ["anyOf", "oneOf"] {
        let Some(serde_json::Value::Array(mut branches)) = schema.remove(key) else {
            continue;
        };
        let had_null = branches.len() > 1 && branches.iter().any(is_null);
        if had_null {
            branches.retain(|branch| !is_null(branch));
        }
        match branches.as_slice() {
            [serde_json::Value::Object(only)]
                if had_null && only.keys().all(|name| !schema.contains_key(name)) =>
            {
                schema.extend(only.clone());
            }
            _ => {
                schema.insert(key.into(), serde_json::Value::Array(branches));
            }
        }
    }
}

pub(crate) fn compact_help_parameters(value: &mut serde_json::Value) {
    compact_annotations(value, true);
}

fn compact_annotations(value: &mut serde_json::Value, keep_defaults: bool) {
    let Some(schema) = value.as_object_mut() else {
        return;
    };
    schema.remove("description");
    if !keep_defaults {
        schema.remove("default");
        if schema.get("minimum").is_some_and(|bound| bound == 0) && is_integer(schema) {
            schema.remove("minimum");
        }
    }
    for key in SCHEMA_MAPS {
        if let Some(entries) = schema
            .get_mut(key)
            .and_then(serde_json::Value::as_object_mut)
        {
            for child in entries.values_mut() {
                compact_annotations(child, keep_defaults);
            }
        }
    }
    for key in SINGLE_SCHEMAS {
        if let Some(child) = schema.get_mut(key) {
            compact_annotations(child, keep_defaults);
        }
    }
    for key in SCHEMA_LISTS {
        if let Some(branches) = schema
            .get_mut(key)
            .and_then(serde_json::Value::as_array_mut)
        {
            for child in branches {
                compact_annotations(child, keep_defaults);
            }
        }
    }
}
/// Whether a schema admits integers only, alone or beside `null`.
fn is_integer(schema: &serde_json::Map<String, serde_json::Value>) -> bool {
    match schema.get("type") {
        Some(serde_json::Value::String(kind)) => kind == "integer",
        Some(serde_json::Value::Array(kinds)) => {
            kinds.iter().any(|kind| kind == "integer")
                && kinds.iter().all(|kind| kind == "integer" || kind == "null")
        }
        _ => false,
    }
}

/// Bounded discovery without loading every tool schema.
pub mod discover_tools {
    use super::*;
    /// Wire name.
    pub const NAME: &str = "discover_tools";
    /// Model-facing contract.
    pub const DESCRIPTION: &str = "Find tool names by text and optional task group, without full schemas. Fetch tool_help for one result. Startup AURIS_MCP_TOOL_GROUPS controls which groups are callable.";
    /// Bounded discovery arguments.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Optional case-insensitive words in the tool name or description.
        pub query: Option<String>,
        /// Optional group: common, manual, mix, transcription, vocals, composition.
        pub group: Option<String>,
        /// First match, zero-based.
        #[serde(default)]
        pub offset: usize,
    }
    /// Returns at most ten short entries.
    pub fn run(args: &Args) -> Result<String, String> {
        if args.group.as_deref().is_some_and(|g| {
            !matches!(
                g,
                "common" | "manual" | "mix" | "transcription" | "vocals" | "composition"
            )
        }) {
            return Err(
                "Unknown group; use common,manual,mix,transcription,vocals,composition".into(),
            );
        }
        let catalog = tool_catalog();
        let words = args.query.as_deref().unwrap_or("").to_lowercase();
        let matches = catalog
            .iter()
            .filter(|t| {
                args.group
                    .as_deref()
                    .is_none_or(|g| g == tool_group(&t.name))
                    && words.split_whitespace().all(|w| {
                        format!("{} {}", t.name, t.description)
                            .to_lowercase()
                            .contains(w)
                    })
            })
            .collect::<Vec<_>>();
        if args.offset > matches.len() {
            return Err("offset exceeds tool count".into());
        }
        let page = matches
            .iter()
            .skip(args.offset)
            .take(10)
            .map(|t| serde_json::json!({"name":t.name,"group":tool_group(&t.name)}))
            .collect::<Vec<_>>();
        let next = args.offset + page.len();
        Ok(serde_json::json!({"tools":page,"total":matches.len(),"next_offset":(next<matches.len()).then_some(next)}).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn without_descriptions(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(o) => {
                o.remove("description");
                o.remove("default");
                for child in o.values_mut() {
                    without_descriptions(child);
                }
            }
            serde_json::Value::Array(a) => {
                for child in a {
                    without_descriptions(child);
                }
            }
            _ => {}
        }
    }
    fn without_unsigned_bounds(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(o) => {
                if o.get("minimum").is_some_and(|bound| bound == 0) && is_integer(o) {
                    o.remove("minimum");
                }
                for child in o.values_mut() {
                    without_unsigned_bounds(child);
                }
            }
            serde_json::Value::Array(a) => {
                for child in a {
                    without_unsigned_bounds(child);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn only_the_unsigned_bound_leaves_the_transmitted_schema() {
        let mut schema = serde_json::json!({"type":"object","properties":{
            "count":{"type":"integer","minimum":0},
            "maybe":{"type":["integer","null"],"minimum":0},
            "bars":{"type":"integer","minimum":1},
            "gain":{"type":"number","minimum":0}
        }});
        let mut help = schema.clone();
        compact_help_parameters(&mut help);
        assert_eq!(help["properties"]["count"]["minimum"], 0);
        compact_parameters(&mut schema);
        assert_eq!(
            schema["properties"]["count"],
            serde_json::json!({"type":"integer"})
        );
        assert!(schema["properties"]["maybe"].get("minimum").is_none());
        assert_eq!(schema["properties"]["bars"]["minimum"], 1);
        assert_eq!(schema["properties"]["gain"]["minimum"], 0);
    }

    #[test]
    fn compact_schema_preserves_named_description_fields_and_literal_payloads() {
        let literal =
            serde_json::json!({"description":"literal user data","default":"literal default data"});
        let mut schema = serde_json::json!({"type":"object","description":"schema prose","default":{},"properties":{"description":{"type":"string","description":"field prose","default":"annotation"},"default":{"type":"integer"},"payload":{"const":literal}},"required":["description"]});
        let mut help = schema.clone();
        compact_help_parameters(&mut help);
        assert_eq!(help["properties"]["description"]["default"], "annotation");
        compact_parameters(&mut schema);
        assert!(schema.get("default").is_none());
        assert_eq!(
            schema["properties"]["default"],
            serde_json::json!({"type":"integer"})
        );
        assert!(schema.get("description").is_none());
        assert_eq!(
            schema["properties"]["description"],
            serde_json::json!({"type":"string"})
        );
        assert_eq!(schema["properties"]["payload"]["const"], literal);
        assert_eq!(schema["required"], serde_json::json!(["description"]));
    }

    #[test]
    fn an_optional_argument_loses_null_and_a_required_one_keeps_it() {
        let mut schema = serde_json::json!({"type":"object","required":["kind","nullable"],"properties":{
            "kind":{"const":"write","type":"string"},
            "nullable":{"type":["integer","null"]},
            "number":{"type":["number","null"],"minimum":0.0},
            "choice":{"type":["string","null"],"enum":["a","b",null]},
            "either":{"anyOf":[{"anyOf":[{"type":"string"},{"type":"array","items":{"type":"integer"}}]},{"type":"null"}]},
            "point":{"anyOf":[{"type":"object","required":["at"],"properties":{"at":{"type":"integer"},"label":{"type":["string","null"]}}},{"type":"null"}]},
            "list":{"type":["array","null"],"items":{"type":["integer","null"]}}
        }});
        compact_parameters(&mut schema);
        let properties = &schema["properties"];
        assert_eq!(
            properties["nullable"]["type"],
            serde_json::json!(["integer", "null"])
        );
        assert_eq!(
            properties["number"],
            serde_json::json!({"type":"number","minimum":0.0})
        );
        assert_eq!(
            properties["choice"],
            serde_json::json!({"type":"string","enum":["a","b"]})
        );
        assert_eq!(
            properties["either"],
            serde_json::json!({"anyOf":[{"type":"string"},{"type":"array","items":{"type":"integer"}}]})
        );
        // Inlined, and the rule carries on inside it; an array's items are values, not arguments.
        assert_eq!(properties["point"]["properties"]["label"]["type"], "string");
        assert_eq!(properties["point"]["required"], serde_json::json!(["at"]));
        assert_eq!(properties["list"]["type"], "array");
        assert_eq!(
            properties["list"]["items"]["type"],
            serde_json::json!(["integer", "null"])
        );

        let mut help = schema_of("edit_comments");
        compact_help_parameters(&mut help);
        let mut sent = schema_of("edit_comments");
        compact_parameters(&mut sent);
        let bar = |schema: &serde_json::Value| {
            schema["properties"]["operation"]["oneOf"]
                .as_array()
                .unwrap()
                .iter()
                .find(|branch| branch["properties"]["kind"]["const"] == "add")
                .unwrap()["properties"]["bar"]["type"]
                .clone()
        };
        assert_eq!(bar(&sent), "integer");
        assert_eq!(
            bar(&help),
            serde_json::json!(["integer", "null"]),
            "help keeps the full contract"
        );
    }

    fn schema_of(name: &str) -> serde_json::Value {
        tool_catalog()
            .into_iter()
            .find(|tool| tool.name == name)
            .unwrap()
            .parameters
    }

    #[test]
    fn compact_schemas_keep_all_validation_and_required_units() {
        for tool in tool_catalog() {
            let mut original = tool.parameters.clone();
            let mut compact = original.clone();
            compact_parameters(&mut compact);
            assert!(
                compact.to_string().len() <= original.to_string().len() + 100,
                "{}",
                tool.name
            );
            without_descriptions(&mut original);
            drop_optional_nulls(&mut original);
            without_descriptions(&mut compact);
            without_unsigned_bounds(&mut original);
            assert_eq!(original, compact, "{}", tool.name);
        }
        assert_eq!(
            concise_description(
                "Edit notes. Starts are beats. Maximum 256 notes. Do not repeat errors."
            ),
            "Edit notes. Starts are beats. Maximum 256 notes. Do not repeat errors."
        );
        assert_eq!(
            first_sentence("Write song key (e.g. C major) and chords. Extra details."),
            "Write song key (e.g. C major) and chords"
        );
        assert_eq!(
            concise_description(
                "Solo tracks (e.g. [vocal, guitar]) without changing switches. Optional prose. Requires 1..16 tracks."
            ),
            "Solo tracks (e.g. [vocal, guitar]) without changing switches. Requires 1..16 tracks."
        );
        assert!(ToolGroups::parse("typo").is_err());
        let manual = ToolGroups::parse("manual").unwrap();
        assert!(manual.allows("tool_help") && manual.allows("edit_notes"));
        assert!(manual.allows("accompaniment"));
        assert!(manual.allows("suggest_harmony"));
        assert!(
            manual
                .instructions()
                .contains(crate::PERFORMANCE_INSTRUCTIONS)
        );
        assert!(
            ToolGroups::default()
                .instructions()
                .contains(crate::PERFORMANCE_INSTRUCTIONS)
        );
        assert!(
            manual
                .instructions()
                .contains(crate::ACCOMPANIMENT_INSTRUCTIONS)
        );
        let composition = ToolGroups::parse("composition").unwrap();
        assert!(composition.allows("accompaniment"));
        assert!(composition.allows("suggest_harmony"));
        assert!(
            composition
                .instructions()
                .contains(crate::ACCOMPANIMENT_INSTRUCTIONS)
        );
        let mix = ToolGroups::parse("mix").unwrap();
        for groups in [
            ToolGroups::default(),
            manual,
            composition,
            ToolGroups::parse("vocals").unwrap(),
        ] {
            assert!(
                groups
                    .instructions()
                    .contains(crate::composition_workflows::VOCAL_SONG_FORM)
            );
        }
        assert!(
            !mix.instructions()
                .contains(crate::composition_workflows::VOCAL_SONG_FORM)
        );
        assert!(!mix.allows("accompaniment"));
        assert!(!mix.allows("suggest_harmony"));
        assert!(
            !mix.instructions()
                .contains(crate::ACCOMPANIMENT_INSTRUCTIONS)
        );
    }
    #[test]
    fn discovery_and_unknown_help_are_bounded() {
        let page: serde_json::Value = serde_json::from_str(
            &discover_tools::run(&discover_tools::Args {
                query: None,
                group: None,
                offset: 0,
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(page["tools"].as_array().unwrap().len(), 10);
        assert_eq!(page["next_offset"], 10);
        let error = tool_help::run(&tool_help::Args {
            name: "x".repeat(10000),
            operation: None,
        })
        .unwrap_err();
        assert!(error.len() < 256);
    }
}
