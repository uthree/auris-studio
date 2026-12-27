//! Shared live operation warning for desktop and Android approval cards.
#[cfg(not(target_os = "android"))]
use super::{history_ui, singer_labels};
#[cfg(target_os = "android")]
use crate::{
    gpui,
    gpui_roll::{history_ui, singer_labels},
};
use auris_i18n::Key;
use auris_session::agent_policy::{Mode, Operation};
use gpui::{Div, div, prelude::*};

/// The same automatic summary threshold is offered in both permission menus.
pub(crate) fn compact_threshold(value: Option<u8>, language: auris_i18n::Language) -> (String, u8) {
    let percent = value.unwrap_or(85);
    let label = if percent == 0 {
        Key::AgentCompactOff.get(language).to_owned()
    } else {
        format!("{percent}%")
    };
    let next = match percent {
        0 => 70,
        70 => 85,
        _ => 0,
    };
    (label, next)
}

/// Replies accepted by both live agent approval cards.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Approval {
    Once,
    Always,
    Deny,
    Reviewed,
}

impl Approval {
    /// A review can grant only a one-time permission.
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Once | Self::Reviewed => Key::AgentAllowOnce,
            Self::Always => Key::AgentAllowAlways,
            Self::Deny => Key::AgentDenyOnce,
        }
    }
}

/// Let long operation names wrap while keeping the state button accessible.
pub(crate) fn rule_row(label: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .flex_wrap()
        .child(div().flex_1().min_w_0().child(label))
}

/// Shared selection and next action for a permission row.
pub(crate) struct RuleRow {
    pub(crate) operation: &'static str,
    pub(crate) state: Key,
    pub(crate) next: Option<bool>,
    pub(crate) allow: bool,
    pub(crate) deny: bool,
}

/// Filter saved overrides without changing which permissions the worker enforces.
/// A one-time operation never advertises a stored grant as automatic approval.
pub(crate) fn rule_list(
    policy: &auris_session::agent_policy::Policy,
    visible: impl Fn(&str) -> bool,
    once: Option<&str>,
    configured_only: bool,
) -> (Key, Vec<(usize, RuleRow)>) {
    let toggle = if configured_only {
        Key::AgentRulesShowAll
    } else {
        Key::AgentRulesShowConfigured
    };
    let rows = rules(policy)
        .enumerate()
        .filter(|(_, row)| visible(row.operation))
        .map(|(index, mut row)| {
            if once == Some(row.operation) && !row.deny {
                row.state = Key::AgentRuleAskEveryTime;
                row.allow = false;
                row.next = Some(false);
            }
            (index, row)
        })
        .filter(|(_, row)| !configured_only || row.allow || row.deny)
        .collect();
    (toggle, rows)
}

/// Broad rules can be denied or reset. Only individual operations offer one-tap grants.
pub(crate) fn rules(
    policy: &auris_session::agent_policy::Policy,
) -> impl Iterator<Item = RuleRow> + '_ {
    ["*", "edit_project.*"]
        .into_iter()
        .chain(auris_session::agent_policy::OPERATIONS.iter().copied())
        .map(|operation| {
            let broad = matches!(operation, "*" | "edit_project.*");
            let allow = policy.allow.iter().any(|name| name == operation);
            let deny = policy.deny.iter().any(|name| name == operation);
            RuleRow {
                operation,
                allow,
                deny,
                state: if deny {
                    Key::AgentRuleDeny
                } else if allow {
                    Key::AgentRuleAllow
                } else {
                    Key::AgentRuleDefault
                },
                next: if deny { None } else { Some(!allow && !broad) },
            }
        })
}

/// Available modes in the order presented by both panels.
pub(crate) const MODES: [Mode; 5] = [
    Mode::ReadOnly,
    Mode::Edit,
    Mode::Plan,
    Mode::AutoReview,
    Mode::Bypass,
];

/// Keep the warning visible for as long as confirmations are bypassed.
pub(crate) fn mode_warns(mode: Mode) -> bool {
    matches!(mode, Mode::Bypass)
}

/// Translate a review result without interpreting the model's explanation as a template.
pub(crate) fn review_result(
    review: &auris_agent::approval_review::Review,
    language: auris_i18n::Language,
) -> String {
    use auris_agent::approval_review::Verdict;
    let key = match review.verdict {
        Verdict::Approve => Key::AgentRuleAllow,
        Verdict::Ask => Key::AgentAwaitingApproval,
        Verdict::Deny => Key::AgentRuleDeny,
    };
    Key::AgentReviewResult
        .get(language)
        .replace("{decision}", key.get(language))
        .replace("{reason}", &review.reason)
}

/// Label the same permission mode in both agent panels.
pub(crate) fn mode_key(mode: Mode) -> Key {
    match mode {
        Mode::ReadOnly => Key::AgentReadOnly,
        Mode::Edit => Key::AgentEditMode,
        Mode::AutoReview => Key::AgentAutoReview,
        Mode::Plan => Key::AgentPlanMode,
        Mode::Bypass => Key::AgentBypassMode,
    }
}

/// What an operation awaiting approval would do, in words, when its kind says so with
/// certainty. `None` leaves the card to the operation's own name and arguments.
pub(crate) fn approval_summary(operation: &Operation, command: &serde_json::Value) -> Option<Key> {
    // Keep the warning separate from policy. The caller already determined
    // whether this operation requires a decision.
    let edit = &command["operation"];
    let kind = edit["kind"].as_str();
    if operation.name == "edit_project.execution_trace" {
        return match kind {
            Some("start") => Some(Key::AgentTraceStart),
            Some("read") => Some(Key::AgentTraceRead),
            Some("stop") => Some(Key::AgentTraceStop),
            _ => None,
        };
    }
    // Android requires consent for a fresh workspace file. Its dedicated
    // description covers retention, and the copy never replaces song data.
    if operation.name == "export_audio_attachment" {
        return None;
    }
    let replaces = match operation.name.as_str() {
        "edit_project.source_material" => matches!(kind, Some("restore" | "place")),
        "edit_project.edit_sample_map" => command["remove"]
            .as_array()
            .is_some_and(|ids| !ids.is_empty()),
        "edit_project.edit_recipe" => matches!(kind, Some("patch" | "regenerate")),
        "edit_project.set_drum_assignment" => {
            command["remove"] == true || command["remap_clips"] == true
        }
        "edit_project.automation" => {
            kind == Some("clear") || (kind == Some("set") && edit["replace"] == true)
        }
        "edit_project.edit_clip_curve" => matches!(kind, Some("replace" | "clear")),
        "edit_project.edit_glissando" => matches!(kind, Some("remove" | "bake")),
        "edit_project.edit_dynamics" => kind == Some("remove"),
        "edit_project.edit_timeline" => {
            matches!(kind, Some("remove_meter" | "remove_tempo" | "set_style"))
        }
        "edit_project.edit_clip" => kind == Some("join"),
        "edit_project.edit_clips" => command["operations"]
            .as_array()
            .is_some_and(|ops| ops.iter().any(|op| op["operation"]["kind"] == "join")),
        "edit_project.edit_harmony" => clears_harmony(command),
        "edit_project.set_harmony" => command["sections"]
            .as_array()
            .is_some_and(|items| items.iter().any(clears_harmony)),
        _ => false,
    };
    match operation.name.as_str() {
        "edit_project.edit_recipe" if replaces && edit["replace_hand_edits"] == true => {
            Some(Key::AgentApprovalHandEdits)
        }
        "production_record" if operation.mutating => Some(Key::AgentApprovalProductionWrite),
        "production_record" => Some(Key::AgentApprovalProductionRead),
        "edit_project.normalize_mix" => Some(Key::AgentApprovalNormalize),
        "edit_project.list_voices" => Some(Key::AgentApprovalListVoices),
        "edit_project.set_singer_voice" => Some(Key::AgentApprovalSetVoice),
        "edit_project.sing" => Some(Key::AgentApprovalSing),
        "edit_project.edit_lyrics" => Some(Key::AgentCaptionOnly),
        "edit_project.repair_lyrics" if operation.mutating => Some(Key::AgentRepairApply),
        "edit_project.repair_lyrics" => Some(Key::AgentRepairPreview),
        "edit_project.diagnose_song" => Some(Key::AgentComparePhrases),
        "edit_project.inspect" => Some(Key::AgentApprovalReadProject),
        "edit_project.read_notes" => Some(Key::AgentApprovalReadNotes),
        "edit_project.workspace" => Some(Key::AgentWorkspaceList),
        "edit_project.import_audio" => Some(Key::AgentWorkspaceAudio),
        "edit_project.import_transcription" if command["preview"] == true => {
            Some(Key::AgentTranscriptionPreview)
        }
        "edit_project.import_transcription" => Some(Key::AgentTranscriptionApply),
        "edit_project.import_midi" => Some(Key::AgentWorkspaceMidi),
        "edit_project.load_sample" if command["append"] == true => Some(Key::AgentWorkspaceAppend),
        "edit_project.load_sample" => Some(Key::AgentWorkspaceReplace),
        "edit_project.render"
            if command["destination"]["path"].is_string()
                || command["destination"]["folder"].is_string() =>
        {
            Some(Key::AgentWorkspaceRender)
        }
        "edit_project.export_midi" => Some(Key::AgentWorkspaceExportMidi),
        "edit_project.export_timeline" => Some(Key::AgentWorkspaceTimeline),
        "edit_project.verify_render" => Some(Key::AgentWorkspaceVerify),
        "edit_project.audio_assets" => match kind {
            Some("search_online") => Some(Key::AgentAudioOnline),
            Some("inspect_page") => Some(Key::AgentAudioPage),
            Some("preview_url") => Some(Key::AgentAudioPreviewUrl),
            Some("import_url") => Some(Key::AgentAudioImportUrl),
            Some("search") => Some(Key::AgentAudioFileSearch),
            Some("inspect") => Some(Key::AgentSoundMeasure),
            Some("process") => Some(Key::ClipProcessTitle),
            _ => None,
        },
        "edit_project.sound_design" => match kind {
            Some("analyze") => Some(Key::AgentSoundMeasure),
            Some("inspect_join") => Some(Key::AgentSoundJoin),
            Some("preview_instrument") => Some(Key::AgentSoundPreview),
            _ => None,
        },
        "edit_project.plugin_state" if operation.mutating => Some(Key::AgentPluginStateWrite),
        "edit_project.plugin_state" => Some(Key::AgentPluginStateRead),
        "edit_project.set_instrument_params" => Some(Key::AgentApprovalParams),
        "edit_project.inspect_performance" => Some(Key::AgentApprovalInspectPerformance),
        "edit_project.set_performance" => Some(Key::AgentApprovalPerformance),
        "edit_project.set_loop" => Some(Key::AgentApprovalLoop),
        "edit_project.inspect_instrument" => Some(Key::AgentApprovalReadPatch),
        "edit_project.set_instrument" => Some(Key::AgentApprovalInstrumentChange),
        "cli_command" => Some(Key::AgentApprovalRunCommand),
        "cli_file_change" => Some(Key::AgentApprovalChangeFiles),
        "cli_file_read" => Some(Key::AgentApprovalReadOutside),
        "external_mcp" => Some(Key::AgentApprovalExternalMcp),
        "search_internet" => Some(Key::AgentApprovalInternet),
        "read_web_page" => Some(Key::AgentApprovalReadWebPage),
        "edit_project.ignore_lint" => Some(Key::AgentApprovalIgnoreLint),
        _ if operation.mutating && (operation.confirm || replaces) => {
            Some(Key::AgentApprovalReplaces)
        }
        _ if operation.mutating => Some(Key::AgentApprovalEdits),
        _ => None,
    }
}

// Bound individual values while keeping the operation order and note indices visible.
fn vocal_excerpt(value: &str) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    format!("{result:?}")
}

fn vocal_change(edit: &serde_json::Value, t: &impl Fn(Key) -> &'static str) -> Option<String> {
    let index = edit["index"].as_u64()?;
    let ms = |key: &str| edit[key].as_f64().map(|v| format!("{:.1} ms", v * 1000.0));
    let kind = edit["kind"].as_str()?;
    let change = match kind {
        "lyric" => format!(
            "{} · {}",
            t(Key::PromptLyric),
            vocal_excerpt(edit["text"].as_str()?)
        ),
        "phonemes" => format!(
            "{} · {}",
            t(Key::MenuEditPhonemes),
            vocal_excerpt(
                &edit["tokens"]
                    .as_array()?
                    .iter()
                    .map(|v| v.as_str())
                    .collect::<Option<Vec<_>>>()?
                    .join(" ")
            )
        ),
        "pin" | "unpin" => format!(
            "{} #{} · {}",
            t(Key::MobilePhonemeTiming),
            edit["phoneme"].as_u64()?,
            if kind == "pin" {
                ms("seconds")?
            } else {
                t(Key::AgentReleasePin).to_owned()
            }
        ),
        "clear_timing" => t(Key::MenuResetPhonemeTiming).to_owned(),
        "scoop" | "fall" => format!(
            "{} · {} {} · {}",
            t(if kind == "scoop" {
                Key::MenuAddScoop
            } else {
                Key::MenuAddFall
            }),
            edit["depth_semitones"],
            t(Key::AgentVocalSemitones),
            ms("seconds")?
        ),
        "vibrato" => format!(
            "{} · {} {} · {} Hz · {} {} · {} {}",
            t(Key::MenuAddVibrato),
            edit["depth_semitones"],
            t(Key::AgentVocalSemitones),
            edit["rate_hz"],
            t(Key::PerformPitchDelay),
            ms("delay_seconds")?,
            t(Key::AgentVocalFade),
            ms("fade_in_seconds")?
        ),
        "clear_ornament" => t(match edit["ornament"].as_str()? {
            "scoop" => Key::MenuRemoveScoop,
            "fall" => Key::MenuRemoveFall,
            "vibrato" => Key::MenuRemoveVibrato,
            _ => return None,
        })
        .to_owned(),
        _ => return None,
    };
    Some(format!("{} #{index} · {change}", t(Key::AgentVocalNote)))
}

