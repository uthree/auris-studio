//! Agent modes supported by the Android permission dialog.
use auris_toolbox::phase_commands::PhaseCommand;
#[path = "../../auris-gpui/src/ui/control_words.rs"]
pub(crate) mod control_words;
#[path = "../../auris-gpui/src/ui/phase_turn.rs"]
pub(crate) mod phase_turn;
use auris_session::agent_policy::{Decision, Mode, Operation, Policy};

/// One edit event may redeem a permission, against the original document only.
pub(crate) struct EditGrant {
    pub(crate) command: serde_json::Value,
    pub(crate) document: auris_session::session::AgentDocument,
    pub(crate) operation: Operation,
}

pub(crate) fn consume_edit(
    grant: &mut Option<EditGrant>,
    command: &serde_json::Value,
    session: &auris_session::Session,
    policy: &Policy,
) -> Result<(), String> {
    let Some(grant) = grant.take().filter(|grant| grant.command == *command) else {
        return Err("This operation has no matching approval.".into());
    };
    if !grant.document.matches(session) {
        return Err("The project changed while this operation was awaiting approval. Inspect it again before editing.".into());
    }
    if let Decision::Deny(reason) = command_decision(policy, &grant.operation, false, command) {
        return Err(reason);
    }
    Ok(())
}

const REFERENCES: &[&str] = &[
    "read_report",
    "search_documentation",
    "tool_help",
    "discover_tools",
    "capabilities",
];

pub(crate) fn reference(name: &str) -> bool {
    REFERENCES.contains(&name)
}

pub(crate) const TOOLS: &[&str] = &[
    AUDIO_EXPORT,
    auris_toolbox::internet_search::NAME,
    auris_toolbox::web_page::NAME,
    "inspect_project",
    "production_record",
    "execution_trace",
    "history",
    "checkpoints",
    "compose_cue",
    "lint_project",
    "modulation_spectrum",
    "mix_balance",
    "inspect_audio",
    "audio_assets",
    "sound_design",
    "workspace",
    "import_audio",
    "import_midi",
    "import_transcription",
    "load_sample",
    "preview",
    "source_material",
    "render",
    "export_midi",
    "export_timeline",
    "verify_render",
    "listen",
    "apply_lint_fixes",
    "ignore_lint",
    "read_notes",
    "edit_notes",
    "add_track",
    "setup_tracks",
    "set_harmony",
    "generate_phrases",
    "edit_clips",
    "write_lyrics_batch",
    "rename_track",
    "remove_track",
    "search_instruments",
    "search_instruments_batch",
    "search_drums",
    "report_status",
    "instrument_diagnostics",
    "set_instrument",
    "add_clip",
    "generate_phrase",
    "accompaniment",
    "melody_shape",
    "arrangement_shape",
    "edit_recipe",
    "set_drum_assignment",
    "inspect_instrument",
    "plugin_state",
    "edit_sample_map",
    "set_instrument_params",
    "inspect_performance",
    "set_performance",
    "set_loop",
    "mixer_graph",
    "normalize_mix",
    "automation",
    "inspect_singer",
    "list_voices",
    "measure_voice_range",
    "search_voices",
    "set_singer_voice",
    "sing",
    "analyze_lyrics",
    "diagnose_song",
    "repair_lyrics",
    "lyric_accent",
    "lyric_rhythm",
    "write_lyrics",
    "edit_lyrics",
    "edit_vocal_notes",
    "edit_timeline",
    "edit_clip",
    "edit_clip_curve",
    "edit_dynamics",
    "edit_glissando",
    "suggest_harmony",
    "edit_harmony",
    "edit_comments",
    "layer",
    "design_sfx",
    "suggest_issue_report",
    "offer_choices",
];

/// Rules remain editable even when the current provider or dictionary
/// temporarily prevents a tool from running.
pub(crate) fn visible_rule(operation: &str) -> bool {
    if let Some(name) = operation.strip_prefix("edit_project.") {
        let tool = name.split('.').next().unwrap_or(name);
        matches!(tool, "*" | "inspect") || TOOLS.contains(&tool)
    } else {
        operation == "*" || TOOLS.contains(&operation) || reference(operation)
    }
}

/// Explain missing prerequisites without hiding saved permission overrides.
pub(crate) fn prerequisite(name: &str, relay: bool, dictionary: bool) -> Option<auris_i18n::Key> {
    match name {
        "listen" if !relay => Some(auris_i18n::Key::MobileListenNeedsRelay),
        "lyric_accent" if !dictionary => Some(auris_i18n::Key::MobileAccentNeedsDictionary),
        _ => None,
    }
}

pub(crate) fn available(name: &str, relay: bool, dictionary: bool) -> bool {
    // The worker handles recall inside the active conversation, without
    // a document operation or an editable project permission rule.
    (TOOLS.contains(&name) || reference(name) || name == auris_toolbox::conversation_recall::NAME)
        && prerequisite(name, relay, dictionary).is_none()
}

/// Cache only stable names, never the provider, policy or installed dictionary.
/// Rebuilding every tool schema on the UI thread for each message is expensive.
pub(crate) fn withheld_tools(relay: bool, dictionary: bool) -> Vec<String> {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NAMES
        .get_or_init(|| {
            auris_toolbox::live_agent::worker_catalog()
                .into_iter()
                .map(|tool| tool.name)
                .collect()
        })
        .iter()
        .filter(|name| !available(name, relay, dictionary))
        .cloned()
        .collect()
}

pub(crate) const WORKSPACE_ONLY: &str = "Use workspace-relative paths on Android. List files with workspace. Absolute paths, URLs and parent directories are unavailable.";

pub(crate) fn workspace_allowed(command: &auris_session::live_agent::Command) -> bool {
    use auris_session::live_agent::Command;
    match command {
        Command::AudioAssets { operation } => {
            use auris_session::session::audio_assets::Operation;
            match operation {
                Operation::Inspect { .. } | Operation::Process { .. } => true,
                Operation::Search { root, .. } => root
                    .as_deref()
                    .is_none_or(|folder| auris_session::workspace_relative(folder).is_some()),
                Operation::SearchOnline { .. }
                | Operation::InspectPage { .. }
                | Operation::PreviewUrl { .. }
                | Operation::ImportUrl { .. } => true,
            }
        }
        Command::Workspace { folder } => folder
            .as_deref()
            .is_none_or(|name| auris_session::workspace_relative(name).is_some()),
        Command::ImportAudio { .. }
        | Command::ImportMidi { .. }
        | Command::LoadSample { .. }
        | Command::Render { .. }
        | Command::ExportMidi { .. }
        | Command::ExportTimeline { .. }
        | Command::VerifyRender { .. } => command.uses_only_workspace(),
        _ => true,
    }
}

