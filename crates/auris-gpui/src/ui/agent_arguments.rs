//! Condensed values for the live approval card. Never change the approved command.
use auris_i18n::{Key, Language};
use serde_json::Value;

/// Keep permission identifiers intact so similarly named actions remain distinguishable.
pub(crate) fn permission_label(operation: &str, language: Language) -> String {
    let key = match operation {
        "*" => Key::AgentPermissionAll,
        "edit_project.*" => Key::AgentPermissionProjectAll,
        "production_record" => Key::AgentPermissionProductionRecord,
        "edit_project.suggest_harmony" => Key::AgentPermissionProjectSuggestHarmony,
        "edit_project.accompaniment" => Key::AgentPermissionProjectAccompaniment,
        "edit_project.analyze_lyrics" => Key::AgentPermissionProjectAnalyzeLyrics,
        "edit_project.diagnose_song" => Key::AgentPermissionProjectDiagnoseSong,
        "edit_project.repair_lyrics" => Key::AgentPermissionProjectRepairLyrics,
        "edit_project.source_material" => Key::AgentPermissionProjectSourceMaterial,
        "edit_project.report_status" => Key::AgentPermissionProjectReportStatus,
        "edit_project.melody_shape" => Key::AgentPermissionProjectMelodyShape,
        "edit_project.lyric_accent" => Key::AgentPermissionProjectLyricAccent,
        "edit_project.lyric_rhythm" => Key::AgentPermissionProjectLyricRhythm,
        "edit_project.arrangement_shape" => Key::AgentPermissionProjectArrangementShape,
        "edit_project.edit_harmony" => Key::AgentPermissionProjectEditHarmony,
        "edit_project.list_voices" => Key::AgentPermissionProjectListVoices,
        "edit_project.measure_voice_range" => Key::AgentPermissionProjectMeasureVoiceRange,
        "edit_project.search_voices" => Key::AgentPermissionProjectSearchVoices,
        "edit_project.inspect_singer" => Key::AgentPermissionProjectInspectSinger,
        "edit_project.set_singer_voice" => Key::AgentPermissionProjectSetSingerVoice,
        "edit_project.write_lyrics" => Key::AgentPermissionProjectWriteLyrics,
        "edit_project.edit_lyrics" => Key::AgentPermissionProjectEditLyrics,
        "edit_project.edit_comments" => Key::AgentPermissionProjectEditComments,
        "edit_project.sing" => Key::AgentPermissionProjectSing,
        "read_report" => Key::AgentPermissionReadReport,
        "edit_project.import_transcription" => Key::AgentPermissionProjectImportTranscription,
        "export_audio_attachment" => Key::AgentPermissionExportAudioAttachment,
        "edit_project.mixer_graph.read" => Key::AgentPermissionProjectMixerGraphRead,
        "edit_project.mixer_graph.set_outputs" => Key::AgentPermissionProjectMixerGraphSetOutputs,
        "edit_project.mixer_graph.add_output" => Key::AgentPermissionProjectMixerGraphAddOutput,
        "edit_project.mixer_graph.set_sidechain" => {
            Key::AgentPermissionProjectMixerGraphSetSidechain
        }
        "edit_project.mixer_graph.connect" => Key::AgentPermissionProjectMixerGraphConnect,
        "edit_project.mixer_graph.disconnect" => Key::AgentPermissionProjectMixerGraphDisconnect,
        "edit_project.mixer_graph.add_effect" => Key::AgentPermissionProjectMixerGraphAddEffect,
        "edit_project.mixer_graph.remove_effect" => {
            Key::AgentPermissionProjectMixerGraphRemoveEffect
        }
        "edit_project.mixer_graph.move_effect" => Key::AgentPermissionProjectMixerGraphMoveEffect,
        "edit_project.mixer_graph.enable_effect" => {
            Key::AgentPermissionProjectMixerGraphEnableEffect
        }
        "edit_project.mixer_graph.set_output" => Key::AgentPermissionProjectMixerGraphSetOutput,
        "edit_project.mixer_graph.parameters" => Key::AgentPermissionProjectMixerGraphParameters,
        "edit_project.mixer_graph.set_parameter" => {
            Key::AgentPermissionProjectMixerGraphSetParameter
        }
        "edit_project.mixer_graph.set_parameters" => {
            Key::AgentPermissionProjectMixerGraphSetParameters
        }
        "edit_project.mixer_graph.set_strip" => Key::AgentPermissionProjectMixerGraphSetStrip,
        "edit_project.mixer_graph.batch" => Key::AgentPermissionProjectMixerGraphBatch,
        "edit_project.inspect" => Key::AgentPermissionProjectInspect,
        "edit_project.inspect_audio" => Key::AgentPermissionProjectInspectAudio,
        "edit_project.mix_balance" => Key::AgentPermissionProjectMixBalance,
        "edit_project.modulation_spectrum" => Key::AgentPermissionProjectModulationSpectrum,
        "edit_project.lint_project" => Key::AgentPermissionProjectLintProject,
        "edit_project.apply_lint_fixes" => Key::AgentPermissionProjectApplyLintFixes,
        "edit_project.ignore_lint" => Key::AgentPermissionProjectIgnoreLint,
        "edit_project.listen" => Key::AgentPermissionProjectListen,
        "edit_project.checkpoints" => Key::AgentPermissionProjectCheckpoints,
        "edit_project.import_audio" => Key::AgentPermissionProjectImportAudio,
        "edit_project.load_sample" => Key::AgentPermissionProjectLoadSample,
        "edit_project.edit_sample_map" => Key::AgentPermissionProjectEditSampleMap,
        "edit_project.audio_assets" => Key::AgentPermissionProjectAudioAssets,
        "edit_project.sound_design" => Key::AgentPermissionProjectSoundDesign,
        "edit_project.import_midi" => Key::AgentPermissionProjectImportMidi,
        "edit_project.render" => Key::AgentPermissionProjectRender,
        "edit_project.execution_trace" => Key::AgentPermissionProjectExecutionTrace,
        "edit_project.preview" => Key::AgentPermissionProjectPreview,
        "edit_project.export_midi" => Key::AgentPermissionProjectExportMidi,
        "edit_project.export_timeline" => Key::AgentPermissionProjectExportTimeline,
        "edit_project.verify_render" => Key::AgentPermissionProjectVerifyRender,
        "edit_project.workspace" => Key::AgentPermissionProjectWorkspace,
        "edit_project.read_notes" => Key::AgentPermissionProjectReadNotes,
        "edit_project.history" => Key::AgentPermissionProjectHistory,
        "edit_project.edit_notes" => Key::AgentPermissionProjectEditNotes,
        "edit_project.automation" => Key::AgentPermissionProjectAutomation,
        "edit_project.edit_recipe" => Key::AgentPermissionProjectEditRecipe,
        "edit_project.set_drum_assignment" => Key::AgentPermissionProjectSetDrumAssignment,
        "edit_project.edit_vocal_notes" => Key::AgentPermissionProjectEditVocalNotes,
        "edit_project.edit_clip" => Key::AgentPermissionProjectEditClip,
        "edit_project.edit_clip_curve" => Key::AgentPermissionProjectEditClipCurve,
        "edit_project.edit_dynamics" => Key::AgentPermissionProjectEditDynamics,
        "edit_project.edit_glissando" => Key::AgentPermissionProjectEditGlissando,
        "edit_project.edit_timeline" => Key::AgentPermissionProjectEditTimeline,
        "edit_project.add_track" => Key::AgentPermissionProjectAddTrack,
        "edit_project.rename_track" => Key::AgentPermissionProjectRenameTrack,
        "edit_project.remove_track" => Key::AgentPermissionProjectRemoveTrack,
        "edit_project.layer" => Key::AgentPermissionProjectLayer,
        "edit_project.set_instrument" => Key::AgentPermissionProjectSetInstrument,
        "edit_project.inspect_instrument" => Key::AgentPermissionProjectInspectInstrument,
        "edit_project.set_instrument_params" => Key::AgentPermissionProjectSetInstrumentParams,
        "edit_project.plugin_state" => Key::AgentPermissionProjectPluginState,
        "edit_project.design_sfx" => Key::AgentPermissionProjectDesignSfx,
        "edit_project.normalize_mix" => Key::AgentPermissionProjectNormalizeMix,
        "edit_project.compose_cue" => Key::AgentPermissionProjectComposeCue,
        "edit_project.add_clip" => Key::AgentPermissionProjectAddClip,
        "edit_project.generate_phrase" => Key::AgentPermissionProjectGeneratePhrase,
        "edit_project.setup_tracks" => Key::AgentPermissionProjectSetupTracks,
        "edit_project.set_harmony" => Key::AgentPermissionProjectSetHarmony,
        "edit_project.generate_phrases" => Key::AgentPermissionProjectGeneratePhrases,
        "edit_project.edit_clips" => Key::AgentPermissionProjectEditClips,
        "edit_project.write_lyrics_batch" => Key::AgentPermissionProjectWriteLyricsBatch,
        "edit_project.search_instruments_batch" => {
            Key::AgentPermissionProjectSearchInstrumentsBatch
        }
        "edit_project.inspect_performance" => Key::AgentPermissionProjectInspectPerformance,
        "edit_project.suggest_issue_report" => Key::AgentPermissionProjectSuggestIssueReport,
        "edit_project.offer_choices" => Key::AgentPermissionProjectOfferChoices,
        "edit_project.set_performance" => Key::AgentPermissionProjectSetPerformance,
        "edit_project.set_loop" => Key::AgentPermissionProjectSetLoop,
        "edit_project.search_drums" => Key::AgentPermissionProjectSearchDrums,
        "search_instruments" => Key::AgentPermissionSearchInstruments,
        "instrument_diagnostics" => Key::AgentPermissionInstrumentDiagnostics,
        "list_progressions" => Key::AgentPermissionListProgressions,
        "search_documentation" => Key::AgentPermissionSearchDocumentation,
        "tool_help" => Key::AgentPermissionToolHelp,
        "discover_tools" => Key::AgentPermissionDiscoverTools,
        "capabilities" => Key::AgentPermissionCapabilities,
        "search_internet" => Key::AgentPermissionSearchInternet,
        "read_web_page" => Key::AgentPermissionReadWebPage,
        "cli_command" => Key::AgentPermissionCliCommand,
        "script_tools" => Key::AgentPermissionScriptTools,
        "cli_file_change" => Key::AgentPermissionCliFileChange,
        "cli_file_read" => Key::AgentPermissionCliFileRead,
        "external_mcp" => Key::AgentPermissionExternalMcp,
        _ => return operation.to_owned(),
    };
    format!("{} ({operation})", key.get(language))
}