fn phrase_details(
    session: &auris_session::Session,
    span: &serde_json::Value,
    role: Key,
    t: &impl Fn(Key) -> &'static str,
) -> Option<String> {
    use auris_session::prelude::ClipId;
    let id = ClipId(span["clip"].as_u64()?);
    let indices = span["notes"].as_array()?;
    if !(1..=256).contains(&indices.len()) {
        return None;
    }
    let mut indices = indices
        .iter()
        .map(|i| usize::try_from(i.as_u64()?).ok())
        .collect::<Option<Vec<_>>>()?;
    let mut line = format!("{} · {} #{}", t(role), t(Key::InspectorClip), id.0);
    if let Some((track, clip)) = session.project().midi_clip(id) {
        if let Some(track) = session.project().track(track) {
            line.push_str(&format!(
                " · {} / {}",
                vocal_excerpt(&track.name),
                vocal_excerpt(&clip.name)
            ));
        }
        if indices.iter().all(|&index| index < clip.notes.len()) {
            indices.sort_by_key(|&index| (clip.notes[index].start, index));
            let current = indices
                .iter()
                .flat_map(|&index| clip.notes[index].lyric.chars())
                .take(121)
                .collect::<String>();
            line.push_str(&format!(
                " · {} {}",
                t(Key::AgentCurrentLyric),
                vocal_excerpt(&current)
            ));
        }
    }
    let slots = indices
        .iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{line} · {} {slots}", t(Key::AgentVocalNote)))
}