/// A host-only request cannot authorize a follow-up document edit.
pub(crate) fn grants_edit(operation: &Operation) -> bool {
    operation.name.starts_with("edit_project.")
        || matches!(
            operation.name.as_str(),
            "search_instruments" | "search_drums" | "instrument_diagnostics"
        )
}

/// Show exactly the query sent by the shared search transport.
pub(crate) fn search_permission(args: &serde_json::Value) -> Option<(Operation, String)> {
    use auris_toolbox::internet_search::{Args, NAME};
    let request: Args = serde_json::from_value(args.clone()).ok()?;
    let query = request.query.trim();
    if query.is_empty() || query.chars().count() > 400 || query.split_whitespace().count() > 50 {
        return None;
    }
    Some((Operation::parse(NAME, args).ok()?, query.to_owned()))
}

/// The agent prechecks public destinations before asking. Show the same normalized
/// target without a fragment, which is never part of the HTTP request.
pub(crate) fn page_permission(args: &serde_json::Value) -> Option<(Operation, String)> {
    use auris_toolbox::web_page::{Args, NAME};
    let request: Args = serde_json::from_value(args.clone()).ok()?;
    let mut url = url::Url::parse(request.url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    Some((Operation::parse(NAME, args).ok()?, url.into()))
}

pub(crate) const AUDIO_EXPORT: &str = auris_toolbox::live_agent::audio_attachment::NAME;

pub(crate) fn audio_export_permission(args: &serde_json::Value) -> Option<Operation> {
    let request: auris_toolbox::live_agent::audio_attachment::Args =
        serde_json::from_value(args.clone()).ok()?;
    if request.attachment.trim().is_empty() {
        return None;
    }
    let mut operation = Operation::parse(AUDIO_EXPORT, args).ok()?;
    // Android writes inside the document workspace, so read-only modes must refuse.
    operation.mutating = true;
    operation.confirm = true;
    Some(operation)
}

pub(crate) fn trace_start(operation: &Operation) -> bool {
    operation.name == "edit_project.execution_trace" && operation.confirm
}

/// A shared audio_assets rule cannot distinguish local inspection from a download.
pub(crate) fn remote_audio(command: &serde_json::Value) -> bool {
    command["action"] == "audio_assets"
        && matches!(
            command["operation"]["kind"].as_str(),
            Some("search_online" | "inspect_page" | "preview_url" | "import_url")
        )
}

/// Keep Android's per-operation prompts unless an explicit grant or bypass applies.
/// Denials, including read-only restrictions, always take precedence.
/// A batch permission must not override an explicit denial for a constituent edit.
pub(crate) fn command_decision(
    policy: &Policy,
    operation: &Operation,
    confirm: bool,
    command: &serde_json::Value,
) -> Decision {
    if remote_audio(command) {
        return match policy.decide(operation) {
            denied @ Decision::Deny(_) => denied,
            _ => Decision::Ask,
        };
    }
    let mut parts = Vec::new();
    match operation.name.as_str() {
        "edit_project.search_instruments_batch" => {
            let search = Operation {
                name: "search_instruments".into(),
                mutating: false,
                confirm: true,
            };
            if let denied @ Decision::Deny(_) = policy.decide(&search) {
                return denied;
            }
        }
        "edit_project.setup_tracks" => {
            parts.push("add_track");
            for track in command["tracks"].as_array().into_iter().flatten() {
                if track["sound_id"].is_string() {
                    parts.push("set_instrument");
                }
                if track["clips"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
                {
                    parts.push("add_clip");
                }
                if !track["drum_assignments"].is_null()
                    && track["drum_assignments"] != serde_json::json!([])
                {
                    parts.push("set_drum_assignment");
                }
            }
        }
        "edit_project.source_material" => match command["operation"]["kind"].as_str() {
            Some("restore") => parts.extend(["edit_notes", "write_lyrics"]),
            Some("place") => parts.extend(["add_clip", "edit_clip"]),
            _ => {}
        },
        "edit_project.set_harmony" => parts.push("edit_harmony"),
        "edit_project.generate_phrases" => parts.push("generate_phrase"),
        "edit_project.edit_clips" => parts.push("edit_clip"),
        "edit_project.write_lyrics_batch" => parts.push("write_lyrics"),
        _ => {}
    }
    for part in parts {
        let child = Operation {
            name: format!("edit_project.{part}"),
            mutating: true,
            confirm: true,
        };
        if let denied @ Decision::Deny(_) = policy.decide(&child) {
            return denied;
        }
    }
    decision(policy, operation, confirm)
}

pub(crate) fn decision(policy: &Policy, operation: &Operation, confirm: bool) -> Decision {
    // Search queries and page visits are separate disclosures. A broad device
    // grant cannot opt out of inspecting either destination.
    if operation.name == AUDIO_EXPORT
        || trace_start(operation)
        || (matches!(
            operation.name.as_str(),
            auris_toolbox::internet_search::NAME | auris_toolbox::web_page::NAME
        ) && !policy.allow.contains(&operation.name))
    {
        return match policy.decide(operation) {
            denied @ Decision::Deny(_) => denied,
            _ => Decision::Ask,
        };
    }
    let mut operation = operation.clone();
    operation.confirm |= confirm;
    policy.decide(&operation)
}

pub(crate) fn chat_prompt(base: &str, mode: Mode, withheld: &[String]) -> String {
    let platform = concat!(
        "Android session instructions: Inspect the project before editing. ",
        "For a reported problem use lint_project, apply_lint_fixes only for the requested current ids, then lint again. ",
        "Pass audio=true to measure sound. Only use ignore_lint if asked to ignore a finding, with the user’s reason. ",
        "For multiple targets use setup_tracks with initial clips, set_harmony for sections, generate_phrases, edit_clips, or write_lyrics_batch. Each batch applies atomically. ",
        "Use inline edit_notes with its expected revision. ",
        "Use suggest_harmony to propose chords from pitched melody clips. ",
        "Use layer to add, read, shape or detach a layer. Edit notes on its source while linked. ",
        "Read comments in inspect_project before editing and respect them unless instructed otherwise. Use edit_comments only for annotations. Remove a comment only on explicit request. ",
        "Use edit_harmony to apply the requested chords, key or section to the requested bars. ",
        "Put each bar of chords in one array entry and inspect the song after writing. ",
        "For backing around existing melodies use accompaniment with a fresh revision, explicit protected and foreground clip IDs and separate backing tracks. Only regenerate requested backing clips. ",
        "Use generate_phrase for new parts, then read_notes to check the result. Read edit_recipe before regenerating. ",
        "Use melody_shape to check a lead and arrangement_shape to check the whole score. Both analyze written notes, not rendered audio. ",
        "Only replace hand edits or remap existing drum clips with set_drum_assignment when explicitly requested. ",
        "Use offer_choices when you need a selection, then end your turn. ",
        "For a new playable sound effect, add an instrument track, set sound_id to auris.synth.sfx, ",
        "design the patch with design_sfx, and add a MIDI clip and a middle C (60) note at the requested position. ",
        "Use existing tracks if the user asks to change their sound. ",
        "For existing recordings read inspect_instrument.sample_map before edit_sample_map. Use zero-based zone IDs, normalized velocities and MIDI keys. Re-read after removal because indices change. Use load_sample for workspace recordings. For other recordings ask the user to add them in Sound. ",
        "Use plugin_state only for complete CLAP instrument patches. Read first, preserve the format and pass the returned revision on write. Use set_instrument_params for individual controls. ",
        "Read inspect_instrument before set_instrument_params, use exact keys and native ranges, then read back. ",
        "Use set_performance with preset and optional settings, batching up to 64 targets with edits for a single Undo. ",
        "For non-destructive playing changes inspect_performance before and after set_performance. ",
        "Use set_loop for playback loops in whole bars. ",
        "Find available operations with discover_tools and capabilities. Check tool_help before unfamiliar edits. Use search_documentation for Auris workflows. ",
        "Page large results with read_report using the returned report_id, report_path and next_offset. Never repeat an edit just to read its result. ",
        "For multi-turn composition, read production_record after inspecting the project. Track the user’s intent, unresolved lyrics and synthesis, and protected lead tracks there. ",
        "Use its enter_phase and set_roles operations for staged composition. Follow current phase locks. Never treat saved notes as permission. ",
        "For multiple sounds use search_instruments_batch with 1..8 requests. For longer tasks, report_status may describe the current step in one short line in the user's language alongside work. ",
        "Use search_instruments for built-ins, factory sounds and loaded SoundFonts. Copy the exact returned id to set_instrument. Retry indexing without refresh. Use instrument_diagnostics for search errors. ",
        "Use list_voices to discover installed voices and set_singer_voice only with a returned path. Follow next_speaker_offset with speaker_offset on the same list_voices page to find the requested VOICEVOX style before selection. After selecting a voice, check speakers with inspect_singer. ",
        "Use sing when asked to render a take, then verify with inspect_singer. Remote VOICEVOX requires manual confirmation in the Sound panel. ",
        "For singers use inspect_singer and read_notes first. Keep original spelling in write_lyrics text and supply kana reading separately for Japanese. ",
        "write_lyrics also places captions. Use edit_lyrics for caption-only edits and edit_vocal_notes with the latest read_notes revision for pronunciation and ornaments. ",
        "For automation read the target first, use absolute song ticks and native units with its current expected_revision. ",
        "Merge unless asked to replace the whole lane. Use hold for discrete controls. ",
        "Read edit_timeline before tempo or meter changes. Use edit_clip with stable clip IDs and absolute ticks. ",
        "Read edit_clip_curve or edit_glissando first and supply its latest expected_revision when writing. ",
        "Curve points use clip-local ticks, glissando paths use song bars and beats. ",
        "Use checkpoints for saved project versions. List or compare before restoring, and pass the latest inspect_project revision for restore. ",
        "For undo or redo, read history first and use its available_group and numeric revision. Never reconstruct the old notes. ",
        "Use compose_cue for short game cues on existing tracks. Specify at_bar only when the user wants a particular position. ",
        "Use normalize_mix to finish the mix after the last fader or sound change. Omit target_lufs unless the user specifies it. Report measured values and any shortfall. ",
        "For mixing use mixer_graph read first, copy stable node IDs and use set_strip for gain_db, pan, mute or solo. ",
        "When listen is available and the user wants you to hear their mix, request only the relevant bars. Use compare_to for the same bars after editing. Never claim to hear audio you did not receive. ",
        "For external note drafts use import_transcription with inline transcription or multitrack only. File path access is unavailable. Preview first and apply only on request with the matching revision and preview_digest. Never claim to have transcribed audio from an imported draft. ",
        "For files use workspace to list this project's files. On Android use only workspace-relative paths, also for every sample, timeline audio and analysis manifest. Never use absolute paths or URLs. Render and export to new names. Use verify_render for a WAV. ",
        "On Android audio_assets supports search by filename in the project workspace only (omit root or use a workspace-relative folder, use recursive=true for nested folders). Use the returned path with import_audio. For project clips use inspect or process. Inspect first and use its revision as expected_revision to crop, reverse, pitch, stretch, fade or normalize. No external local folders. For online audio use search_online, inspect_page, preview_url and import_url. Each requires separate user confirmation. Preview first and supply expected_sha256, source_page, attribution and license when importing. Never infer permission to reuse a recording from search results. ",
        "Use sound_design to measure raw audio clips or project workspace files, inspect cut or loop seams and compare dry instrument settings. Preview does not apply edits. Use its revision with set_instrument_params only when asked to apply the change. ",
        "Use preview with range {start_bar,bars} for user playback up to 120 seconds. Use source_material to pin a score before editing and restore selected clips with a fresh revision. For another song supplied by the user, list sources, read its outline and use fit or place with its source ID. ",
        "Use inspect_audio for a mel spectrogram, piano roll and level measurements. Use mix_balance for per-track balance and spectral masking over short ranges or to compare two sections. Use modulation_spectrum to measure rhythmic pulses by frequency band in the mix or a track. Prefer a short bar range. Keep existing outputs when adding a send with add_output. Read effect parameters before set_parameter. ",
        "The host enforces the selected permission mode. Reply in the user's language.",
    );
    let mut prompt = format!("{base}\n\n{platform}");
    if !withheld.is_empty() {
        prompt.push_str(" Unavailable this turn even with permission: ");
        prompt.push_str(&withheld.join(", "));
        prompt.push_str(". Skip any earlier instructions to call them.");
        if withheld.iter().any(|tool| tool == "lyric_accent") {
            prompt.push_str(" Use lyric_rhythm for timing only. Accent analysis requires a Japanese dictionary.");
        }
    }
    format!("{prompt} {}", instruction(mode))
}

pub(crate) fn instruction(mode: Mode) -> &'static str {
    match mode {
        Mode::Edit => "Request approval before changing the song.",
        Mode::Plan => {
            "Inspect the song and propose a plan. Do not request edits until the user switches to Edit mode."
        }
        Mode::Bypass => {
            "Only perform operations within the user's request. The host does not ask for confirmation."
        }
        Mode::AutoReview => {
            "An independent reviewer checks proposed operations. Respect its decisions."
        }
        Mode::ReadOnly => {
            "Read-only mode. Inspect and explain the song without requesting changes."
        }
    }
}

/// A production operation changes conversation metadata only. Its subsequent
/// document inspection gets a separate permission and exact command permit.
pub(crate) fn production_permission(args: &serde_json::Value) -> Option<Operation> {
    let fields = args.as_object()?;
    if fields.len() != 1 {
        return None;
    }
    serde_json::from_value::<auris_session::production_record::Operation>(
        fields.get("operation")?.clone(),
    )
    .ok()?;
    Operation::parse("production_record", args).ok()
}

/// Show the exact song position and stable IDs before granting a dynamics edit.
pub(crate) fn dynamics_details(
    clip: u64,
    operation: &auris_session::live_agent::dynamics::Operation,
    language: auris_i18n::Language,
) -> Option<String> {
    use auris_i18n::Key;
    use auris_session::live_agent::dynamics::{MarkKind, Operation};
    let t = |key: Key| key.get(language);
    let position = |bar: u32, beat: f64| {
        format!(
            "{} / {beat}",
            t(Key::HistoryBar).replace("{bar}", &bar.to_string())
        )
    };
    let action = match *operation {
        Operation::Read => t(Key::AgentReadOnly).to_owned(),
        Operation::Remove { mark } => format!("{} #{mark}", t(Key::HistoryRemoved)),
        Operation::Write {
            mark,
            bar,
            beat,
            mark_kind,
            level,
            end_bar,
            end_beat,
            target,
        } => {
            let change = mark.map_or_else(
                || t(Key::HistoryAdded).to_owned(),
                |id| format!("{} #{id}", t(Key::HistoryChanged)),
            );
            let symbol = match mark_kind {
                MarkKind::Level => level?.label().to_owned(),
                MarkKind::Sforzando => "sfz".to_owned(),
                MarkKind::FortePiano => "fp".to_owned(),
                MarkKind::Crescendo | MarkKind::Decrescendo => {
                    let sign = if matches!(mark_kind, MarkKind::Crescendo) {
                        "<"
                    } else {
                        ">"
                    };
                    let end = position(end_bar?, end_beat.unwrap_or(1.0));
                    let goal = target.map_or(String::new(), |value| format!(" {}", value.label()));
                    format!("{sign} {end}{goal}")
                }
            };
            format!("{change} · {} {symbol}", position(bar, beat))
        }
    };
    Some(format!(
        "{} #{clip} · {} · {action}",
        t(Key::InspectorClip),
        t(Key::DynamicsStripLabel)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dynamics_cards_follow_edits_and_reject_stale_revisions() {
        use auris_session::live_agent::Command;
        use auris_toolbox::live_agent;
        assert!(available("edit_dynamics", false, false));
        assert!(
            live_agent::definitions()
                .iter()
                .any(|d| d.name == "edit_dynamics")
        );
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        editor.toggle(0, 60).unwrap();
        let id = editor.roll_clip().unwrap().0;
        let request = |args: serde_json::Value| {
            let mut args = args;
            args["clip"] = json!(id);
            let command = live_agent::command("edit_dynamics", &args)
                .unwrap()
                .unwrap();
            let Command::EditDynamics {
                clip, operation, ..
            } = &command
            else {
                panic!()
            };
            let details =
                dynamics_details(*clip, operation, auris_i18n::Language::Japanese).unwrap();
            assert!(details.contains(&format!("クリップ #{id}")));
            (command, details)
        };
        let run = |editor: &mut crate::editor::Editor, command| -> serde_json::Value {
            serde_json::from_str(&editor.agent_command(command, None).unwrap()).unwrap()
        };
        let read = || request(json!({"operation":{"kind":"read"}})).0;
        let initial = run(&mut editor, read());
        let write = json!({"expected_revision":initial["revision"],"operation":{"kind":"write","bar":1,"beat":1.5,"mark_kind":"crescendo","end_bar":1,"end_beat":3,"target":"ff"}});
        let (cmd, card) = request(write.clone());
        assert!(card.contains("1小節 / 1.5 < 1小節 / 3 ff"));
        let added = run(&mut editor, cmd);
        assert!(
            editor
                .agent_command(request(write).0, None)
                .unwrap_err()
                .contains("Stale")
        );
        let mark = &added["mark"]["mark"];
        let (cmd, card) = request(
            json!({"expected_revision":added["revision"],"operation":{"kind":"write","mark":mark,"bar":1,"mark_kind":"level","level":"mp"}}),
        );
        assert!(card.contains("変更") && card.ends_with("mp"));
        let updated = run(&mut editor, cmd);
        let (cmd, card) = request(
            json!({"expected_revision":updated["revision"],"operation":{"kind":"remove","mark":mark}}),
        );
        assert!(card.contains("削除"));
        run(&mut editor, cmd);
        assert_eq!(run(&mut editor, read())["marks"], json!([]));
        editor.undo();
        assert_eq!(run(&mut editor, read())["marks"][0]["level"], "mp");
    }

    #[test]
    fn edit_permissions_are_single_use_and_recheck_revocation_and_revision() {
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        for command in [
            json!({"action":"set_instrument_params","edits":[{"track":1,"param":"cutoff","value":500.0}]}),
            json!({"action":"inspect_performance","clip":1}),
            json!({"action":"set_performance","clip":1,"settings":{"swing_percent":60}}),
            json!({"action":"set_loop","start_bar":1,"bars":4}),
            json!({"action":"edit_dynamics","clip":1,"operation":{"kind":"remove","mark":1},"expected_revision":"rev"}),
        ] {
            let operation = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            let mut policy = Policy::default();
            let grant = || {
                Some(EditGrant {
                    command: command.clone(),
                    document: editor.session().agent_document(),
                    operation: operation.clone(),
                })
            };
            let mut allowed = grant();
            consume_edit(&mut allowed, &command, editor.session(), &policy).unwrap();
            assert!(consume_edit(&mut allowed, &command, editor.session(), &policy).is_err());
            let mut changed = grant();
            assert!(consume_edit(&mut changed, &json!({}), editor.session(), &policy).is_err());
            assert!(changed.is_none());
            let mut revoked = grant();
            policy.set_rule(&operation.name, Some(false)).unwrap();
            assert!(matches!(
                decision(&policy, &operation, false),
                Decision::Deny(_)
            ));
            assert!(consume_edit(&mut revoked, &command, editor.session(), &policy).is_err());
            assert!(revoked.is_none());
            policy.set_rule(&operation.name, None).unwrap();
            let mut stale = grant();
            editor.add_track(false).unwrap();
            assert!(
                consume_edit(&mut stale, &command, editor.session(), &policy)
                    .unwrap_err()
                    .contains("project changed")
            );
            assert!(stale.is_none());
        }
    }

    #[test]
    fn chat_prompt_keeps_device_guidance_outside_the_editable_text() {
        let base = "  Lead\n  Lyrics  ";
        let text = chat_prompt(base, Mode::ReadOnly, &[]);
        assert!(text.starts_with(base));
        assert!(text.contains("Remote VOICEVOX requires manual confirmation"));
        assert!(text.ends_with(instruction(Mode::ReadOnly)));
        assert!(!text.ends_with(instruction(Mode::Bypass)));
    }

    #[test]
    fn inline_transcription_preview_permissions_apply_and_undo() {
        use auris_toolbox::live_agent::{definitions, transcription_import};
        assert!(available(transcription_import::NAME, false, false));
        assert!(
            definitions()
                .iter()
                .any(|d| d.name == transcription_import::NAME)
        );
        assert!(!available("cli_file_read", true, true));
        assert!(!reference("cli_file_read"));
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        let before = editor.session().project().clone();
        let command = |preview: bool| {
            let args: transcription_import::Args = serde_json::from_value(json!({
                "transcription":{"source":{"method":"external"},"seconds":1.0,
                    "notes":[{"pitch":60,"start":0.0,"end":1.0,"strength":0.7}]},
                "preview":preview, "name":"Keys", "at_tick":3840
            }))
            .unwrap();
            args.command(&auris_session::AnalysisControl::default())
                .unwrap()
        };
        let policy = Policy {
            mode: Mode::ReadOnly,
            ..Default::default()
        };
        for preview in [true, false] {
            let op =
                Operation::parse("edit_project", &json!({"command":command(preview)})).unwrap();
            assert_eq!(op.mutating, !preview);
            assert_eq!(
                matches!(decision(&policy, &op, true), Decision::Deny(_)),
                !preview
            );
        }
        let report = editor.agent_command(command(true), None).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["notes"], 1);
        assert_eq!(report["at_tick"], 3840);
        assert_eq!(editor.session().project(), &before);
        editor.begin_agent_request("Import the piano draft");
        editor.agent_command(command(false), None).unwrap();
        editor.end_agent_request();
        let track = editor
            .session()
            .project()
            .tracks
            .last()
            .unwrap()
            .kind
            .as_instrument()
            .unwrap();
        assert_eq!(track.clips[0].notes.len(), 1);
        editor.undo();
        assert_eq!(editor.session().project(), &before);
    }

    #[test]
    fn multitrack_transcription_requires_the_previewed_draft() {
        use auris_toolbox::live_agent::transcription_import::Args;
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        let before = editor.session().project().clone();
        let mut args = json!({"multitrack":{"schema_version":1,
            "source":{"audio_sha256":"a".repeat(64),"start_seconds":0.0,"end_seconds":2.0},
            "recognizer":{"name":"external"},
            "tracks":[{"name":"Lead","drums":false,"notes":[{"pitch":60,"start":0.0,"end":1.0,"strength":0.7}]},
                      {"name":"Bass","drums":false,"notes":[{"pitch":36,"start":0.0,"end":1.0,"strength":0.6}]}]},
            "name":"Draft","preview":true});
        let command = |args: &serde_json::Value| {
            serde_json::from_value::<Args>(args.clone())
                .unwrap()
                .command(&auris_session::AnalysisControl::default())
                .unwrap()
        };
        let preview: serde_json::Value =
            serde_json::from_str(&editor.agent_command(command(&args), None).unwrap()).unwrap();
        assert_eq!(preview["parts"].as_array().unwrap().len(), 2);
        args["preview"] = json!(false);
        args["expected_revision"] = preview["revision"].clone();
        args["preview_digest"] = preview["preview_digest"].clone();
        let mut changed = args.clone();
        changed["multitrack"]["tracks"][1]["notes"][0]["pitch"] = json!(38);
        assert!(editor.agent_command(command(&changed), None).is_err());
        assert_eq!(editor.session().project(), &before);
        editor.begin_agent_request("Import two parts");
        editor.agent_command(command(&args), None).unwrap();
        editor.end_agent_request();
        assert_eq!(
            editor.session().project().tracks.len(),
            before.tracks.len() + 2
        );
        editor.undo();
        assert_eq!(editor.session().project(), &before);
    }

    #[test]
    fn cue_and_history_round_trip_one_request_and_reject_stale_reversals() {
        use auris_toolbox::live_agent::{command, definitions};
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        for name in ["history", "compose_cue"] {
            assert!(available(name, false, false));
            assert!(definitions().iter().any(|d| d.name == name));
        }
        let run = |editor: &mut crate::editor::Editor, name: &str, args| {
            let cmd = command(name, &args).unwrap().unwrap();
            editor
                .agent_command(cmd, None)
                .map(|reply| serde_json::from_str::<serde_json::Value>(&reply).unwrap())
        };
        let id = editor.track().0;
        let before = editor.session().agent_document_revision().unwrap();
        editor.begin_agent_request("Write a victory cue");
        let cue = run(
            &mut editor,
            "compose_cue",
            json!({"cue":{"kind":"victory","lead":id,"seed":42}}),
        )
        .unwrap();
        editor.end_agent_request();
        assert_eq!(cue["bars"], 4);
        assert_eq!(cue["clips"].as_array().unwrap().len(), 1);
        let composed = editor.session().agent_document_revision().unwrap();
        assert_ne!(before, composed);
        let read = json!({"operation":{"kind":"read"}});
        let report = run(&mut editor, "history", read).unwrap();
        let group = report["undo"]["available_group"].as_u64().unwrap();
        let reverse = |kind: &str, revision: &serde_json::Value| json!({"operation":{"kind":kind,"group":group,"expected_revision":revision}});
        editor.begin_agent_request("Undo the cue");
        let undone = run(&mut editor, "history", reverse("undo", &report["revision"])).unwrap();
        editor.end_agent_request();
        assert_eq!(editor.session().agent_document_revision().unwrap(), before);
        assert!(run(&mut editor, "history", reverse("redo", &report["revision"])).is_err());
        assert_eq!(editor.session().agent_document_revision().unwrap(), before);
        run(&mut editor, "history", reverse("redo", &undone["revision"])).unwrap();
        assert_eq!(
            editor.session().agent_document_revision().unwrap(),
            composed
        );
    }

    #[test]
    fn status_is_read_only_and_instrument_batches_cannot_bypass_search_denials() {
        let mut policy = Policy {
            mode: Mode::ReadOnly,
            ..Default::default()
        };
        for cmd in [
            json!({"action":"report_status","status":"Writing melody"}),
            json!({"action":"search_instruments_batch","requests":[{"name":"bass"}]}),
        ] {
            let name = cmd["action"].as_str().unwrap();
            assert!(available(name, false, false));
            let op = Operation::parse("edit_project", &json!({"command":cmd})).unwrap();
            assert!(grants_edit(&op) && !op.mutating);
            let search = name == "search_instruments_batch";
            assert_eq!(
                command_decision(&policy, &op, search, &cmd),
                if search {
                    Decision::Ask
                } else {
                    Decision::Allow
                }
            );
            if search {
                policy.mode = Mode::Bypass;
                policy.set_rule("search_instruments", Some(false)).unwrap();
                assert!(matches!(
                    command_decision(&policy, &op, true, &cmd),
                    Decision::Deny(_)
                ));
            }
        }
    }

    #[test]
    fn batches_obey_individual_denials_even_in_bypass_mode() {
        for (batch, child, args) in [
            (
                "setup_tracks",
                "add_track",
                json!({"tracks":[{"kind":"instrument","name":"Lead"}]}),
            ),
            (
                "setup_tracks",
                "add_clip",
                json!({"tracks":[{"kind":"singer","name":"V","clips":[{"name":"Verse","start_bar":1,"bars":1}]}]}),
            ),
            (
                "setup_tracks",
                "set_instrument",
                json!({"tracks":[{"kind":"instrument","name":"I","sound_id":"x"}]}),
            ),
            (
                "setup_tracks",
                "set_drum_assignment",
                json!({"tracks":[{"kind":"drum","name":"D","drum_assignments":{"kick":36}}]}),
            ),
            (
                "write_lyrics_batch",
                "write_lyrics",
                json!({"writes":[{"clip":1,"text":"moon"}]}),
            ),
            (
                "generate_phrases",
                "generate_phrase",
                json!({"phrases":[{"track":1,"start_bar":1,"bars":1,"part":"lead"}]}),
            ),
            (
                "edit_clips",
                "edit_clip",
                json!({"operations":[{"clip":1,"operation":{"kind":"rename","name":"Sky"}}]}),
            ),
            (
                "set_harmony",
                "edit_harmony",
                json!({"sections":[{"start_bar":1,"bars":1,"section":"A"}]}),
            ),
        ] {
            assert!(available(batch, false, false));
            let mut command = args;
            command["action"] = batch.into();
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert!(op.mutating && visible_rule(&op.name));
            let mut policy = Policy {
                mode: Mode::ReadOnly,
                ..Default::default()
            };
            assert!(matches!(
                command_decision(&policy, &op, true, &command),
                Decision::Deny(_)
            ));
            policy.mode = Mode::Bypass;
            assert_eq!(
                command_decision(&policy, &op, true, &command),
                Decision::Allow
            );
            policy
                .set_rule(&format!("edit_project.{child}"), Some(false))
                .unwrap();
            assert!(matches!(
                command_decision(&policy, &op, true, &command),
                Decision::Deny(_)
            ));
        }
    }

    #[test]
    fn plugin_state_uses_the_live_catalog_and_obeys_read_only_and_denials() {
        assert!(available("plugin_state", false, false));
        assert!(
            auris_toolbox::live_agent::definitions()
                .iter()
                .any(|d| d.name == "plugin_state")
        );
        let operation = |op| {
            Operation::parse(
                "edit_project",
                &json!({"command":{"action":"plugin_state","track":1,"operation":op}}),
            )
            .unwrap()
        };
        let read = operation(json!({"kind":"read"}));
        let write = operation(
            json!({"kind":"write","expected_revision":"abc","encoding":"utf8","state":"test"}),
        );
        let mut policy = Policy {
            mode: Mode::ReadOnly,
            ..Default::default()
        };
        assert_eq!(decision(&policy, &read, true), Decision::Ask);
        assert!(matches!(decision(&policy, &write, true), Decision::Deny(_)));
        policy.set_rule(&read.name, Some(false)).unwrap();
        assert!(matches!(decision(&policy, &read, true), Decision::Deny(_)));
    }

    #[test]
    fn remote_audio_needs_fresh_consent_even_with_a_local_audio_grant() {
        for op in [
            json!({"kind":"search_online","query":"rain"}),
            json!({"kind":"inspect_page","url":"https://example.invalid/page"}),
            json!({"kind":"preview_url","url":"https://example.invalid/a.wav"}),
            json!({"kind":"import_url","url":"https://example.invalid/a.wav","at_tick":0,"name":"a"}),
        ] {
            let cmd = json!({"action":"audio_assets","operation":op});
            let operation = Operation::parse("edit_project", &json!({"command":cmd})).unwrap();
            assert!(operation.confirm);
            let mut policy = Policy {
                mode: Mode::Bypass,
                ..Default::default()
            };
            policy.allow.extend(["*".into(), operation.name.clone()]);
            assert_eq!(
                command_decision(&policy, &operation, true, &cmd),
                Decision::Ask
            );
            policy.deny.push(operation.name.clone());
            assert!(matches!(
                command_decision(&policy, &operation, true, &cmd),
                Decision::Deny(_)
            ));
        }
        assert!(!remote_audio(
            &json!({"action":"audio_assets","operation":{"kind":"search"}})
        ));
    }

    #[test]
    fn a_search_grant_does_not_grant_page_access() {
        let (page, shown) =
            page_permission(&json!({"url":"https://EXAMPLE.org/score?v=2#part","start":50}))
                .unwrap();
        assert_eq!(shown, "https://example.org/score?v=2");
        assert!(!grants_edit(&page));
        assert!(available(&page.name, false, false));
        assert!(visible_rule(&page.name));
        for invalid in [
            json!({"url":"file:///a"}),
            json!({"url":"https://me@example.org/"}),
            json!({"url":"https://example.org/","body":"hidden"}),
        ] {
            assert!(page_permission(&invalid).is_none());
        }
        let mut policy = Policy {
            mode: Mode::Bypass,
            ..Default::default()
        };
        policy.allow.extend(["*".into(), "search_internet".into()]);
        assert_eq!(decision(&policy, &page, true), Decision::Ask);
        policy.allow.push(page.name.clone());
        assert_eq!(decision(&policy, &page, true), Decision::Allow);
        policy.deny.push(page.name.clone());
        assert!(matches!(decision(&policy, &page, true), Decision::Deny(_)));
    }

    #[test]
    fn external_query_needs_its_own_grant_and_never_authorizes_edits() {
        let (op, text) = search_permission(&json!({"query":"  音楽 theory  "})).unwrap();
        assert_eq!(text, "音楽 theory");
        assert!(!grants_edit(&op));
        for tool in ["search_instruments", "instrument_diagnostics"] {
            assert!(grants_edit(&Operation::parse(tool, &json!({})).unwrap()));
        }
        assert!(search_permission(&json!({"query":"  "})).is_none());
        assert!(search_permission(&json!({"query":"x".repeat(401)})).is_none());
        assert!(search_permission(&json!({"query":"x ".repeat(51)})).is_none());
        assert!(search_permission(&json!({"query":"test","url":"hidden"})).is_none());
        let mut policy = Policy::default();
        assert_eq!(decision(&policy, &op, true), Decision::Ask);
        policy.mode = Mode::Bypass;
        policy.allow.push("*".into());
        assert_eq!(decision(&policy, &op, true), Decision::Ask);
        policy.allow.push(op.name.clone());
        assert_eq!(decision(&policy, &op, true), Decision::Allow);
        policy.deny.push(op.name.clone());
        assert!(matches!(decision(&policy, &op, true), Decision::Deny(_)));
    }

    #[test]
    fn trace_start_requires_consent_even_under_bypass_and_respects_denials() {
        let op = Operation::parse(
            "edit_project",
            &json!({"command":{"action":"execution_trace","operation":{"kind":"start"}}}),
        )
        .unwrap();
        let mut policy = Policy {
            mode: Mode::Bypass,
            ..Default::default()
        };
        assert_eq!(decision(&policy, &op, true), Decision::Ask);
        policy.set_rule(&op.name, Some(false)).unwrap();
        assert!(matches!(decision(&policy, &op, true), Decision::Deny(_)));
    }

    #[test]
    fn audio_export_always_needs_one_time_workspace_consent() {
        let args = json!({"attachment":"audio:123"});
        assert!(audio_export_permission(&json!({"attachment":"x","path":"elsewhere"})).is_none());
        let op = audio_export_permission(&args).unwrap();
        assert!(!grants_edit(&op) && visible_rule(&op.name));
        for mode in [
            Mode::ReadOnly,
            Mode::Plan,
            Mode::Edit,
            Mode::Bypass,
            Mode::AutoReview,
        ] {
            let mut policy = Policy {
                mode,
                ..Default::default()
            };
            policy.set_rule(AUDIO_EXPORT, Some(true)).unwrap();
            let result = command_decision(&policy, &op, false, &args);
            if matches!(mode, Mode::ReadOnly | Mode::Plan) {
                assert!(matches!(result, Decision::Deny(_)));
            } else {
                assert_eq!(result, Decision::Ask);
            }
            policy.set_rule(AUDIO_EXPORT, Some(false)).unwrap();
            assert!(matches!(decision(&policy, &op, false), Decision::Deny(_)));
        }
    }

    #[test]
    fn worker_catalog_gaps_are_explicit_and_rechecked_between_turns() {
        use auris_toolbox::{conversation_recall, live_agent, script_tools};
        let catalog = live_agent::worker_catalog();
        for name in TOOLS.iter().chain(REFERENCES) {
            assert!(
                catalog.iter().any(|tool| tool.name == *name),
                "stale Android tool: {name}"
            );
        }
        assert!(!visible_rule(conversation_recall::NAME));
        assert!(!available("future_unknown_tool", true, true));
        for (relay, dictionary) in [
            (false, false),
            (true, false),
            (true, true),
            (false, true),
            (false, false),
        ] {
            let mut expected = vec![script_tools::NAME.to_owned()];
            if !relay {
                expected.push("listen".into());
            }
            if !dictionary {
                expected.push("lyric_accent".into());
            }
            expected.sort();
            let mut actual = withheld_tools(relay, dictionary);
            actual.sort();
            assert_eq!(actual, expected);
            let prompt = chat_prompt("Custom", Mode::ReadOnly, &actual);
            let unavailable = prompt
                .split_once("Unavailable this turn even with permission: ")
                .unwrap()
                .1
                .split_once('.')
                .unwrap()
                .0;
            assert_eq!(unavailable, expected.join(", "));
            assert_eq!(prompt.contains("Accent analysis requires"), !dictionary);
            assert_eq!(prerequisite("listen", relay, dictionary).is_some(), !relay);
            assert_eq!(
                prerequisite("lyric_accent", relay, dictionary).is_some(),
                !dictionary
            );
            assert!(prerequisite("preview", relay, dictionary).is_none());
        }
    }

    #[test]
    fn android_references_obey_policy_and_the_actual_catalog() {
        use auris_toolbox::{live_agent, runtime};
        let withheld = withheld_tools(false, false);
        let mut catalog = live_agent::worker_catalog();
        catalog.retain(|tool| !withheld.contains(&tool.name));
        let call =
            |name: &str, args| runtime::call_live_reference_in(name, args, &catalog).unwrap();
        for &name in REFERENCES {
            assert!(catalog.iter().any(|d| d.name == name));
            let operation = Operation::parse(name, &json!({})).unwrap();
            assert!(!operation.mutating);
            let mut policy = Policy {
                mode: Mode::ReadOnly,
                ..Default::default()
            };
            assert_eq!(decision(&policy, &operation, false), Decision::Allow);
            policy.set_rule(name, Some(false)).unwrap();
            assert!(matches!(
                decision(&policy, &operation, false),
                Decision::Deny(_)
            ));
        }
        let result = call("capabilities", json!({})).unwrap();
        let view: serde_json::Value = serde_json::from_str(&result).unwrap();
        let names = view["tools"].as_array().unwrap();
        assert!(names.contains(&json!(auris_toolbox::conversation_recall::NAME)));
        assert!(names.contains(&json!("search_internet")));
        assert!(names.contains(&json!("read_web_page")));
        for name in ["listen", "lyric_accent", "script_tools"] {
            assert!(!names.contains(&json!(name)));
            assert!(call("tool_help", json!({"name":name})).is_err());
        }
        assert!(available("listen", true, false));
        assert!(available("lyric_accent", false, true));
        assert!(
            call("tool_help", json!({"name":"sing"}))
                .unwrap()
                .contains("track")
        );
        assert!(
            call("discover_tools", json!({"query":"inspect_singer"}))
                .unwrap()
                .contains("inspect_singer")
        );
        assert!(
            call("search_documentation", json!({"query":"VOICEVOX"}))
                .unwrap()
                .contains("VOICEVOX")
        );
        let report =
            auris_toolbox::present_domain_report(&json!({"lyrics":vec!["verse";2000]}).to_string())
                .unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let page = call(
            "read_report",
            json!({"report_id":report["report_id"],"path":"/lyrics","offset":32}),
        )
        .unwrap();
        let page: serde_json::Value = serde_json::from_str(&page).unwrap();
        assert_eq!(page["data"][0], "verse");
        assert_eq!(page["next_offset"], 48);
    }

    #[test]
    fn production_permissions_distinguish_notes_from_inspection() {
        let read = production_permission(&json!({"operation":{"kind":"read"}})).unwrap();
        let remove =
            production_permission(&json!({"operation":{"kind":"remove","key":"verse"}})).unwrap();
        assert!(!read.mutating && remove.mutating);
        assert!(
            production_permission(
                &json!({"operation":{"kind":"read"},"command":{"action":"sing"}})
            )
            .is_none()
        );
        assert!(production_permission(&json!({"operation":{"kind":"enter_phase"}})).is_none());
        let mut policy = Policy::default();
        assert_eq!(decision(&policy, &remove, true), Decision::Ask);
        for mode in [Mode::ReadOnly, Mode::Plan] {
            policy.mode = mode;
            assert_eq!(decision(&policy, &read, false), Decision::Allow);
            assert!(matches!(
                decision(&policy, &remove, true),
                Decision::Deny(_)
            ));
        }
    }

    #[test]
    fn restricted_modes_allow_voice_inspection_but_deny_render_and_selection() {
        let parse =
            |command| Operation::parse("edit_project", &json!({"command":command})).unwrap();
        let list = parse(json!({"action":"list_voices"}));
        let choose =
            parse(json!({"action":"set_singer_voice","track":1,"voice":"example.voicevox.json"}));
        let sing = parse(json!({"action":"sing","track":1}));
        let mut policy = Policy::default();
        assert_eq!(decision(&policy, &sing, true), Decision::Ask);
        policy.mode = Mode::AutoReview;
        assert_eq!(decision(&policy, &sing, true), Decision::Review);
        policy.set_rule(&list.name, Some(true)).unwrap();
        policy.set_rule(&sing.name, Some(true)).unwrap();
        assert_eq!(decision(&policy, &sing, true), Decision::Allow);
        for mode in [Mode::ReadOnly, Mode::Plan] {
            policy.mode = mode;
            assert_eq!(decision(&policy, &list, true), Decision::Allow);
            assert!(matches!(
                decision(&policy, &choose, true),
                Decision::Deny(_)
            ));
            assert!(matches!(decision(&policy, &sing, true), Decision::Deny(_)));
        }
        policy.mode = Mode::Bypass;
        policy.set_rule("edit_project.*", Some(false)).unwrap();
        assert!(matches!(decision(&policy, &list, false), Decision::Deny(_)));
        assert!(matches!(decision(&policy, &sing, true), Decision::Deny(_)));
        policy.set_rule("edit_project.*", None).unwrap();
        assert_eq!(decision(&policy, &sing, true), Decision::Allow);
        assert!(instruction(Mode::AutoReview).contains("reviewer"));
        assert_ne!(instruction(Mode::Plan), instruction(Mode::ReadOnly));
    }
}