#[test]
fn permission_names_cover_the_policy_catalog() {
    for operation in ["*", "edit_project.*"]
        .into_iter()
        .chain(auris_session::agent_policy::OPERATIONS.iter().copied())
    {
        let en = permission_label(operation, Language::English);
        let ja = permission_label(operation, Language::Japanese);
        assert_ne!(en, ja, "{operation}");
        assert!(ja.ends_with(&format!("({operation})")));
    }
    assert_eq!(
        permission_label("edit_project.future", Language::Japanese),
        "edit_project.future"
    );
    assert_eq!(
        permission_label("edit_project.read_notes", Language::Japanese),
        "ノートを読み取る (edit_project.read_notes)"
    );
}

/// Describe the same edit on desktop and mobile without exposing revision tokens.
pub(super) fn details(command: &Value, language: Language) -> Option<String> {
    let t = |key: Key| key.get(language);
    let op = &command["operation"];
    let clip = || command["clip"].as_u64();
    Some(match command["action"].as_str()? {
        "automation" => format!(
            "{} · {} · {}",
            t(Key::HistoryAutomation),
            arrangement(&command["target"])?,
            arrangement(op)?
        ),
        "edit_timeline" => format!("{} · {}", t(Key::MobileTiming), arrangement(op)?),
        "edit_clip" => format!(
            "{} · #{} · {}",
            t(Key::MenuArrangement),
            clip()?,
            arrangement(op)?
        ),
        "edit_clip_curve" => format!(
            "{} · #{} · {} · {}",
            t(Key::MobileLanes),
            clip()?,
            arrangement(&command["curve"])?,
            arrangement(op)?
        ),
        "edit_glissando" => format!(
            "{} · #{} · {}",
            t(Key::MenuGlissando),
            clip()?,
            arrangement(op)?
        ),
        "mixer_graph" => format!("{} · {}", t(Key::Mixer), mixer(op)?),
        "edit_recipe" => {
            let clips = command["clips"]
                .as_array()?
                .iter()
                .map(Value::as_u64)
                .collect::<Option<Vec<_>>>()?;
            let voice = command["drum_voice"]
                .as_str()
                .map_or_else(String::new, |v| format!("{v:?} · "));
            format!(
                "{} · {clips:?} · {voice}{}",
                t(Key::InspectorClip),
                arrangement(op)?
            )
        }
        "suggest_harmony" => {
            let request = &command["request"];
            let span = approval_bars(
                request["start_bar"].as_u64()?,
                request["bars"].as_u64()?,
                language,
            )?;
            let clips = request["melody_clips"].as_array()?;
            if !(1..=8).contains(&clips.len()) {
                return None;
            }
            let ids = clips
                .iter()
                .map(|id| Some(format!("#{}", id.as_u64()?)))
                .collect::<Option<Vec<_>>>()?;
            t(Key::AgentSuggestHarmony)
                .replace("{range}", &span)
                .replace("{count}", &ids.len().to_string())
                .replace("{ids}", &ids.join(", "))
        }
        "accompaniment" => {
            let ids = |field: &str| {
                command[field]
                    .as_array()?
                    .iter()
                    .map(Value::as_u64)
                    .collect::<Option<Vec<_>>>()
            };
            format!(
                "{}\n{} · {:?}\n{} · {:?}\n{}",
                t(Key::MenuAccompany),
                t(Key::AgentProtectedClips),
                ids("protected_clips")?,
                t(Key::AgentForegroundClips),
                ids("foreground_clips")?,
                accompaniment(op)?
            )
        }
        _ => return None,
    })
}