fn performance(settings: &serde_json::Value) -> Option<String> {
    // The worker serializes a typed patch, including every absent option and an
    // empty reset list. Keep explicit zeroes and the names of stages being reset.
    let mut values = settings.clone();
    let fields = values.as_object_mut()?;
    if fields
        .get("reset")
        .is_some_and(|v| v.as_array().is_some_and(Vec::is_empty))
    {
        fields.remove("reset");
    }
    fn prune(value: &mut serde_json::Value) {
        if let Some(object) = value.as_object_mut() {
            object.retain(|_, field| !field.is_null());
            for field in object.values_mut() {
                prune(field);
            }
        }
    }
    prune(&mut values);
    Some(
        values
            .as_object()?
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

fn sound_measurement(
    session: &auris_session::Session,
    operation: auris_session::session::sound_design::Operation,
    language: auris_i18n::Language,
) -> String {
    use auris_session::{
        prelude::{TrackId, midi_name},
        session::sound_design::{JoinPoint, Operation, Source},
    };
    let t = |key: Key| key.get(language);
    let source = |input: Source| match input {
        Source::File { path } => path,
        Source::Clip {
            clip,
            start_seconds,
            end_seconds,
        } => {
            let start = start_seconds.unwrap_or_default();
            let end = end_seconds.map_or_else(|| "…".to_owned(), |n| n.to_string());
            format!("{} #{clip} · {start}–{end} s", t(Key::AgentSoundClip))
        }
    };
    let point = |p: JoinPoint| {
        let mut text = source(p.source);
        if let Some(at) = p.at_seconds {
            text.push_str(&format!(" · +{at} s"));
        }
        text
    };
    match operation {
        Operation::Analyze {
            source: input,
            compare_to,
            profile,
        } => {
            let mut rows = vec![source(input)];
            if let Some(other) = compare_to {
                rows.push(format!(
                    "{} · {}",
                    t(Key::AgentSoundBaseline),
                    source(other)
                ));
            }
            if profile.is_some() {
                rows.push(t(Key::AgentSoundProfile).into());
            }
            rows.join("\n")
        }
        Operation::InspectJoin {
            outgoing,
            incoming,
            search_ms,
        } => format!(
            "{} → {} · ±{} ms",
            point(outgoing),
            point(incoming),
            search_ms.unwrap_or(5)
        ),
        Operation::PreviewInstrument {
            track,
            pitch,
            velocity,
            hold_ms,
            tail_ms,
            edits,
            profile,
        } => {
            let name = session
                .project()
                .track(TrackId(track))
                .map_or("", |entry| entry.name.as_str());
            let mut rows = vec![
                format!(
                    "{name} (#{track}) · {} ({pitch}) · {} {}",
                    midi_name(i32::from(pitch)),
                    t(Key::ToolVelocity),
                    velocity.unwrap_or(0.8)
                ),
                format!(
                    "{} ms + {} ms",
                    hold_ms.unwrap_or(500),
                    tail_ms.unwrap_or(1000)
                ),
            ];
            rows.extend(
                edits
                    .into_iter()
                    .map(|edit| format!("{} → {}", vocal_excerpt(&edit.param), edit.value)),
            );
            if profile.is_some() {
                rows.push(t(Key::AgentSoundProfile).into());
            }
            rows.join("\n")
        }
    }
}

fn sample_changes(
    edit: &auris_session::session::SampleZoneEdit,
    language: auris_i18n::Language,
) -> String {
    use auris_session::prelude::midi_name;
    let t = |key: Key| key.get(language);
    let mut changes = Vec::new();
    for (key, value) in [
        (Key::AgentSampleRoot, edit.root_note),
        (Key::AgentSampleKeyLow, edit.low_key),
        (Key::AgentSampleKeyHigh, edit.high_key),
    ] {
        if let Some(note) = value {
            changes.push(format!(
                "{} {} ({note})",
                t(key),
                midi_name(i32::from(note))
            ));
        }
    }
    if edit.auto_keys == Some(true) {
        changes.push(t(Key::AgentSampleAuto).into());
    }
    if edit.detect_pitch == Some(true) {
        changes.push(t(Key::SamplerDetectPitch).into());
    }
    for (key, value) in [
        (Key::AgentSampleSoft, edit.low_velocity),
        (Key::AgentSampleHard, edit.high_velocity),
    ] {
        if let Some(v) = value {
            changes.push(format!("{} {v}", t(key)));
        }
    }
    if let Some(tune) = edit.tune {
        changes.push(format!("{} {tune:+} st", t(Key::DrumPadTune)));
    }
    if let Some(gain) = edit.gain_db {
        changes.push(format!("{} {gain:+} dB", t(Key::DrumPadLevel)));
    }
    if let Some(one_shot) = edit.one_shot {
        changes.push(format!(
            "{} {}",
            if one_shot { "☑" } else { "☐" },
            t(Key::DrumPadOneShot)
        ));
    }
    if let Some(group) = edit.choke_group {
        changes.push(if group == 0 {
            t(Key::DrumPadChokeNone).into()
        } else {
            format!("{} {group}", t(Key::DrumPadChoke))
        });
    }
    changes.join(" · ")
}

fn added_track(item: &serde_json::Value, language: auris_i18n::Language) -> Option<String> {
    let kind = match item["kind"].as_str()? {
        "instrument" => Key::TrackKindInstrument,
        "drum" => Key::TrackKindDrum,
        "singer" => Key::TrackKindSinger,
        "audio" => Key::TrackKindAudio,
        "bus" => Key::TrackKindBus,
        _ => return None,
    };
    Some(format!(
        "+ {} · {}",
        kind.get(language),
        vocal_excerpt(item["name"].as_str()?)
    ))
}

const HARMONY_FIELDS: [(&str, &str, Key); 3] = [
    ("section", "clear_section", Key::HistorySections),
    ("key", "clear_key", Key::HistoryKey),
    ("chords", "clear_chords", Key::WorkshopChords),
];

fn clears_harmony(item: &serde_json::Value) -> bool {
    HARMONY_FIELDS
        .iter()
        .any(|&(_, clear, _)| item[clear] == true)
}

// Preserve the supplied chart, including bar boundaries in array form.
fn harmony_details(item: &serde_json::Value, language: auris_i18n::Language) -> Option<String> {
    let mut text = approval_bars(
        item["start_bar"].as_u64()?,
        item["bars"].as_u64()?,
        language,
    )?;
    for (field, clear, label) in HARMONY_FIELDS {
        let label = label.get(language);
        if item[clear] == true {
            text.push_str(&format!(" · {} {label}", Key::MenuClear.get(language)));
        } else if !item[field].is_null() {
            text.push_str(&format!(" · {label} {}", item[field]));
        }
    }
    Some(text)
}

/// Summarize every target in the same order as the atomic session command.
fn batch_details(
    session: &auris_session::Session,
    command: &serde_json::Value,
    language: auris_i18n::Language,
) -> Option<String> {
    use auris_session::prelude::TrackId;
    let t = |key: Key| key.get(language);
    let span = |item: &serde_json::Value| -> Option<String> {
        Some(format!(
            "{} · {}",
            t(Key::HistoryBar).replace("{bar}", &item["start_bar"].as_u64()?.to_string()),
            t(Key::AgentCueBars).replace("{count}", &item["bars"].as_u64()?.to_string())
        ))
    };
    let (field, max) = match command["action"].as_str()? {
        "setup_tracks" => ("tracks", 16),
        "set_harmony" => ("sections", 32),
        "generate_phrases" => ("phrases", 64),
        "edit_clips" => ("operations", 32),
        "write_lyrics_batch" => ("writes", 16),
        _ => return None,
    };
    let entries = command[field].as_array()?;
    if !(1..=max).contains(&entries.len()) {
        return None;
    }
    let mut lines = Vec::new();
    if let Some(key) = command["key"].as_str() {
        lines.push(format!(
            "{} · {} {}",
            approval_bars(1, 1, language)?,
            t(Key::HistoryKey),
            vocal_excerpt(key)
        ));
    }
    for (index, item) in entries.iter().enumerate() {
        let line = match field {
            "writes" => {
                let mut single = item.clone();
                single["action"] = "write_lyrics".into();
                vocal_details(session, &single, t)?
            }
            "tracks" => {
                let mut text = added_track(item, language)?;
                if let Some(sound) = item["sound_id"].as_str() {
                    text.push_str(&format!(" · {}", vocal_excerpt(sound)));
                }
                match &item["drum_assignments"] {
                    serde_json::Value::Array(items) => {
                        for assignment in items {
                            text.push_str(&format!(
                                " · {} → {}",
                                assignment["role"].as_str()?,
                                assignment["note"].as_u64()?
                            ));
                        }
                    }
                    serde_json::Value::Object(items) => {
                        for (role, note) in items {
                            text.push_str(&format!(" · {role} → {note}"));
                        }
                    }
                    _ => {}
                }
                for clip in item["clips"].as_array().into_iter().flatten() {
                    text.push_str(&format!(
                        "\n  {} · {}",
                        vocal_excerpt(clip["name"].as_str()?),
                        span(clip)?
                    ));
                    if let Some(beats) = clip["pickup_beats"].as_f64() {
                        text.push_str(&format!(" · −{beats} {}", t(Key::AgentMidiBeats)));
                    }
                }
                text
            }
            "phrases" => {
                let id = item["track"].as_u64()?;
                let name = session
                    .project()
                    .track(TrackId(id))
                    .map(|tr| vocal_excerpt(&tr.name))
                    .unwrap_or_default();
                format!(
                    "#{id} {name} · {} · {}",
                    vocal_excerpt(item["part"].as_str()?),
                    span(item)?
                )
            }
            "operations" => {
                let id = item["clip"].as_u64()?;
                let op = &item["operation"];
                let mut text = format!("{} #{id}", t(Key::InspectorClip));
                if let Some((_, clip)) = session
                    .project()
                    .midi_clip(auris_session::prelude::ClipId(id))
                {
                    text.push_str(&format!(" · {}", vocal_excerpt(&clip.name)));
                }
                text.push_str(&format!(" · {}", op["kind"].as_str()?));
                for (key, value) in op.as_object()? {
                    if key != "kind" && !value.is_null() {
                        text.push_str(&format!(" · {key}={value}"));
                    }
                }
                text
            }
            "sections" => harmony_details(item, language)?,
            _ => return None,
        };
        lines.push(format!("{}. {line}", index + 1));
    }
    Some(lines.join("\n"))
}

/// Keep generated paths and source JSON in the expanded details of successful tool rows.
pub(super) fn score_tool_row(
    title: &str,
    args: &str,
    language: auris_i18n::Language,
) -> Option<(String, String)> {
    if !matches!(
        title,
        "edit_project.preview" | "edit_project.source_material"
    ) {
        return None;
    }
    let args = serde_json::from_str::<serde_json::Value>(args).ok()?;
    let cmd = if args["action"].is_string() {
        &args
    } else {
        &args["command"]
    };
    if title == "edit_project.preview" {
        let range = &cmd["range"];
        return Some((
            Key::HistoryListen.get(language).into(),
            approval_bars(
                range["start_bar"].as_u64()?,
                range["bars"].as_u64()?,
                language,
            )?,
        ));
    }
    let op = &cmd["operation"];
    let key = match op["kind"].as_str()? {
        "list" => Key::AgentSourceList,
        "pin" => Key::AgentSourcePinned,
        "outline" => Key::AgentSourceOutline,
        "fit" => Key::AgentSourceFit,
        "place" => Key::AgentSourcePlace,
        "restore" => Key::AgentSourceRestore,
        _ => return None,
    };
    let mut label = Key::ScoreSource.get(language).to_owned();
    if let Some(id) = op["source"].as_u64() {
        label.push_str(&format!(" #{id}"));
    }
    Some((label, key.get(language).into()))
}

fn approval_bars(first: u64, count: u64, language: auris_i18n::Language) -> Option<String> {
    if first == 0 {
        return None;
    }
    let last = first.checked_add(count.checked_sub(1)?)?;
    Some(if last == first {
        Key::HistoryBar
            .get(language)
            .replace("{bar}", &first.to_string())
    } else {
        Key::HistoryBars
            .get(language)
            .replace("{first}", &first.to_string())
            .replace("{last}", &last.to_string())
    })
}

fn source_details(
    operation: auris_session::source_material::Operation,
    language: auris_i18n::Language,
) -> Option<String> {
    use auris_session::source_material::{Keep, Operation};
    let t = |key: Key| key.get(language);
    let span = |section: Option<String>,
                instance: Option<usize>,
                start: Option<u32>,
                bars: Option<u32>| {
        if let Some(section) = section {
            Some(format!(
                "{} #{}",
                vocal_excerpt(&section),
                instance.unwrap_or(1).max(1)
            ))
        } else {
            approval_bars(start?.into(), bars?.into(), language)
        }
    };
    let source_label = |id: u64| format!("{} #{id}", t(Key::ScoreSource));
    let mut lines = Vec::new();
    match operation {
        Operation::List => lines.push(t(Key::AgentSourceList).to_owned()),
        Operation::Pin { .. } => lines.push(t(Key::AgentSourcePin).to_owned()),
        Operation::Outline { source } => lines.push(format!(
            "{} · {}",
            t(Key::AgentSourceOutline),
            source_label(source)
        )),
        Operation::Restore { source, clips, .. } => {
            lines.push(format!(
                "{} · {}",
                t(Key::AgentSourceRestore),
                source_label(source)
            ));
            for pair in clips {
                lines.push(format!(
                    "{} #{} → #{}",
                    t(Key::InspectorClip),
                    pair.clip,
                    pair.into.unwrap_or(pair.clip)
                ));
            }
        }
        Operation::Fit {
            source,
            section,
            instance,
            start_bar,
            bars,
            under,
            under_section,
            under_instance,
            under_start_bar,
            under_bars,
        } => {
            lines.push(t(Key::AgentSourceFit).to_owned());
            lines.push(format!(
                "{} · {}",
                source_label(source),
                span(section, instance, start_bar, bars)?
            ));
            let backing = under
                .map(source_label)
                .unwrap_or_else(|| t(Key::AgentSourceCurrent).to_owned());
            lines.push(format!(
                "{backing} · {}",
                span(under_section, under_instance, under_start_bar, under_bars)?
            ));
        }
        Operation::Place {
            source,
            section,
            instance,
            start_bar,
            bars,
            tracks,
            at_bar,
            transpose,
            into,
            keep,
            ..
        } => {
            lines.push(format!(
                "{} · {}",
                t(Key::AgentSourcePlace),
                source_label(source)
            ));
            let dest = at_bar
                .map(|bar| t(Key::HistoryBar).replace("{bar}", &bar.to_string()))
                .unwrap_or_else(|| t(Key::AgentSourceEnd).to_owned());
            lines.push(format!(
                "{} → {dest}",
                span(section, instance, start_bar, bars)?
            ));
            if let Some(ids) = tracks {
                lines.push(format!(
                    "{} {}",
                    t(Key::HistoryTracks),
                    ids.iter()
                        .map(|id| format!("#{id}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            } else {
                lines.push(t(Key::AgentSourceAll).to_owned());
            }
            for pair in into {
                lines.push(format!(
                    "{} #{} → #{}",
                    t(Key::Track),
                    pair.track,
                    pair.into
                ));
            }
            if transpose != 0 {
                lines.push(format!(
                    "{} {transpose:+} · {}",
                    t(Key::LayerTranspose),
                    t(Key::AgentSourceSkipAudio)
                ));
            }
            for map in keep {
                let key = match map {
                    Keep::Timing => Key::VideoMeterSection,
                    Keep::Harmony => Key::AgentSourceHarmony,
                    Keep::Sections => Key::HistorySections,
                    Keep::Lyrics => Key::HistoryLyrics,
                };
                lines.push(format!("{} · {}", t(Key::AgentSourceKeep), t(key)));
            }
        }
    }
    Some(lines.join("\n"))
}

/// Keep destructive replacements distinct from incremental changes on each clip.
fn note_edit_summary(
    session: &auris_session::Session,
    edits: &[serde_json::Value],
    language: auris_i18n::Language,
) -> Option<String> {
    use auris_session::prelude::{ClipId, midi_name};
    let t = |key: Key| key.get(language);
    // A replacement can contain 65,536 notes. Read array lengths without
    // cloning or deserializing the entire score on every frame.
    let mut lines = Vec::new();
    for edit in edits {
        let id = edit["clip"].as_u64()?;
        let change = match edit["kind"].as_str()? {
            "patch" => {
                let list = |key: &str| match edit.get(key) {
                    None => Some(&[][..]),
                    Some(v) => v.as_array().map(Vec::as_slice),
                };
                let add = list("add")?;
                let remove = list("remove")?;
                let update = list("update")?;
                if let [value] = add
                    && remove.is_empty()
                    && update.is_empty()
                {
                    let note: auris_session::live_agent::note_editing::AuthoredNote =
                        serde_json::from_value(value.clone()).ok()?;
                    t(Key::AgentNoteInsert)
                        .replace("{pitch}", &midi_name(i32::from(note.pitch)))
                        .replace("{bar}", &note.bar.to_string())
                        .replace("{beat}", &note.beat.to_string())
                        .replace("{length}", &note.length_beats.to_string())
                } else {
                    t(Key::AgentNotePatch)
                        .replace("{added}", &add.len().to_string())
                        .replace("{updated}", &update.len().to_string())
                        .replace("{removed}", &remove.len().to_string())
                }
            }
            "replace" => match edit["notes"].as_array()?.len() {
                0 => t(Key::AgentNoteClear).to_owned(),
                n => t(Key::AgentNoteReplace).replace("{count}", &n.to_string()),
            },
            _ => return None,
        };
        let mut target = format!("{} #{id}", t(Key::InspectorClip));
        if let Some((_, clip)) = session.project().midi_clip(ClipId(id)) {
            target.push_str(&format!(
                " {} ({})",
                vocal_excerpt(&clip.name),
                auris_i18n::messages::note_count(language, clip.notes.len())
            ));
        }
        lines.push(format!("{target} · {change}"));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Render a search without reading the reference audio or scanning the library.
fn instrument_search_details(
    value: &serde_json::Value,
    refresh: bool,
    language: auris_i18n::Language,
) -> Option<String> {
    let request: auris_session::SoundSearch = serde_json::from_value(value.clone()).ok()?;
    let t = |key: Key| key.get(language);
    let mut parts = vec![t(Key::TimbreMap).to_owned()];
    if !request.name.is_empty() {
        parts.push(vocal_excerpt(&request.name));
    }
    if let Some(source) = value["source"].as_str() {
        parts.push(vocal_excerpt(source));
    }
    for (key, field) in [
        (Key::Library, request.filter.library),
        (Key::TimbreMapNearest, request.like),
        (Key::AgentPhraseReference, request.audio),
    ] {
        if let Some(text) = field {
            parts.push(format!("{} {}", t(key), vocal_excerpt(&text)));
        }
    }
    let targets = request.targets;
    for (key, target) in [
        (Key::TimbreAxisBrightness, targets.brightness),
        (Key::TimbreAxisAttack, targets.attack),
        (Key::TimbreAxisSustain, targets.sustain),
        (Key::TimbreAxisNoise, targets.noise),
    ] {
        if let Some(number) = target {
            parts.push(format!("{} {number}", t(key)));
        }
    }
    let env = request.envelope;
    for (key, bounds, unit) in [
        (Key::EnvelopeAttack, env.attack_ms, "ms"),
        (Key::EnvelopeDecay, env.decay_ms, "ms"),
        (Key::EnvelopeSustain, env.sustain_db, "dB"),
        (Key::EnvelopeRelease, env.release_ms, "ms"),
    ] {
        if let Some(bounds) = bounds {
            let range = match (bounds.min, bounds.max) {
                (Some(min), Some(max)) => format!("{min}…{max}"),
                (Some(min), None) => format!("≥ {min}"),
                (None, Some(max)) => format!("≤ {max}"),
                _ => continue,
            };
            parts.push(format!("{} {range} {unit}", t(key)));
        }
    }
    parts.push(
        t(Key::AgentAudioResults)
            .replace("{first}", &request.offset.saturating_add(1).to_string())
            .replace("{count}", &request.limit.to_string()),
    );
    if refresh {
        parts.push(t(Key::TimbreMapRescan).to_owned());
    }
    Some(parts.join(" · "))
}

/// Show all affected targets without changing the command submitted for approval.
pub(crate) fn edit_details(
    session: &auris_session::Session,
    command: &serde_json::Value,
    language: auris_i18n::Language,
) -> Option<String> {
    let t = |key: Key| key.get(language);
    match command["action"].as_str()? {
        "lint_project" => {
            // Bar filters apply to findings, even when the audio pass is cached.
            let scope = match (command["start_bar"].as_u64(), command["bars"].as_u64()) {
                (None, None) => t(Key::MobileWholeSong).to_owned(),
                (Some(first), Some(count)) => approval_bars(first, count, language)?,
                (Some(first), None) => format!("{}…", approval_bars(first, 1, language)?),
                (None, Some(_)) => return None,
            };
            let check = if command["audio"] == true {
                t(Key::AgentLintAudioScope)
            } else {
                t(Key::ProblemsTab)
            };
            let findings = t(Key::AgentLintFindings).replace("{range}", &scope);
            Some(format!("{check} · {findings}"))
        }
        "automation" | "edit_timeline" | "edit_clip" | "edit_clip_curve" | "edit_glissando"
        | "mixer_graph" | "edit_recipe" | "accompaniment" => {
            super::agent_arguments::details(command, language)
        }
        "design_sfx" => {
            use auris_session::SfxDesign;
            let id = auris_session::prelude::TrackId(command["track"].as_u64()?);
            let track = session.project().track(id)?;
            let (detail, seed) = match serde_json::from_value(command["design"].clone()).ok()? {
                SfxDesign::Generate { category, seed } => {
                    let label = super::sfx_designer_ui::category_label(&category)
                        .map_or_else(|| vocal_excerpt(&category), |key| t(key).to_owned());
                    (format!("{} · {label}", t(Key::AgentSfxReplace)), seed)
                }
                SfxDesign::Mutate { seed, amount } => {
                    let percent = amount.unwrap_or(0.1).clamp(0.0, 1.0) as f64 * 100.0;
                    let amount = format!("{percent:.4}");
                    (
                        t(Key::AgentSfxVary).replace(
                            "{amount}",
                            amount.trim_end_matches('0').trim_end_matches('.'),
                        ),
                        seed,
                    )
                }
            };
            Some(format!(
                "{} #{} · {}\n{detail}\n{} · {seed}",
                t(Key::Track),
                id.0,
                vocal_excerpt(&track.name),
                t(Key::PartSeed)
            ))
        }
        "edit_harmony" => harmony_details(command, language),
        "add_track" => added_track(command, language),
        action @ ("remove_track" | "rename_track" | "add_clip") => {
            let id = auris_session::prelude::TrackId(command["track"].as_u64()?);
            let track = session.project().track(id)?;
            let target = format!(
                "{} #{} · {}",
                t(Key::Track),
                id.0,
                vocal_excerpt(&track.name)
            );
            match action {
                "remove_track" => {
                    let mut text = format!("{} · {target}", t(Key::CmdDeleteTrack));
                    let layers = session
                        .project()
                        .tracks
                        .iter()
                        .filter(|other| session.layer_source(other.id) == Some(id))
                        .map(|other| format!("#{} {}", other.id.0, vocal_excerpt(&other.name)))
                        .collect::<Vec<_>>();
                    if !layers.is_empty() {
                        text.push('\n');
                        text.push_str(&auris_i18n::messages::agent_detached_layers(
                            language,
                            layers.len(),
                        ));
                        text.push_str(&format!("\n{}", layers.join(", ")));
                    }
                    Some(text)
                }
                "rename_track" => Some(format!(
                    "{target} → {}",
                    vocal_excerpt(command["name"].as_str()?)
                )),
                _ => {
                    let span = approval_bars(
                        command["start_bar"].as_u64()?,
                        command["bars"].as_u64()?,
                        language,
                    )?;
                    let mut text = format!(
                        "{target}\n+ MIDI · {} · {span}",
                        vocal_excerpt(command["name"].as_str()?)
                    );
                    if !command["pickup_beats"].is_null() {
                        let beats = command["pickup_beats"].as_f64()?;
                        text.push_str(" · ");
                        text.push_str(
                            &t(Key::AgentClipPickup).replace("{beats}", &beats.to_string()),
                        );
                    }
                    Some(text)
                }
            }
        }
        "edit_notes" => note_edit_summary(session, command["edits"].as_array()?, language),
        "setup_tracks" | "set_harmony" | "generate_phrases" | "edit_clips"
        | "write_lyrics_batch" => batch_details(session, command, language),
        "preview" => {
            let range = &command["range"];
            let span = approval_bars(
                range["start_bar"].as_u64()?,
                range["bars"].as_u64()?,
                language,
            )?;
            Some(format!("{} · {span}", t(Key::HistoryListen)))
        }
        "source_material" => source_details(
            serde_json::from_value(command["operation"].clone()).ok()?,
            language,
        ),
        "mix_balance" => {
            let mut lines = vec![t(Key::ProblemsMix).to_owned()];
            if let Some(section) = command["section"].as_str() {
                lines.push(format!(
                    "{} #{}",
                    vocal_excerpt(section),
                    command["instance"].as_u64().unwrap_or(1)
                ));
            } else if let Some(bar) = command["start_bar"].as_u64() {
                lines.push(format!(
                    "{} · {}",
                    t(Key::HistoryBar).replace("{bar}", &bar.to_string()),
                    t(Key::AgentCueBars).replace("{count}", &command["bars"].as_u64()?.to_string())
                ));
            } else {
                lines.push(t(Key::VisualizerAuto).to_owned());
            }
            if let Some(other) = command["compare_section"].as_str() {
                lines.push(format!("↔ {}", vocal_excerpt(other)));
            }
            for track in command["foreground_tracks"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let id = track.as_u64()?;
                let name = session
                    .project()
                    .track(auris_session::prelude::TrackId(id))
                    .map(|tr| vocal_excerpt(&tr.name))
                    .unwrap_or_default();
                lines.push(format!("{} #{id} · {name}", t(Key::Track)));
            }
            Some(lines.join("\n"))
        }
        "search_drums" => {
            let mut parts = vec![t(Key::DrumMap).to_owned()];
            for field in ["name", "source", "library"] {
                if let Some(value) = command[field].as_str() {
                    parts.push(vocal_excerpt(value));
                }
            }
            if let Some(id) = command["like"].as_str() {
                parts.push(t(Key::DrumMapGroupLike).replace("{name}", &vocal_excerpt(id)));
            }
            for (field, key) in [
                ("brightness", Key::DrumAxisBrightness),
                ("weight", Key::DrumAxisWeight),
                ("decay", Key::DrumAxisDecay),
                ("noise", Key::DrumAxisNoise),
            ] {
                if let Some(value) = command["targets"][field].as_f64() {
                    parts.push(format!("{} {value}", t(key)));
                }
            }
            let limit = command["limit"].as_u64().unwrap_or(10).clamp(1, 50);
            parts.push(format!("{} ≤ {limit}", t(Key::DrumMapKits)));
            if command["refresh"] == true {
                parts.push(t(Key::DrumMapRescan).to_owned());
            }
            Some(parts.join(" · "))
        }
        "search_instruments" => {
            instrument_search_details(&command["request"], command["refresh"] == true, language)
        }
        "search_instruments_batch" => {
            let requests = command["requests"].as_array()?;
            if !(1..=8).contains(&requests.len()) {
                return None;
            }
            let mut lines = Vec::new();
            for (index, request) in requests.iter().enumerate() {
                let details = instrument_search_details(
                    request,
                    index == 0 && command["refresh"] == true,
                    language,
                )?;
                lines.push(format!("{}. {details}", index + 1));
            }
            Some(lines.join("\n"))
        }
        "workspace" => Some(command["folder"].as_str().unwrap_or_default().to_owned()),
        "import_transcription" => {
            let draft = &command["draft"];
            let data = &draft["transcription"];
            let count = |part: &serde_json::Value| {
                Some(format!(
                    "{} {}",
                    t(Key::AgentTranscriptionNotes),
                    part["notes"].as_array()?.len()
                ))
            };
            let mut text = format!(
                "{} · tick {}",
                command["name"].as_str()?,
                command["at_tick"].as_i64()?
            );
            if data["performance"]["timeline_policy"] == "replace_destination" {
                text.push('\n');
                text.push_str(t(Key::AgentTranscriptionMaps));
            }
            match draft["kind"].as_str()? {
                "piano" => text.push_str(&format!(" · {}", count(data)?)),
                "multitrack" => {
                    for part in data["tracks"].as_array()? {
                        text.push_str(&format!("\n{} · {}", part["name"].as_str()?, count(part)?));
                        if let Some(sound) = part["sound_id"].as_str() {
                            text.push_str(&format!(" · {sound}"));
                        }
                    }
                }
                _ => return None,
            }
            Some(text)
        }
        "import_audio" | "import_midi" => {
            let path = command["path"].as_str()?;
            let mut text = format!("{path} · tick {}", command["at_tick"].as_i64()?);
            if let Some(name) = command["name"].as_str() {
                text.push_str(&format!(" · {name}"));
            }
            Some(text)
        }
        "load_sample" => {
            let id = auris_session::prelude::TrackId(command["track"].as_u64()?);
            let name = &session.project().track(id)?.name;
            let mut rows = vec![format!("{name} (#{})", id.0)];
            for sample in command["samples"].as_array()? {
                let mut line = sample["path"].as_str()?.to_owned();
                if let Some(root) = sample["root_note"].as_i64() {
                    line.push_str(&format!(" · {} {root}", t(Key::AgentSampleRoot)));
                }
                rows.push(line);
            }
            Some(rows.join("\n"))
        }
        "render" => {
            let dest = &command["destination"];
            let path = dest["path"].as_str().or_else(|| dest["folder"].as_str())?;
            let mut text = format!("{} · {path}", dest["kind"].as_str()?);
            if let Some(manifest) = command["analysis"]["manifest_path"].as_str() {
                text.push_str(&format!("\n{manifest}"));
            }
            Some(text)
        }
        "export_midi" | "export_timeline" => {
            let mut text = command["output"].as_str()?.to_owned();
            if let Some(fps) = command["fps"].as_f64() {
                text.push_str(&format!(" · {fps} fps"));
            }
            if let Some(audio) = command["audio"].as_str() {
                text.push_str(&format!("\n{audio}"));
            }
            Some(text)
        }
        "verify_render" => Some(command["path"].as_str()?.into()),
        "audio_assets" => {
            use auris_session::session::audio_assets::Operation;
            let op = &command["operation"];
            let clip = match serde_json::from_value(op.clone()).ok()? {
                Operation::Search {
                    root,
                    query,
                    recursive,
                    ..
                } => {
                    let mut details = Vec::new();
                    if let Some(folder) = root {
                        details.push(folder);
                    }
                    if recursive {
                        details.push(t(Key::AgentSearchSubfolders).to_string());
                    }
                    if !query.is_empty() {
                        details.push(format!("“{query}”"));
                    }
                    return Some(details.join(" · "));
                }
                Operation::Inspect { clip } | Operation::Process { clip, .. } => clip,
                Operation::SearchOnline {
                    query,
                    limit,
                    offset,
                } => {
                    return Some(format!(
                        "Wikimedia Commons · {query:?}\n{}",
                        t(Key::AgentAudioResults)
                            .replace("{first}", &offset.saturating_add(1).to_string())
                            .replace("{count}", &limit.unwrap_or(5).to_string())
                    ));
                }
                Operation::InspectPage { url } | Operation::PreviewUrl { url } => {
                    return Some(format!("{url:?}"));
                }
                Operation::ImportUrl {
                    url,
                    name,
                    at_tick,
                    source_page,
                    attribution,
                    license,
                    expected_sha256,
                } => {
                    let mut lines = vec![format!("{url:?}"), format!("{name:?} · tick {at_tick}")];
                    for (key, value) in [
                        (Key::AgentAudioSourcePage, source_page),
                        (Key::AgentAudioCredit, attribution),
                        (Key::AgentAudioLicense, license),
                    ] {
                        if let Some(value) = value.filter(|s| !s.trim().is_empty()) {
                            lines.push(format!("{} · {value:?}", t(key)));
                        } else if key == Key::AgentAudioLicense {
                            lines.push(t(Key::AgentAudioNoLicense).to_owned());
                        }
                    }
                    lines.push(expected_sha256.map_or_else(
                        || t(Key::AgentAudioNoHash).to_owned(),
                        |hash| format!("SHA-256 · {hash:?}"),
                    ));
                    return Some(lines.join("\n"));
                }
            };
            let mut lines = vec![format!("{} #{clip}", t(Key::InspectorClip))];
            for (field, key) in [
                ("start_seconds", Key::ClipProcessCropStart),
                ("end_seconds", Key::ClipProcessCropEnd),
                ("reverse", Key::ClipProcessReverse),
                ("pitch_semitones", Key::ClipProcessPitch),
                ("keep_length", Key::ClipProcessKeepLength),
                ("stretch", Key::ClipProcessStretch),
                ("fade_in_seconds", Key::ClipProcessFadeIn),
                ("fade_out_seconds", Key::ClipProcessFadeOut),
                ("normalize_peak_db", Key::ClipProcessPeak),
            ] {
                match &op[field] {
                    serde_json::Value::Number(n) => lines.push(format!("{} {n}", t(key))),
                    serde_json::Value::Bool(true) => lines.push(t(key).to_string()),
                    _ => {}
                }
            }
            Some(lines.join("\n"))
        }
        "sound_design" => {
            let operation = serde_json::from_value(command["operation"].clone()).ok()?;
            Some(sound_measurement(session, operation, language))
        }
        "plugin_state" => {
            use auris_session::{
                prelude::TrackId,
                session::plugin_state::{StateEncoding, decode_state},
            };
            let id = TrackId(command["track"].as_u64()?);
            let track = session.project().track(id)?;
            let instrument = track.kind.as_instrument()?;
            let name = session
                .hosted_instrument_name(id)
                .unwrap_or(&instrument.instrument_id);
            let mut label = format!("{} (#{}) · {name}", track.name, id.0);
            let op = &command["operation"];
            if op["kind"] == "write" {
                let encoding: StateEncoding =
                    serde_json::from_value(op["encoding"].clone()).ok()?;
                label.push_str(&format!(" · {}", op["encoding"].as_str()?));
                if let Ok(bytes) = decode_state(encoding, op["state"].as_str()?) {
                    label.push_str(&format!(" · {} B", bytes.len()));
                }
            }
            Some(label)
        }
        "edit_sample_map" => {
            use auris_session::prelude::TrackId;
            let id = TrackId(command["track"].as_u64()?);
            let map = session.track_sample_map(id);
            let track = session.project().track(id)?;
            let mut rows = vec![format!(
                "{} (#{}) · {}",
                track.name,
                id.0,
                t(Key::SamplerSamples)
            )];
            let label = |index: usize| {
                map.get(index).map_or_else(
                    || format!("#{index}"),
                    |zone| format!("#{index} {}", vocal_excerpt(&zone.name)),
                )
            };
            for item in command["edits"].as_array().into_iter().flatten() {
                let edit: auris_session::session::SampleZoneEdit =
                    serde_json::from_value(item.clone()).ok()?;
                rows.push(format!(
                    "{} · {}",
                    label(edit.zone),
                    sample_changes(&edit, language)
                ));
            }
            for item in command["remove"].as_array().into_iter().flatten() {
                rows.push(format!(
                    "{} · {}",
                    t(Key::SamplerRemoveSample),
                    label(usize::try_from(item.as_u64()?).ok()?)
                ));
            }
            Some(rows.join("\n"))
        }
        "checkpoints" => {
            let op = &command["operation"];
            let reference = |key: &str| op[key].as_str().map(str::to_owned);
            match op["kind"].as_str()? {
                "list" => Some(format!(
                    "{} · #{}",
                    t(Key::HistoryVersions),
                    op["offset"].as_u64().unwrap_or_default().saturating_add(1)
                )),
                "create" => Some(format!(
                    "{} · {}",
                    t(Key::AgentVersionCreate),
                    reference("name")?
                )),
                "compare" => Some(format!(
                    "{} · {} → {}",
                    t(Key::AgentVersionCompare),
                    reference("from")?,
                    reference("to").unwrap_or_else(|| t(Key::AgentCurrentSong).into())
                )),
                "restore" => Some(format!(
                    "{} · {}\n{}",
                    t(Key::HistoryRestore),
                    reference("version")?,
                    t(Key::AgentVersionRestore)
                )),
                _ => None,
            }
        }
        "history" => {
            let op = &command["operation"];
            let kind = op["kind"].as_str()?;
            let action = match kind {
                "read" => return Some(t(Key::AgentHistoryRead).into()),
                "undo" => t(Key::CmdUndo),
                "redo" => t(Key::CmdRedo),
                "branch" => {
                    let id = op["id"].as_u64()?;
                    let branch = session.undo_branches().into_iter().find(|b| b.id == id)?;
                    let label = history_ui::branch_label(
                        branch.steps,
                        t(history_ui::edit_key(branch.last_edit)),
                        branch.agent,
                        language,
                    );
                    return Some(format!(
                        "{} #{id} · {label} · r{}",
                        t(Key::HistoryRestore),
                        op["expected_revision"].as_u64()?
                    ));
                }
                _ => return None,
            };
            Some(format!(
                "{action} · {} #{} · r{}",
                t(Key::HistoryReasonAgent),
                op["group"].as_u64()?,
                op["expected_revision"].as_u64()?
            ))
        }
        "compose_cue" => {
            let cue = &command["cue"];
            let mut parts = vec![format!("{} · {}", t(Key::AgentCue), cue["kind"].as_str()?)];
            parts.push(cue["at_bar"].as_u64().map_or_else(
                || t(Key::AgentCueAfter).to_owned(),
                |n| t(Key::HistoryBar).replace("{bar}", &n.to_string()),
            ));
            if let Some(bars) = cue["bars"].as_u64() {
                parts.push(t(Key::AgentCueBars).replace("{count}", &bars.to_string()));
            } else if let Some(seconds) = cue["seconds"].as_f64() {
                parts.push(format!("{seconds} s"));
            }
            for (role, key) in [
                ("lead", Key::PresetLead),
                ("chords", Key::HistoryChords),
                ("bass", Key::PresetBass),
                ("drums", Key::PresetDrums),
            ] {
                if let Some(id) = cue[role].as_u64() {
                    let track = session
                        .project()
                        .track(auris_session::prelude::TrackId(id))?;
                    parts.push(format!("{} · {} (#{id})", t(key), track.name));
                }
            }
            parts.push(format!(
                "{} · {}",
                t(Key::PartSeed),
                cue["seed"].as_u64().unwrap_or_default()
            ));
            Some(parts.join("\n"))
        }
        "set_instrument_params" => {
            let edits = command["edits"].as_array()?;
            if !(1..=256).contains(&edits.len()) {
                return None;
            }
            edits
                .iter()
                .map(|edit| {
                    let id = edit["track"].as_u64()?;
                    let name = session
                        .project()
                        .track(auris_session::prelude::TrackId(id))
                        .map_or_else(String::new, |track| format!("“{}” ", track.name));
                    Some(format!(
                        "{name}#{id} · {} → {}",
                        edit["param"].as_str()?,
                        edit["value"].as_number()?
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .map(|items| items.join("\n"))
        }
        action @ ("inspect_performance" | "set_performance") => {
            let mut text = format!("{} #{}", t(Key::InspectorClip), command["clip"].as_u64()?);
            if let Some(voice) = command["drum_voice"].as_str() {
                text.push_str(&format!(" · {voice}"));
            }
            if action == "set_performance" {
                text.push_str(&format!(": {}", performance(&command["settings"])?));
            }
            Some(text)
        }
        "set_loop" => {
            let first = u32::try_from(command["start_bar"].as_u64()?).ok()?;
            let count = u32::try_from(command["bars"].as_u64()?).ok()?;
            let last = first.checked_add(count.checked_sub(1)?)?;
            Some(history_ui::bars(
                auris_session::diff::Bars { first, last },
                language,
            ))
        }
        _ => vocal_details(session, command, t),
    }
}

/// Describe the actual singer and take without loading a voice or contacting its engine.
pub(crate) fn vocal_details(
    session: &auris_session::prelude::Session,
    command: &serde_json::Value,
    t: impl Fn(Key) -> &'static str,
) -> Option<String> {
    use auris_session::prelude::TrackId;
    let action = command["action"].as_str()?;
    if matches!(
        action,
        "search_voices"
            | "measure_voice_range"
            | "inspect_singer"
            | "analyze_lyrics"
            | "lyric_accent"
            | "lyric_rhythm"
    ) {
        use auris_session::{live_agent::Command, prelude::midi_name};
        let singer = |track| {
            let name = session
                .project()
                .track(TrackId(track))
                .map(|track| vocal_excerpt(&track.name))
                .unwrap_or_default();
            format!("{} #{track} · {name}", t(Key::TrackKindSinger))
        };
        let mut lines = Vec::new();
        match serde_json::from_value::<Command>(command.clone()).ok()? {
            Command::SearchVoices {
                name,
                targets,
                like,
                melody,
                limit,
                refresh,
            } => {
                lines.push(format!(
                    "{} · {}",
                    t(Key::VoiceMap),
                    t(Key::AgentVoiceLimit).replace("{count}", &limit.unwrap_or(8).to_string())
                ));
                if refresh {
                    lines.push(t(Key::AgentVoiceRemeasure).to_owned());
                }
                if let Some(name) = name {
                    lines.push(vocal_excerpt(&name));
                }
                if let Some(span) = melody {
                    lines.push(
                        t(Key::AgentVoiceMelody)
                            .replace("{low}", &midi_name(span.low.into()))
                            .replace("{high}", &midi_name(span.high.into())),
                    );
                }
                if let Some(targets) = targets {
                    for (key, value) in [
                        (Key::VoiceAxisBrightness, targets.brightness),
                        (Key::VoiceAxisBreathiness, targets.breathiness),
                        (Key::VoiceAxisDepth, targets.depth),
                    ] {
                        if let Some(value) = value {
                            lines.push(format!("{} · {value}", t(key)));
                        }
                    }
                }
                if let Some(reference) = like {
                    lines.push(format!(
                        "{} · {:?} · {:?}",
                        t(Key::VoiceMapNearest),
                        reference.voice,
                        reference.speaker
                    ));
                }
            }
            Command::MeasureVoiceRange { voice, speakers } => {
                lines.push(format!("{} · {voice:?}", t(Key::AgentVoiceMeasure)));
                match speakers {
                    None => lines.push(t(Key::AgentVoiceAllSpeakers).to_owned()),
                    Some(names) => {
                        lines.push(format!("{} · {}", t(Key::SingerSpeakerLabel), names.len()));
                        lines.extend(names.iter().map(|name| vocal_excerpt(name)));
                    }
                }
            }
            Command::InspectSinger {
                track,
                offset,
                section_offset,
            } => {
                lines.push(singer(track));
                lines.push(
                    t(Key::AgentSingerOffsets)
                        .replace("{speaker}", &offset.saturating_add(1).to_string())
                        .replace("{section}", &section_offset.saturating_add(1).to_string()),
                );
            }
            Command::AnalyzeLyrics {
                text,
                readings,
                fit,
            } => {
                lines.push(format!(
                    "{} · {}",
                    t(Key::HistoryLyrics),
                    vocal_excerpt(&text)
                ));
                for item in readings {
                    lines.push(format!(
                        "{} #{} · {}",
                        t(Key::AgentVocalReading),
                        item.phrase,
                        vocal_excerpt(&item.kana)
                    ));
                }
                for item in fit {
                    lines.push(format!(
                        "{} #{} · {}",
                        t(Key::AgentTranscriptionNotes),
                        item.phrase,
                        item.notes
                    ));
                }
            }
            Command::LyricAccent { track, accents } => {
                lines.push(format!("{} · {}", t(Key::AgentLyricAccent), singer(track)));
                for item in accents {
                    lines.push(format!("#{} · {}", item.line, vocal_excerpt(&item.accent)));
                }
            }
            Command::LyricRhythm { track } => {
                lines.push(format!("{} · {}", t(Key::AgentLyricRhythm), singer(track)))
            }
            _ => return None,
        }
        return Some(lines.join("\n"));
    }
    if action == "edit_lyrics" {
        use auris_session::live_agent::lyric_annotation::Operation as Caption;
        let operation: Caption = serde_json::from_value(command["operation"].clone()).ok()?;
        return match operation {
            Caption::Clear { start_bar, bars } => Some(format!(
                "{} · {}–{}",
                t(Key::AgentCaptionClear),
                start_bar,
                start_bar.checked_add(bars)?.checked_sub(1)?
            )),
            Caption::Write { lines } if (1..=512).contains(&lines.len()) => Some(
                lines
                    .into_iter()
                    .map(|line| {
                        format!(
                            "{}:{} → {}:{} · {}",
                            line.start_bar,
                            line.start_beat,
                            line.end_bar,
                            line.end_beat,
                            vocal_excerpt(&line.text)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Caption::FromVocals { track } => {
                let name = track.map_or_else(
                    || t(Key::AgentLeadSinger).to_string(),
                    |id| {
                        let name = session
                            .project()
                            .track(TrackId(id))
                            .map(|track| vocal_excerpt(&track.name))
                            .unwrap_or_default();
                        format!("#{id} {name}")
                    },
                );
                Some(format!("{} · {name}", t(Key::MenuLyricsFromVocals)))
            }
            _ => None,
        };
    }
    if action == "diagnose_song" || action == "repair_lyrics" {
        let mut lines = Vec::new();
        if action == "diagnose_song" {
            let pairs = command["comparisons"].as_array()?;
            if !(1..=16).contains(&pairs.len()) {
                return None;
            }
            for (i, pair) in pairs.iter().enumerate() {
                lines.push(format!(
                    "{}. {}",
                    i + 1,
                    phrase_details(session, &pair["reference"], Key::AgentPhraseReference, &t)?
                ));
                lines.push(phrase_details(
                    session,
                    &pair["target"],
                    Key::AgentPhraseTarget,
                    &t,
                )?);
            }
        } else {
            lines.push(phrase_details(
                session,
                &command["target"],
                Key::AgentPhraseTarget,
                &t,
            )?);
            if !command["reference"].is_null() {
                lines.push(phrase_details(
                    session,
                    &command["reference"],
                    Key::AgentPhraseReference,
                    &t,
                )?);
            }
            if let Some(words) = command["required_keywords"]
                .as_array()
                .filter(|v| !v.is_empty())
            {
                if words.len() > 32 {
                    return None;
                }
                let words = words
                    .iter()
                    .map(|v| v.as_str().map(vocal_excerpt))
                    .collect::<Option<Vec<_>>>()?;
                lines.push(format!(
                    "{} · {}",
                    t(Key::AgentRequiredWords),
                    words.join(", ")
                ));
            }
            let candidates = command["candidates"].as_array()?;
            if !(1..=3).contains(&candidates.len()) {
                return None;
            }
            for (i, candidate) in candidates.iter().enumerate() {
                let mut line = format!("{}. {}", i + 1, vocal_excerpt(candidate["text"].as_str()?));
                if let Some(reading) = candidate["reading"].as_str() {
                    line.push_str(&format!(
                        " · {} {}",
                        t(Key::AgentVocalReading),
                        vocal_excerpt(reading)
                    ));
                }
                lines.push(line);
            }
        }
        return Some(lines.join("\n"));
    }
    if matches!(action, "write_lyrics" | "edit_vocal_notes") {
        let id = auris_session::prelude::ClipId(command["clip"].as_u64()?);
        let mut lines = vec![format!("{} #{}", t(Key::InspectorClip), id.0)];
        if let Some((track, clip)) = session.project().midi_clip(id)
            && let Some(track) = session.project().track(track)
        {
            lines[0].push_str(&format!(
                " · {} / {}",
                vocal_excerpt(&track.name),
                vocal_excerpt(&clip.name)
            ));
        }
        if action == "write_lyrics" {
            if let Some(from) = command["from"].as_u64() {
                lines.push(format!("{} #{from}", t(Key::AgentVocalFrom)));
            }
            lines.push(format!(
                "{} · {}",
                t(Key::HistoryLyrics),
                vocal_excerpt(command["text"].as_str()?)
            ));
            if let Some(reading) = command["reading"].as_str() {
                lines.push(format!(
                    "{} · {}",
                    t(Key::AgentVocalReading),
                    vocal_excerpt(reading)
                ));
            }
        } else {
            let edits = command["edits"].as_array()?;
            if edits.is_empty() || edits.len() > 256 {
                return None;
            }
            for edit in edits {
                lines.push(vocal_change(edit, &t)?);
            }
        }
        return Some(lines.join("\n"));
    }
    if action == "list_voices" {
        let offset = command["offset"].as_u64().unwrap_or(0);
        let speaker = command["speaker_offset"].as_u64().unwrap_or(0);
        let voices = format!(
            "{} · {}-{}",
            t(Key::SingerVoiceLabel),
            offset.saturating_add(1),
            offset.saturating_add(16)
        );
        return Some(format!(
            "{voices}\nVOICEVOX · {} · {}-{}",
            t(Key::SingerSpeakerLabel),
            speaker.saturating_add(1),
            speaker.saturating_add(8)
        ));
    }
    if !matches!(action, "sing" | "set_singer_voice") {
        return None;
    }
    let id = TrackId(command["track"].as_u64()?);
    let track = session.project().track(id)?;
    let singer = track.kind.as_singer()?;
    let mut lines = vec![format!(
        "{} · {} (#{})",
        t(Key::TrackKindSinger),
        track.name,
        id.0
    )];
    if let Ok(state) = session.singer_take_state(id) {
        lines.push(t(singer_labels::take_key(state)).to_owned());
    }
    // Rendering an approval must not open the connection file or expose its URL.
    let changing = action == "set_singer_voice";
    let current = session.singer_voice_info(id).ok().flatten();
    let voice_label = if changing {
        Key::AgentApprovalCurrentVoice
    } else {
        Key::SingerVoiceLabel
    };
    if let Some(info) = &current {
        lines.push(format!(
            "{} · {} ({})",
            t(voice_label),
            info.name,
            t(singer_labels::backend_key(info.backend))
        ));
        lines.push(format!(
            "{} · {}",
            t(Key::SingerSpeakerLabel),
            info.speaker
                .as_deref()
                .unwrap_or_else(|| t(Key::SingerDefaultSpeaker))
        ));
    } else if changing {
        lines.push(format!("{} · {}", t(voice_label), t(Key::ValueNotSet)));
    } else {
        lines.push(t(Key::SingerNoVoice).to_owned());
    }
    let backend = if changing {
        let voice = command["voice"].as_str()?;
        lines.push(format!(
            "{} · {}",
            t(Key::AgentApprovalRequestedVoice),
            voice
        ));
        lines.push(format!(
            "{} · {}",
            t(Key::SingerSpeakerLabel),
            command["speaker"]
                .as_str()
                .unwrap_or_else(|| t(Key::SingerDefaultSpeaker))
        ));
        auris_session::BackendKind::from_path(std::path::Path::new(voice))
    } else {
        current.map(|info| info.backend)
    };
    if backend == Some(auris_session::BackendKind::Voicevox) {
        lines.push(t(Key::AgentApprovalVoicevoxAccess).to_owned());
    }
    if !changing {
        let seed = command["seed"]
            .as_u64()
            .or_else(|| singer.take.as_ref().map(|take| take.seed))
            .unwrap_or_default();
        lines.push(format!("{} · {seed}", t(Key::PartSeed)));
    }
    Some(lines.join("\n"))
}

/// Keep the project and tool visible even when the arguments are collapsed.
pub(crate) fn approval_heading(
    project: &str,
    operation: &Operation,
    command: &serde_json::Value,
    t: impl Fn(Key) -> &'static str,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_shrink_0()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t(Key::AgentApprovalTitle)),
        )
        .when_some(approval_summary(operation, command), |this, summary| {
            this.child(
                div()
                    .id("agent-approval-summary")
                    .debug_selector(|| "agent-approval-summary".into())
                    .child(t(summary)),
            )
        })
        .child(
            div()
                .id("agent-approval-target")
                .debug_selector(|| "agent-approval-target".into())
                .text_xs()
                .child(format!("{project} — {}", operation.name)),
        )
}

/// Keep line breaks on both GPUI backends. The parent owns scrolling so the
/// handset can expand long arguments inside its existing transcript.
pub(crate) fn approval_arguments(args: &serde_json::Value) -> Div {
    let text = serde_json::to_string_pretty(args).unwrap_or_default();
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_w_0()
        .text_xs()
        .children(
            text.lines()
                .map(|line| div().flex_shrink_0().child(line.to_owned())),
        )
}

pub(crate) fn approval_description(id: u64, text: String) -> gpui::Stateful<Div> {
    div()
        .id(("agent-approval-description", id as usize))
        .max_h_32()
        .overflow_y_scroll()
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn instrument_cards_keep_reference_ranges_and_paging_in_each_request() {
        use auris_i18n::Language::Japanese;
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card = |cmd| edit_details(&session, &cmd, Japanese).unwrap();
        let request = json!({"audio":"samples/ref.wav","targets":{"attack":0.35,"noise":0.9},
            "envelope":{"attack_ms":{"max":12},"release_ms":{"min":800},
            "sustain_db":{"min":-12,"max":-4}}});
        let single = card(json!({"action":"search_instruments","request":request,"refresh":true}));
        for expected in [
            "samples/ref.wav",
            "0.35",
            "0.9",
            "≤ 12 ms",
            "≥ 800 ms",
            "-12…-4 dB",
            "1件目から最大10件",
            Key::TimbreMapRescan.get(Japanese),
        ] {
            assert!(single.contains(expected), "{single}");
        }
        let batch = card(json!({"action":"search_instruments_batch","refresh":true,
            "requests":[request, {"like":"patch-1","library":"Bank","limit":5}]}));
        assert_eq!(batch.lines().next().unwrap(), format!("1. {single}"));
        assert_eq!(batch.matches(Key::TimbreMapRescan.get(Japanese)).count(), 1);
        let next = card(json!({"action":"search_instruments","request":{"offset":10,"limit":5}}));
        assert!(next.contains("11件目から最大5件"));
    }

    #[test]
    fn drum_search_card_shows_source_and_all_acoustic_targets() {
        use auris_i18n::Language::Japanese;
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let cmd = json!({"action":"search_drums","source":"builtin","refresh":true,
            "targets":{"brightness":0.1,"weight":0.2,"decay":0.3,"noise":0.4}});
        let text = edit_details(&session, &cmd, Japanese).unwrap();
        for part in [
            "builtin",
            "0.1",
            "0.2",
            "0.3",
            "ノイズ感 0.4",
            "≤ 10",
            Key::DrumMapRescan.get(Japanese),
        ] {
            assert!(text.contains(part), "{text}");
        }
    }

    #[test]
    fn lint_cards_distinguish_the_audio_pass_from_the_report_filter() {
        use auris_i18n::Language::{English, Japanese};
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let mut cmd = json!({"action":"lint_project", "audio":true, "start_bar":3, "bars":2});
        let text = edit_details(&session, &cmd, English).unwrap();
        assert!(text.contains("whole song") && text.contains("bars 3–4"));
        cmd["bars"] = json!(null);
        let text = edit_details(&session, &cmd, Japanese).unwrap();
        assert!(text.contains("曲全体") && text.contains("3小節…"));
        cmd["audio"] = json!(false);
        assert!(
            !edit_details(&session, &cmd, Japanese)
                .unwrap()
                .contains("音声解析")
        );
        cmd["bars"] = json!(0);
        assert!(edit_details(&session, &cmd, English).is_none());
    }

    #[test]
    fn configured_rules_keep_stable_ids_and_respect_one_time_operations() {
        let mut policy = auris_session::agent_policy::Policy::default();
        let audio = "export_audio_attachment";
        policy.set_rule("*", Some(false)).unwrap();
        policy.set_rule(audio, Some(true)).unwrap();
        let (_, all) = rule_list(&policy, |_| true, Some(audio), false);
        let (index, row) = all.iter().find(|(_, row)| row.operation == audio).unwrap();
        assert!(!row.allow && !row.deny);
        assert_eq!(row.next, Some(false));
        let (_, configured) = rule_list(&policy, |_| true, Some(audio), true);
        assert_eq!(configured.len(), 1);
        assert_eq!(configured[0].1.operation, "*");
        let (_, desktop) = rule_list(&policy, |_| true, None, true);
        assert!(
            desktop
                .iter()
                .any(|(_, row)| row.operation == audio && row.allow)
        );
        policy.set_rule(audio, row.next).unwrap();
        let (_, filtered) = rule_list(&policy, |op| op != "*", Some(audio), true);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, *index);
        assert!(filtered[0].1.deny);
        policy.set_rule(audio, filtered[0].1.next).unwrap();
        assert!(
            rule_list(&policy, |op| op != "*", Some(audio), true)
                .1
                .is_empty()
        );
    }

    #[test]
    fn approval_shows_actual_changes_from_the_serialized_command() {
        let patch: auris_session::live_agent::performance::PerformancePatch =
            serde_json::from_value(json!({"swing_percent":60})).unwrap();
        let values = serde_json::to_value(patch).unwrap();
        assert_eq!(performance(&values).unwrap(), "swing_percent=60");
        assert!(values.get("humanize").is_some());
        let summary = performance(
            &json!({"humanize":0,"reset":["swing"],"pitch":{"glide_ms":0,"unused":null}}),
        )
        .unwrap();
        assert!(
            summary.contains("humanize=0")
                && summary.contains("swing")
                && summary.contains("glide_ms")
                && !summary.contains("unused")
        );
    }

    #[test]
    fn transcription_cards_distinguish_preview_and_apply_and_list_parts() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        for preview in [false, true] {
            let command = json!({"action":"import_transcription","name":"Song","at_tick":960,"preview":preview,
                "draft":{"kind":"piano","transcription":{"source":{"method":"external"},"seconds":1.0,
                "notes":[{"pitch":60,"start":0.0,"end":1.0,"strength":0.7}]}}});
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(
                approval_summary(&op, &command),
                Some(if preview {
                    Key::AgentTranscriptionPreview
                } else {
                    Key::AgentTranscriptionApply
                })
            );
            let mut command = command;
            let details = |cmd: &serde_json::Value| {
                edit_details(&session, cmd, auris_i18n::Language::English).unwrap()
            };
            assert_eq!(details(&command), "Song · tick 960 · Notes 1");
            command["draft"] = json!({"kind":"multitrack","transcription":{"tracks":[{"name":"Lead","notes":[{},{}]},{"name":"Bass","sound_id":"sound-1","notes":[{}]}]}});
            assert_eq!(
                details(&command),
                "Song · tick 960\nLead · Notes 2\nBass · Notes 1 · sound-1"
            );
            command["draft"]["transcription"]["performance"] =
                json!({"timeline_policy":"replace_destination"});
            assert!(details(&command).contains("tempo and meter"));
        }
    }

    #[test]
    fn file_cards_include_secondary_inputs_and_outputs() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let id = session.add_default_instrument_track("Keys").unwrap();
        let cmd = json!({"action":"render","destination":{"kind":"mix","path":"renders/mix.wav"}});
        let op = Operation::parse("edit_project", &json!({"command":cmd})).unwrap();
        assert!(matches!(
            approval_summary(&op, &cmd),
            Some(Key::AgentWorkspaceRender)
        ));
        let card = |cmd| edit_details(&session, &cmd, auris_i18n::Language::English).unwrap();
        let timeline = card(
            json!({"action":"export_timeline","output":"bars.csv","fps":30,"audio":"mix.wav"}),
        );
        assert!(
            timeline.contains("bars.csv")
                && timeline.contains("30 fps")
                && timeline.contains("mix.wav")
        );
        let render = card(
            json!({"action":"render","destination":{"kind":"stems","folder":"stems/v1"},"analysis":{"manifest_path":"info.json"}}),
        );
        assert!(render.contains("stems/v1") && render.contains("info.json"));
        let samples = card(
            json!({"action":"load_sample","track":id.0,"samples":[{"path":"a.wav"},{"path":"b.wav","root_note":48}]}),
        );
        for text in ["Keys", "a.wav", "b.wav", "48"] {
            assert!(samples.contains(text));
        }
    }

    #[test]
    fn voice_search_cards_distinguish_rescans_ranges_and_speaker_scope() {
        use auris_i18n::Language::{English, Japanese};
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        for lang in [English, Japanese] {
            let card = |cmd| edit_details(&session, &cmd, lang).unwrap();
            let plain = card(json!({"action":"search_voices"}));
            assert!(plain.contains('8') && !plain.contains(Key::AgentVoiceRemeasure.get(lang)));
            let search = card(
                json!({"action":"search_voices","name":"Solo","refresh":true,"limit":4,
                "like":{"voice":"ref.vvm","speaker":"Soft"},"targets":{"brightness":0.75,"breathiness":0.25,"depth":0.0},
                "melody":{"low":60,"high":72}}),
            );
            for expected in [
                "Solo",
                "Soft",
                "ref.vvm",
                "0.75",
                "0.25",
                Key::VoiceAxisDepth.get(lang),
                Key::AgentVoiceRemeasure.get(lang),
            ] {
                assert!(search.contains(expected), "{search}");
            }
            assert!(search.contains(&auris_session::prelude::midi_name(72)));
            let all = card(json!({"action":"measure_voice_range","voice":"a.vvm"}));
            let one = card(
                json!({"action":"measure_voice_range","voice":"a.vvm","speakers":["Whisper"]}),
            );
            assert!(all.contains(Key::AgentVoiceAllSpeakers.get(lang)));
            assert!(one.contains("Whisper") && !one.contains(Key::AgentVoiceAllSpeakers.get(lang)));
        }
    }

    #[test]
    fn lyric_cards_show_readings_separately_from_words_and_keep_the_singer() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let card = |cmd| edit_details(&session, &cmd, auris_i18n::Language::Japanese).unwrap();
        let text = card(
            json!({"action":"analyze_lyrics","text":"空","readings":[{"phrase":1,"kana":"そら"}],"fit":[{"phrase":1,"notes":2}]}),
        );
        assert!(text.contains("空") && text.contains("そら") && text.contains('2'));
        let accent = card(
            json!({"action":"lyric_accent","track":track.0,"accents":[{"line":3,"accent":"そ＼ら"}]}),
        );
        assert!(accent.contains("Lead") && accent.contains("#3") && accent.contains("そ＼ら"));
        assert!(card(json!({"action":"lyric_rhythm","track":track.0})).contains("Lead"));
        let page = card(
            json!({"action":"inspect_singer","track":track.0,"offset":128,"section_offset":16}),
        );
        assert!(page.contains("129") && page.contains("17"));
    }

    #[test]
    fn harmony_cards_share_ranges_and_warn_about_each_kind_of_removal() {
        use auris_i18n::Language::{English, Japanese};
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let cmd = json!({"action":"edit_harmony","start_bar":3,"bars":4,"key":"D major","chords":["I","IV V"],"section":"Verse"});
        let text = edit_details(&session, &cmd, Japanese).unwrap();
        for value in [
            "3–6小節",
            "キー",
            "D major",
            "コード",
            "IV V",
            "セクション",
            "Verse",
        ] {
            assert!(text.contains(value), "{text}");
        }
        let song = json!({"action":"set_harmony","key":"F major","sections":[{"start_bar":3,"bars":4,"key":"D major"}]});
        let card = edit_details(&session, &song, Japanese).unwrap();
        assert!(
            card.starts_with("1小節 · キー \"F major\"\n1. 3–6小節 · キー \"D major\""),
            "{card}"
        );
        assert!(!clears_harmony(&cmd));
        for (field, clear, key) in HARMONY_FIELDS {
            let mut item = json!({"start_bar":7,"bars":1});
            item[clear] = json!(true);
            let batch = json!({"action":"set_harmony","sections":[item]});
            item["action"] = json!("edit_harmony");
            for command in [&item, &batch] {
                let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
                assert_eq!(
                    approval_summary(&op, command),
                    Some(Key::AgentApprovalReplaces),
                    "{field}"
                );
            }
            for lang in [English, Japanese] {
                let single = edit_details(&session, &item, lang).unwrap();
                assert!(
                    single.contains(key.get(lang)) && single.contains(Key::MenuClear.get(lang))
                );
                assert_eq!(
                    edit_details(&session, &batch, lang).unwrap(),
                    format!("1. {single}")
                );
            }
        }
        assert!(
            edit_details(
                &session,
                &json!({"action":"edit_harmony","start_bar":1,"bars":0}),
                English
            )
            .is_none()
        );
    }

    #[test]
    fn track_cards_show_stable_targets_pickups_and_detached_layers() {
        use auris_i18n::Language::{English, Japanese};
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let layer = session.add_default_layer_track(track, "Octave").unwrap();
        let card = |cmd, lang| edit_details(&session, &cmd, lang).unwrap();
        let add = json!({"action":"add_track","kind":"singer","name":"Solo"});
        assert!(card(add, Japanese).contains(Key::TrackKindSinger.get(Japanese)));
        let rename = card(
            json!({"action":"rename_track","track":track.0,"name":"Pad"}),
            English,
        );
        assert!(rename.contains("Lead") && rename.contains("Pad"));
        let mut clip = json!({"action":"add_clip","track":track.0,"name":"Hook","start_bar":3,"bars":4,"pickup_beats":0.5});
        let text = card(clip.clone(), English);
        assert!(
            text.contains("Lead")
                && text.contains("Hook")
                && text.contains("bars 3–6")
                && text.contains("0.5")
        );
        assert!(card(clip.clone(), Japanese).contains("0.5"));
        clip["pickup_beats"] = serde_json::Value::Null;
        assert!(!card(clip.clone(), English).contains("pickup"));
        clip["bars"] = json!(0);
        assert!(edit_details(&session, &clip, English).is_none());
        let remove = card(json!({"action":"remove_track","track":track.0}), Japanese);
        assert!(
            remove.contains("Lead")
                && remove.contains("Octave")
                && remove.contains(&format!("#{}", layer.0))
        );
        assert_eq!(session.layer_source(layer), Some(track));
    }

    #[test]
    fn note_cards_distinguish_patch_replace_and_clear_in_both_languages() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let note = json!({"pitch":60,"bar":3,"beat":2.5,"length_beats":0.5,"velocity":0.7});
        let cmd = json!({"action":"edit_notes","edits":[
            {"kind":"patch","clip":91,"add":[note]},
            {"kind":"patch","clip":92,"remove":[2,3],"update":[{"index":0,"pitch":64}]},
            {"kind":"replace","clip":93,"notes":[note,note]},
            {"kind":"replace","clip":94,"notes":[]}
        ]});
        for (language, fragments) in [
            (
                auris_i18n::Language::English,
                [
                    "bar 3",
                    "remove 2",
                    "Replace all notes with 2",
                    "Clear all notes",
                ],
            ),
            (
                auris_i18n::Language::Japanese,
                ["3小節", "削除 2", "2音に", "全削除"],
            ),
        ] {
            let text = edit_details(&session, &cmd, language).unwrap();
            assert_eq!(text.lines().count(), 4);
            assert!(text.contains("2.5") && text.contains("0.5"));
            for (i, (line, fragment)) in text.lines().zip(fragments).enumerate() {
                assert!(
                    line.contains(&format!("#{}", 91 + i)) && line.contains(fragment),
                    "{line}"
                );
            }
        }
    }

    #[test]
    fn sfx_approval_distinguishes_replacement_and_variation() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let id = session.add_default_instrument_track("FX").unwrap();
        for lang in [
            auris_i18n::Language::English,
            auris_i18n::Language::Japanese,
        ] {
            let card = |design| {
                edit_details(
                    &session,
                    &json!({"action":"design_sfx","track":id.0,"design":design}),
                    lang,
                )
                .unwrap()
            };
            let replace = card(json!({"kind":"generate","category":"laser","seed":314}));
            for label in [
                "FX",
                "314",
                Key::PartSeed.get(lang),
                Key::SfxLaser.get(lang),
                Key::AgentSfxReplace.get(lang),
            ] {
                assert!(replace.contains(label), "{replace}");
            }
            for (amount, expected) in [(None, "10%"), (Some(0.025), "2.5%"), (Some(2.0), "100%")] {
                let vary = card(json!({"kind":"mutate","seed":42,"amount":amount}));
                assert!(vary.contains(expected) && vary.contains("42"), "{vary}");
                assert!(!vary.contains(Key::AgentSfxReplace.get(lang)));
            }
        }
    }

    #[test]
    fn online_audio_approval_shows_destination_and_missing_provenance() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let lang = auris_i18n::Language::Japanese;
        let card = |op| {
            edit_details(
                &session,
                &json!({"action":"audio_assets","operation":op}),
                lang,
            )
            .unwrap()
        };
        let url = "https://example.invalid/sound.wav?item=3";
        for kind in ["inspect_page", "preview_url"] {
            assert!(card(json!({"kind":kind,"url":url})).contains(url));
        }
        let search = card(json!({"kind":"search_online","query":"rain","offset":10}));
        assert!(search.contains("rain") && search.contains("11") && search.contains("5"));
        let mut op = json!({"kind":"import_url","url":url,"name":"Rain","at_tick":960});
        let unverified = card(op.clone());
        assert!(unverified.contains(Key::AgentAudioNoLicense.get(lang)));
        assert!(unverified.contains(Key::AgentAudioNoHash.get(lang)));
        op["expected_sha256"] = json!("a".repeat(64));
        op["license"] = json!("CC0");
        op["attribution"] = json!("Author");
        let verified = card(op);
        for value in [url, "Rain", "960", "CC0", "Author", "SHA-256"] {
            assert!(verified.contains(value));
        }
    }

    #[test]
    fn audio_search_card_shows_the_folder_query_and_scope() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let command = json!({"action":"audio_assets","operation":{"kind":"search","root":"Drums","recursive":true,"query":"kick"}});
        let text = edit_details(&session, &command, auris_i18n::Language::English).unwrap();
        assert_eq!(text, "Drums · Include subfolders · “kick”");
    }

    #[test]
    fn source_cards_show_ranges_destinations_and_replacement_scope() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card = |cmd| edit_details(&session, &cmd, auris_i18n::Language::Japanese).unwrap();
        let ja = auris_i18n::Language::Japanese;
        let (_, range) = super::score_tool_row(
            "edit_project.preview",
            r#"{"command":{"action":"preview","range":{"start_bar":3,"bars":2}}}"#,
            ja,
        )
        .unwrap();
        assert_eq!(range, "3–4小節");
        assert!(
            super::score_tool_row(
                "edit_project.source_material",
                r#"{"action":"source_material","operation":{"kind":"unknown"}}"#,
                ja
            )
            .is_none()
        );
        let preview = |bars| card(json!({"action":"preview","range":{"start_bar":3,"bars":bars}}));
        assert!(preview(1).contains("3小節"));
        assert!(preview(4).contains("3–6小節"));
        let source = |op| card(json!({"action":"source_material","operation":op}));
        let place = source(
            json!({"kind":"place","source":2,"section":"Verse","instance":3,"at_bar":7,"tracks":[12,15],"into":[{"track":12,"into":8}],"keep":["timing","lyrics"],"transpose":-2,"expected_revision":"secret"}),
        );
        for part in [
            "\"Verse\" #3",
            "7小節",
            "#12 → #8",
            "#15",
            "-2",
            "録音",
            "歌詞",
            "テンポ",
        ] {
            assert!(place.contains(part), "{place}");
        }
        assert!(!place.contains("secret"));
        let fit = source(
            json!({"kind":"fit","source":1,"start_bar":2,"bars":3,"under_section":"Chorus"}),
        );
        assert!(fit.contains("2–4小節") && fit.contains("\"Chorus\" #1") && fit.contains("現在"));
        let restore = source(
            json!({"kind":"restore","source":1,"clips":[{"clip":3},{"clip":4,"into":9}],"expected_revision":"secret"}),
        );
        assert!(restore.contains("#3 → #3") && restore.contains("#4 → #9"));
    }

    #[test]
    fn batch_cards_show_every_target_and_keep_readings_separate() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card = |cmd| edit_details(&session, &cmd, auris_i18n::Language::English).unwrap();
        let searches = card(
            json!({"action":"search_instruments_batch","refresh":true,"requests":[{"name":"bass","limit":4},{"name":"piano","source":"builtin"}]}),
        );
        assert_eq!(searches.lines().count(), 2);
        assert!(searches.lines().next().unwrap().contains("bass"));
        assert!(searches.lines().last().unwrap().contains("builtin"));
        assert_eq!(
            searches
                .matches(Key::TimbreMapRescan.get(auris_i18n::Language::English))
                .count(),
            1
        );
        let balance = card(
            json!({"action":"mix_balance","section":"Chorus","instance":2,"compare_section":"Verse","foreground_tracks":[9]}),
        );
        for text in ["Chorus", "#2", "Verse", "#9"] {
            assert!(balance.contains(text), "{balance}");
        }
        let lyrics = card(
            json!({"action":"write_lyrics_batch","writes":[{"clip":3,"text":"Moon","reading":"moon"},{"clip":7,"text":"Sun","reading":"sun"}]}),
        );
        for word in ["#3", "#7", "Moon", "moon", "Sun", "sun"] {
            assert!(lyrics.contains(word), "{lyrics}");
        }
        let setup = card(
            json!({"action":"setup_tracks","tracks":[{"name":"Lead","kind":"instrument","sound_id":"tone","drum_assignments":[]},{"name":"Choir","kind":"singer","clips":[{"name":"Verse","start_bar":3,"bars":4}]}]}),
        );
        assert!(!setup.contains("[]"));
        let harmony = card(
            json!({"action":"set_harmony","sections":[{"start_bar":1,"bars":4,"section":"Verse","key":"C major","clear_chords":true}]}),
        );
        for word in ["Verse", "C major", "Clear", "Chords"] {
            assert!(harmony.contains(word), "{harmony}");
        }
        for word in ["Lead", "tone", "Choir", "Verse", "3", "4"] {
            assert!(setup.contains(word), "{setup}");
        }
    }

    #[test]
    fn audio_processing_card_names_the_clip_and_only_requested_changes() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let command = json!({"action":"audio_assets","operation":{"kind":"process","clip":12,"expected_revision":"hidden","start_seconds":0.25,"reverse":true,"normalize_peak_db":-3.5,"keep_length":false}});
        let text = edit_details(&session, &command, auris_i18n::Language::English).unwrap();
        for label in [
            "#12",
            "Crop start",
            "0.25",
            "Reverse",
            "Normalize peak",
            "-3.5",
        ] {
            assert!(text.contains(label), "{text}");
        }
        assert!(!text.contains("hidden") && !text.contains("Keep Duration"));
    }

    #[test]
    fn sound_measurement_cards_show_both_sources_and_tentative_controls() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card = |operation| {
            edit_details(
                &session,
                &json!({"action":"sound_design","operation":operation}),
                auris_i18n::Language::English,
            )
            .unwrap()
        };
        let clip = json!({"kind":"clip","clip":9,"start_seconds":0.5,"end_seconds":2});
        let file = json!({"kind":"file","path":"samples/reference.wav"});
        let compare = card(json!({"kind":"analyze","source":clip,"compare_to":file,"profile":{}}));
        assert!(
            compare.contains("#9")
                && compare.contains("0.5–2 s")
                && compare.contains("samples/reference.wav")
        );
        let join = card(
            json!({"kind":"inspect_join","outgoing":{"source":file,"at_seconds":0.7},"incoming":{"source":clip},"search_ms":8}),
        );
        assert!(join.contains("+0.7 s") && join.contains("#9") && join.contains("±8 ms"));
        let note = card(
            json!({"kind":"preview_instrument","track":5,"pitch":60,"edits":[{"param":"cutoff","value":300}]}),
        );
        assert!(note.contains("#5") && note.contains("C4") && note.contains(r#""cutoff" → 300"#));
    }

    #[test]
    fn plugin_approval_distinguishes_read_and_replace_without_printing_patch_contents() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let id = session.add_default_instrument_track("Keys").unwrap();
        let card = |operation| {
            let cmd = json!({"action":"plugin_state","track":id.0,"operation":operation});
            let op = Operation::parse("edit_project", &json!({"command":cmd})).unwrap();
            let text = edit_details(&session, &cmd, auris_i18n::Language::English).unwrap();
            assert!(text.contains("Keys"));
            (approval_summary(&op, &cmd), text)
        };
        assert!(matches!(
            card(json!({"kind":"read"})).0,
            Some(Key::AgentPluginStateRead)
        ));
        for (encoding, state, size) in
            [("utf8", "private patch", "13 B"), ("base64", "AAEC", "3 B")]
        {
            let (key, text) = card(
                json!({"kind":"write","expected_revision":"abc","encoding":encoding,"state":state}),
            );
            assert!(matches!(key, Some(Key::AgentPluginStateWrite)));
            assert!(text.contains(size) && text.contains(encoding) && !text.contains(state));
        }
    }

    #[test]
    fn sample_cards_identify_each_zone_and_warn_on_removal() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();

        let id = session
            .add_instrument_track("Sampler", "auris.synth.chiptune")
            .unwrap();
        let cmd = json!({"action":"edit_sample_map","track":id.0,"edits":[{"zone":0,"root_note":60,"low_key":36,"high_key":72,"low_velocity":0.25,"high_velocity":0.9,"tune":0.5,"gain_db":-4,"one_shot":false,"choke_group":3},{"zone":1,"auto_keys":true,"detect_pitch":true}],"remove":[2]});
        let card = edit_details(&session, &cmd, auris_i18n::Language::English).unwrap();
        for text in [
            "Sampler",
            "#0",
            "C4 (60)",
            "C2 (36)",
            "C5 (72)",
            "0.25",
            "0.9",
            "+0.5 st",
            "-4 dB",
            "☐",
            "Choke 3",
            "#1",
            "Detect pitch",
            "#2",
        ] {
            assert!(card.contains(text), "{card}");
        }
        let op = Operation::parse("edit_project", &json!({"command":cmd})).unwrap();
        assert!(matches!(
            approval_summary(&op, &cmd),
            Some(Key::AgentApprovalReplaces)
        ));
    }

    #[test]
    fn checkpoint_cards_distinguish_comparison_from_restoration() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card = |op| {
            edit_details(
                &session,
                &json!({"action":"checkpoints","operation":op}),
                auris_i18n::Language::English,
            )
            .unwrap()
        };
        assert!(card(json!({"kind":"list","offset":20})).contains("#21"));
        assert!(card(json!({"kind":"create","name":"Verse"})).contains("Verse"));
        assert!(card(json!({"kind":"compare","from":"Verse"})).contains("Verse → Current song"));
        assert!(card(json!({"kind":"compare","from":"Verse","to":"#2"})).contains("Verse → #2"));
        let restore = card(json!({"kind":"restore","version":"#2"}));
        assert!(restore.contains("#2") && restore.contains("Undo"));
    }

    #[test]
    fn history_and_cue_cards_show_the_target_before_approval() {
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let id = session
            .add_instrument_track("Fanfare", "auris.synth.chiptune")
            .unwrap();
        let card = |cmd| edit_details(&session, &cmd, auris_i18n::Language::English).unwrap();
        let cue = card(
            json!({"action":"compose_cue","cue":{"kind":"victory","lead":id.0,"bars":4,"at_bar":7,"seed":91}}),
        );
        for text in ["victory", "Fanfare", "4 bars", "bar 7", "91"] {
            assert!(cue.contains(text), "{cue}");
        }
        let undo = card(
            json!({"action":"history","operation":{"kind":"undo","group":3,"expected_revision":19}}),
        );
        assert!(undo.contains("Undo") && undo.contains("#3") && undo.contains("r19"));
    }

    #[test]
    fn edit_cards_show_each_parameter_performance_scope_and_loop_end() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let card =
            |command| edit_details(&session, &command, auris_i18n::Language::English).unwrap();
        let batch = card(
            json!({"action":"set_instrument_params","edits":[{"track":20,"param":"level","value":0},{"track":21,"param":"cutoff","value":300}]}),
        );
        assert!(batch.contains("#20 · level → 0") && batch.contains("#21 · cutoff → 300"));
        let scope = card(json!({"action":"inspect_performance","clip":7,"drum_voice":"kick"}));
        assert!(scope.contains("#7 · kick"));
        let patch = card(
            json!({"action":"set_performance","clip":7,"drum_voice":"kick","settings":{"humanize":0,"reset":[]}}),
        );
        assert_eq!(patch, format!("{scope}: humanize=0"));
        assert_eq!(
            card(json!({"action":"set_loop","start_bar":3,"bars":4})),
            history_ui::bars(
                auris_session::diff::Bars { first: 3, last: 6 },
                auris_i18n::Language::English
            )
        );
    }

    #[test]
    fn caption_cards_show_fractional_beats_and_inclusive_clear_range() {
        let session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let t = |key: Key| key.get(auris_i18n::Language::English);
        let card = |operation| {
            vocal_details(
                &session,
                &json!({"action":"edit_lyrics","operation":operation}),
                t,
            )
            .unwrap()
        };
        let lines = card(
            json!({"kind":"write","lines":[{"start_bar":2,"start_beat":2.5,"end_bar":4,"text":"Verse"}]}),
        );
        assert!(lines.contains("2:2.5") && lines.contains("4:1") && lines.contains("Verse"));
        assert!(card(json!({"kind":"clear","start_bar":3,"bars":4})).contains("3–6"));
        assert!(card(json!({"kind":"from_vocals"})).contains(t(Key::AgentLeadSinger)));
    }

    #[test]
    fn lyric_repair_cards_distinguish_preview_from_apply_and_keep_candidate_order() {
        use auris_session::{
            SessionOptions,
            prelude::{Note, Session, Ticks},
        };
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let clip = session
            .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::from_beats(4.))
            .unwrap();
        for (index, word) in ["a", "b"].into_iter().enumerate() {
            let mut note = Note::new(60, Ticks(index as i64 * 480), Ticks(240));
            note.lyric = word.to_owned();
            session.add_note(clip, note).unwrap();
        }
        let before = session.project().clone();
        let t = |key: Key| key.get(auris_i18n::Language::Japanese);
        let target = json!({"clip":clip.0,"notes":[1,0]});
        let reference = json!({"clip":clip.0,"notes":[0]});
        let mut command = json!({"action":"repair_lyrics","expected_revision":"r1","target":target,"reference":reference,"required_keywords":["moon"],"candidates":[{"text":"first","reading":"kana"},{"text":"second"}]});
        for key in [Key::AgentRepairPreview, Key::AgentRepairApply] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(approval_summary(&op, &command), Some(key));
            let text = vocal_details(&session, &command, t).unwrap();
            assert!(text.contains("ab") && text.contains("#0, #1") && text.contains("moon"));
            assert!(
                text.contains("kana")
                    && text.contains("1. \"first\"")
                    && text.contains("2. \"second\"")
            );
            command["apply"] = json!(true);
        }
        let diagnose = json!({"action":"diagnose_song","comparisons":[{"reference":reference,"target":target}]});
        let text = vocal_details(&session, &diagnose, t).unwrap();
        assert!(
            text.contains(t(Key::AgentPhraseReference)) && text.contains(t(Key::AgentPhraseTarget))
        );
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn vocal_approval_shows_every_change_and_keeps_reading_separate() {
        use auris_session::{
            SessionOptions,
            prelude::{Session, Ticks},
        };
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let clip = session
            .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        let before = session.revision();
        let t = |key: Key| key.get(auris_i18n::Language::Japanese);
        let summary = vocal_details(
            &session,
            &json!({"action":"edit_vocal_notes","clip":clip.0,"edits":[
                {"kind":"lyric","index":1,"text":"a\nb"},
                {"kind":"pin","index":3,"phoneme":0,"seconds":0.125},
                {"kind":"clear_ornament","index":4,"ornament":"fall"}
            ]}),
            t,
        )
        .unwrap();
        assert!(summary.contains("Lead") && summary.contains("Verse"));
        assert_eq!(summary.lines().count(), 4);
        assert!(summary.contains("125.0 ms") && summary.contains(t(Key::MenuRemoveFall)));
        let words = vocal_details(
            &session,
            &json!({"action":"write_lyrics","clip":clip.0,"from":3,"text":"Moon","reading":"moon"}),
            t,
        )
        .unwrap();
        assert!(words.contains("#3") && words.contains("Moon") && words.contains("moon"));
        assert_eq!(session.revision(), before);
    }

    #[test]
    fn vocal_cards_follow_the_saved_speaker_and_requested_seed_without_rendering() {
        use auris_session::{SessionOptions, prelude::Session};
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let lang = auris_i18n::Language::Japanese;
        let t = |key: Key| key.get(lang);
        let sing = json!({"action":"sing","track":track.0});
        let absent = vocal_details(&session, &sing, t).unwrap();
        assert!(absent.contains(t(Key::SingerNoVoice)) && absent.ends_with("· 0"));
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lead.voicevox.json");
        std::fs::write(&path,json!({"format_version":1,"name":"Solo","url":"http://127.0.0.1:1",
            "styles":[{"name":"Soft","query_style_id":6000,"decode_style_id":3001},{"name":"Strong","query_style_id":6001,"decode_style_id":3002}]}).to_string()).unwrap();
        session.set_singer_voice(track, Some(&path)).unwrap();
        session.set_singer_speaker(track, Some("Soft")).unwrap();
        let revision = session.revision();
        let choose =
            json!({"action":"set_singer_voice","track":track.0,"voice":path,"speaker":"Strong"});
        let page = vocal_details(
            &session,
            &json!({"action":"list_voices","offset":16,"speaker_offset":8}),
            t,
        )
        .unwrap();
        assert!(page.contains("17-32") && page.ends_with("9-16"));
        let requested = vocal_details(&session, &choose, t).unwrap();
        assert!(requested.contains("lead.voicevox.json") && requested.contains("Strong"));
        let active = vocal_details(
            &session,
            &json!({"action":"sing","track":track.0,"seed":17}),
            t,
        )
        .unwrap();
        assert!(active.contains(t(Key::VoiceBackendVoicevox)));
        assert!(active.contains(t(Key::SingerTakeAbsent)));
        assert!(requested.contains(t(Key::SingerTakeAbsent)));
        for card in [&requested, &active] {
            assert!(card.contains(t(Key::AgentApprovalVoicevoxAccess)));
            assert!(!card.contains("127.0.0.1") && !card.contains("http://"));
        }
        let (before, after) = requested
            .split_once(t(Key::AgentApprovalRequestedVoice))
            .unwrap();
        assert!(before.contains(t(Key::AgentApprovalCurrentVoice)) && before.contains("Soft"));
        assert!(after.contains("Strong"));
        let local = json!({"action":"set_singer_voice","track":track.0,"voice":folder.path().join("dsconfig.yaml")});
        let switch = vocal_details(&session, &local, t).unwrap();
        assert!(switch.contains(t(Key::SingerDefaultSpeaker)));
        assert!(!switch.contains(t(Key::AgentApprovalVoicevoxAccess)));
        assert!(!absent.contains(t(Key::AgentApprovalVoicevoxAccess)));
        assert!(active.contains("Lead") && active.contains("Soft") && active.ends_with("· 17"));
        assert_eq!(session.revision(), revision);
        for (command, key) in [
            (sing, Key::AgentApprovalSing),
            (choose, Key::AgentApprovalSetVoice),
            (
                json!({"action":"list_voices"}),
                Key::AgentApprovalListVoices,
            ),
        ] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(approval_summary(&op, &command), Some(key));
        }
    }

    #[test]
    fn inspection_cards_identify_the_requested_data() {
        for (command, key) in [
            (json!({"action":"inspect"}), Key::AgentApprovalReadProject),
            (
                json!({"action":"read_notes","clips":[{"clip":4}]}),
                Key::AgentApprovalReadNotes,
            ),
            (
                json!({"action":"inspect_instrument","track":2}),
                Key::AgentApprovalReadPatch,
            ),
            (
                json!({"action":"set_instrument","track":2,"sound_id":"auris.synth.sfx"}),
                Key::AgentApprovalInstrumentChange,
            ),
        ] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(approval_summary(&op, &command), Some(key));
        }
    }

    #[test]
    fn recipe_override_calls_out_hand_edits_on_both_platforms() {
        let command = json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"regenerate","take":{"kind":"next"},"replace_hand_edits":true}});
        let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
        assert_eq!(
            approval_summary(&op, &command),
            Some(Key::AgentApprovalHandEdits)
        );
    }

    #[test]
    fn generated_music_warns_before_rewriting_existing_notes() {
        for command in [
            json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"patch","settings":{"density":0.5}}}),
            json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"regenerate","take":{"kind":"next"}}}),
            json!({"action":"set_drum_assignment","track":3,"role":"kick","note":35,"remap_clips":true}),
            json!({"action":"set_drum_assignment","track":3,"role":"kick","remove":true}),
        ] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(
                approval_summary(&op, &command),
                Some(Key::AgentApprovalReplaces)
            );
        }
    }

    #[test]
    fn audio_copy_does_not_warn_about_replacing_song_data() {
        let args = json!({"attachment":"audio:test"});
        let mut op = Operation::parse("export_audio_attachment", &args).unwrap();
        assert_eq!(approval_summary(&op, &args), None);
        op.mutating = true;
        op.confirm = true;
        assert_eq!(approval_summary(&op, &args), None);
    }

    #[test]
    fn automation_warning_distinguishes_a_merge_from_a_replacement() {
        for (edit, expected) in [
            (json!({"kind":"read"}), None),
            (
                json!({"kind":"set","points":[{"at_tick":0,"value":-6}]}),
                Some(Key::AgentApprovalEdits),
            ),
            (
                json!({"kind":"set","replace":true,"points":[{"at_tick":0,"value":-6}]}),
                Some(Key::AgentApprovalReplaces),
            ),
            (json!({"kind":"clear"}), Some(Key::AgentApprovalReplaces)),
        ] {
            let args = json!({"command":{"action":"automation","operation":edit,"target":{"kind":"master_gain"}}});
            let op = Operation::parse("edit_project", &args).unwrap();
            assert_eq!(approval_summary(&op, &args["command"]), expected);
        }
    }
}