/// Format a one-based inclusive bar range for an approval card.
pub(crate) fn approval_bars(
    first: u64,
    count: u64,
    language: auris_i18n::Language,
) -> Option<String> {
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

/// Spell out every target, including the middle of a long set of backing parts.
fn accompaniment(operation: &Value) -> Option<String> {
    match operation["kind"].as_str()? {
        "generate" => operation["parts"]
            .as_array()?
            .iter()
            .map(|part| {
                Some(format!(
                    "{} → #{} · {} · bar {} (+{}) · seed {}",
                    part["part"].as_str()?,
                    part["track"].as_u64()?,
                    part["name"].as_str()?,
                    part["start_bar"].as_u64()?,
                    part["bars"].as_u64()?,
                    part["seed"].as_u64()?
                ))
            })
            .collect::<Option<Vec<_>>>()
            .map(|parts| parts.join(" / ")),
        "regenerate" => Some(format!(
            "regenerate {}{}",
            operation["clips"],
            if operation["harmony"].is_null() {
                String::new()
            } else {
                format!(" · harmony {}", operation["harmony"])
            }
        )),
        _ => None,
    }
}

fn mixer(operation: &Value) -> Option<String> {
    let fields = operation.as_object()?;
    let mut parts = vec![operation["action"].as_str()?.to_owned()];
    for (key, value) in fields {
        // An empty output list disconnects a strip. A null sidechain source
        // clears the key input. Neither should disappear as an omitted field.
        if key != "action" && (!value.is_null() || key == "source") {
            parts.push(format!("{key}={value}"));
        }
    }
    Some(parts.join(" · "))
}

/// Keep explicit clears visible, and summarize long point lists without
/// changing the complete arguments available in the details view.
fn arrangement(operation: &Value) -> Option<String> {
    let kind = operation["kind"].as_str()?;
    let mut parts = vec![kind.to_owned()];
    for (key, value) in operation.as_object()? {
        if key == "kind" || (value.is_null() && kind != "set_style") {
            continue;
        }
        if let Some(items) = value.as_array()
            && items.len() > 4
        {
            parts.push(format!(
                "{key}[{}]={} … {}",
                items.len(),
                items.first()?,
                items.last()?
            ));
        } else {
            parts.push(format!("{key}={value}"));
        }
    }
    Some(parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmony_suggestion_card_identifies_read_only_sources() {
        use auris_i18n::Language::{English, Japanese};
        let mut cmd = serde_json::json!({"action":"suggest_harmony","request":{"start_bar":3,"bars":4,"melody_clips":[12,7]}});
        for (lang, range, scope) in [
            (Japanese, "3–6小節", "曲は変更しません"),
            (English, "3–6", "No project changes"),
        ] {
            let text = details(&cmd, lang).unwrap();
            for part in [range, scope, "#12, #7"] {
                assert!(text.contains(part), "{text}");
            }
        }
        cmd["request"]["melody_clips"] = serde_json::json!([]);
        assert!(details(&cmd, English).is_none());
    }

    #[test]
    fn one_bar_harmony_card_follows_the_live_command_schema() {
        use auris_session::live_agent::Command;
        let command: Command = serde_json::from_value(serde_json::json!({
            "action": "suggest_harmony",
            "request": {"start_bar": 8, "bars": 1, "melody_clips": [42]}
        }))
        .unwrap();
        assert!(!command.is_mutating());
        let args = serde_json::to_value(command).unwrap();
        for (lang, range, count) in [
            (Language::Japanese, "8小節", "1件"),
            (Language::English, "bar 8", "read: 1"),
        ] {
            let text = details(&args, lang).unwrap();
            assert!(
                text.contains(range) && text.contains(count) && text.contains("#42"),
                "{text}"
            );
            assert!(!text.contains('{'), "{text}");
        }
    }

    #[test]
    fn backing_approval_includes_each_target_and_harmony_change() {
        let parts: Vec<_> = (1..=5)
            .map(|track| {
                serde_json::json!({
                    "part":"bass","track":track,"name":"Low","start_bar":2,"bars":4,"seed":37
                })
            })
            .collect();
        let summary = accompaniment(&serde_json::json!({"kind":"generate","parts":parts})).unwrap();
        for track in 1..=5 {
            assert!(summary.contains(&format!("bass → #{track} · Low · bar 2 (+4) · seed 37")));
        }
        let redo =
            serde_json::json!({"kind":"regenerate","clips":[3,5],"harmony":{"key":"C major"}});
        assert_eq!(
            accompaniment(&redo).unwrap(),
            r#"regenerate [3,5] · harmony {"key":"C major"}"#
        );
    }
    use serde_json::json;

    #[test]
    fn edit_cards_keep_targets_and_clears_in_both_languages() {
        for lang in [Language::English, Language::Japanese] {
            let card = |command: Value| details(&command, lang).unwrap();
            let curve = card(
                json!({"action":"edit_clip_curve","clip":37,"curve":{"kind":"controller","cc":64},"operation":{"kind":"replace","points":[]},"expected_revision":"private"}),
            );
            assert!(
                curve.contains("#37")
                    && curve.contains("cc=64")
                    && curve.contains("points=[]")
                    && !curve.contains("private")
            );
            let backing = card(
                json!({"action":"accompaniment","protected_clips":[2,3],"foreground_clips":[3],"operation":{"kind":"regenerate","clips":[9]}}),
            );
            assert!(
                backing.contains(Key::AgentProtectedClips.get(lang)) && backing.contains("[2, 3]")
            );
            assert!(
                backing.contains(Key::AgentForegroundClips.get(lang)) && backing.contains("[3]")
            );
            let recipe = card(
                json!({"action":"edit_recipe","clips":[3,5],"drum_voice":"Kick","operation":{"kind":"regenerate"}}),
            );
            assert!(recipe.contains("[3, 5]") && recipe.contains("Kick"));
        }
    }

    #[test]
    fn arrangement_approval_preserves_clears_and_bounds_long_paths() {
        let style = arrangement(&json!({"kind":"set_style","genre":null,"usage":null})).unwrap();
        assert!(style.contains("genre=null") && style.contains("usage=null"));
        let replace = arrangement(&json!({"kind":"replace","points":[]})).unwrap();
        assert!(replace.contains("points=[]"));
        let path = json!({"kind":"write","path":[1,2,3,4,5],"velocity":null});
        assert_eq!(arrangement(&path).unwrap(), "write · path[5]=1 … 5");
        assert_eq!(path["path"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn destructive_mixer_arguments_are_visible() {
        let clear =
            mixer(&json!({"action":"set_sidechain","effect":"effect:3","source":null})).unwrap();
        assert!(clear.contains("source=null"));
        let disconnect =
            mixer(&json!({"action":"set_outputs","source":"track:1","targets":[]})).unwrap();
        assert!(disconnect.contains("targets=[]"));
        let strip = mixer(&json!({"action":"set_strip","mute":false,"pan":null})).unwrap();
        assert_eq!(strip, "set_strip · mute=false");
    }
}
