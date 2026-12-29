//! Saved execution of the canonical session contracts; no legacy argument translation.

use crate::{ToolDefinition, live_agent};

#[cfg(test)]
const REMOVED_TOOLS: &[&str] = &[
    "add_note",
    "add_notes",
    "remove_notes",
    "replace_notes",
    "replace_notes_batch",
    "mixer",
    "effects",
    "set_effect",
    "routing",
    "set_level",
    "set_track_state",
    "set_instrument_param",
    "add_part",
    "describe",
    "notes",
    "similar_instruments",
    "list_instruments",
    "regenerate_clips",
    "set_tempo",
    "create_piano_cover",
    "transcribe_mixture",
];

pub(crate) fn definitions() -> Vec<ToolDefinition> {
    live_agent::definitions()
        .into_iter()
        .filter(|tool| {
            !matches!(
                tool.name.as_str(),
                "history"
                    | "execution_trace"
                    | "production_record"
                    | "capabilities"
                    | "discover_tools"
                    | "tool_help"
                    | "search_documentation"
                    | "export_audio_attachment"
                    | "read_report"
                    | crate::script_tools::NAME
                    // Saved projects have their own setup_tracks contract registered in catalog.rs.
                    | crate::setup_tracks::NAME
                    // A card needs a window to draw it; a saved-project client has none.
                    | "offer_choices"
            )
        })
        .map(|tool| {
            let name = tool.name;
            let optional_project = name == "analyze_lyrics";
            let mut parameters = tool.parameters;
            parameters["properties"].as_object_mut().expect("session object schema").insert("project".into(), serde_json::json!({"type":"string","description":"Project path or project_id from open_project/create_project."}));
            if parameters.get("required").is_none() { parameters["required"] = serde_json::json!([]); }
            if !optional_project {
                parameters["required"].as_array_mut().expect("required session fields").push("project".into());
            }
            let action = name.clone();
            ToolDefinition {
                name,
                description: tool.description,
                parameters,
                call: Box::new(move |mut args| {
                    let object = args.as_object_mut().ok_or("Expected argument object")?;
                    let project = object.remove("project").map(|value| value.as_str().map(str::to_owned).ok_or("project must be a string")).transpose()?;
                    if project.is_none() && !optional_project {
                        return Err("Invalid arguments: project is required".into());
                    }
                    let command = if action == "edit_notes" {
                        serde_json::from_value::<crate::score_input::Args>(args)
                            .map_err(|e| format!("Invalid arguments: {e}"))?
                            .command()?
                    } else if action == "import_transcription" {
                        serde_json::from_value::<live_agent::transcription_import::Args>(args)
                            .map_err(|e| format!("Invalid arguments: {e}"))?
                            .command(&auris_session::AnalysisControl::cancelled_by(
                                crate::cancellation::current().flag_handle(),
                            ))?
                    } else {
                        live_agent::command(&action, &args)?.ok_or("Unknown session tool")?
                    };
                    let mut session = match project {
                        Some(project) => crate::opened(&project)?,
                        None => crate::headless()?,
                    };
                    if let Some(request) = command.inspection_request() {
                        let report = session
                            .audio_inspection_job(&request)?
                            .run(crate::cancellation::current().flag())?;
                        return serde_json::to_string(&report).map_err(|e| e.to_string());
                    }
                    if let Some(request) = command.listening_request() {
                        return crate::saved_listening::run(&mut session, &request);
                    }
                    let before = command.is_mutating().then(|| session.project().clone());
                    let text = if command.needs_worker() {
                        let cancellation = crate::cancellation::current();
                        let mut job =
                            session.begin_agent_job(command, auris_session::Settings::load())?;
                        loop {
                            let result = job.run(cancellation.flag())?;
                            match session.continue_agent_job(result, cancellation.flag())? {
                                auris_session::live_agent::AgentStep::Done(text) => break text,
                                auris_session::live_agent::AgentStep::Work(next) => job = next,
                            }
                        }
                    } else {
                        session.agent_command_with_plugin_paths(
                            command,
                            &crate::sound_search::configured_plugin_paths(),
                        )?
                    };
                    if before
                        .as_ref()
                        .is_some_and(|before| session.project() != before)
                    {
                        crate::save_from_tool(&mut session)?;
                    }
                    if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text)
                        && let Some(object) = value.as_object_mut()
                        && object.contains_key("unsaved")
                    {
                        object.insert("unsaved".into(), session.is_dirty().into());
                        return Ok(value.to_string());
                    }
                    if matches!(action.as_str(), "analyze_lyrics" | "diagnose_song" | "repair_lyrics") {
                        return crate::present_domain_report(&text);
                    }
                    Ok(text)
                }),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::prelude::*;
    use serde_json::{Value, json};

    #[test]
    fn saved_accompaniment_preserves_melody_and_selective_regeneration_survives_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Backing.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let lead = session
            .add_midi_clip(track, "Melody", Ticks::ZERO, Ticks::QUARTER * 16)
            .unwrap();
        for (i, pitch) in [60, 64, 67, 71].into_iter().enumerate() {
            session
                .add_note(
                    lead,
                    Note::new(pitch, Ticks::QUARTER * i as i64, Ticks::QUARTER),
                )
                .unwrap();
        }
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let pad = session.add_default_instrument_track("Pad").unwrap();
        session.stamp_progression(&Chart::parse("| I | IV | V | I |").unwrap(), Ticks::ZERO, 4);
        session.save(&path).unwrap();
        let revision = crate::opened(path.to_str().unwrap())
            .unwrap()
            .agent_document_revision()
            .unwrap();
        let args = json!({"project":path,"expected_revision":revision,"protected_clips":[lead.0],"foreground_clips":[lead.0],"operation":{"kind":"generate","parts":[
            {"track":bass.0,"name":"Bass","part":"bass","start_bar":1,"bars":4,"seed":23},
            {"track":pad.0,"name":"Pad","part":"pad","start_bar":1,"bars":4,"seed":42}
        ]}});
        let groups = crate::ToolGroups::parse("manual").unwrap();
        let result = crate::runtime::call_saved(&groups, "accompaniment", args.clone()).unwrap();
        let report: Value = serde_json::from_str(&result).unwrap();
        assert!(!result.contains("\"notes\":"));
        let before = crate::opened(path.to_str().unwrap()).unwrap();
        assert_eq!(before.midi_clip(lead), session.midi_clip(lead));
        assert_eq!(
            report["revision"],
            before.agent_document_revision().unwrap()
        );
        let bytes = std::fs::read(&path).unwrap();
        assert!(crate::runtime::call_saved(&groups, "accompaniment", args).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let id = ClipId(report["clips"][0]["clip"].as_u64().unwrap());
        let untouched = ClipId(report["clips"][1]["clip"].as_u64().unwrap());
        let suggestions: Value = serde_json::from_str(&crate::runtime::call_saved(&groups,"suggest_harmony",json!({
            "project":path,"request":{"melody_clips":[lead.0],"start_bar":1,"bars":4,"mood":"dreamy"}
        })).unwrap()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(suggestions["revision"], report["revision"]);
        assert_eq!(
            suggestions["candidates"][0]["harmony"]["chords"],
            "| Imaj7 | Imaj7 | Imaj7 | Imaj7 |"
        );
        let apply = json!({"project":path,"expected_revision":suggestions["revision"],"protected_clips":suggestions["protected_clips"],"foreground_clips":suggestions["foreground_clips"],"operation":{
            "kind":"regenerate","clips":[id.0],"harmony":suggestions["candidates"][0]["harmony"]
        }});
        crate::runtime::call_saved(&groups, "accompaniment", apply.clone()).unwrap();
        assert!(crate::runtime::call_saved(&groups, "accompaniment", apply).is_err());
        let after = crate::opened(path.to_str().unwrap()).unwrap();
        assert_eq!(after.midi_clip(lead), session.midi_clip(lead));
        assert_eq!(after.midi_clip(untouched), before.midi_clip(untouched));
        assert_ne!(
            after.midi_clip(id).unwrap().notes,
            before.midi_clip(id).unwrap().notes
        );
        assert_eq!(
            after.midi_clip(id).unwrap().recipe.as_ref().unwrap().seed,
            23
        );
    }

    #[test]
    fn lyric_drafts_are_analysed_without_a_project_and_large_reports_are_paged() {
        let call = |name, args| {
            crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap()
        };
        let analysis: Value = serde_json::from_str(&call(
            "analyze_lyrics",
            json!({"text":"きゃっと、コーヒー"}),
        ))
        .unwrap();
        assert_eq!(analysis["complete"], true);
        let paged: Value = serde_json::from_str(&call(
            "analyze_lyrics",
            json!({"text":"あいうえお\n".repeat(100)}),
        ))
        .unwrap();
        assert!(paged["report_id"].is_string());
    }

    #[test]
    fn saved_lyric_preview_never_saves_and_repair_preserves_musical_notes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Lyrics.auris");
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Vocal");
        let mut ids = Vec::new();
        for (i, text) in ["ずっときみと", "きみとあえる"].iter().enumerate() {
            let clip = session
                .add_midi_clip(track, "Verse", Ticks(i as i64 * 7680), Ticks(7680))
                .unwrap();
            session
                .replace_notes(
                    clip,
                    (0..6)
                        .map(|i| Note::new(60, Ticks(i * 960), Ticks(800)))
                        .collect(),
                )
                .unwrap();
            session
                .write_lyrics(clip, &[0, 1, 2, 3, 4, 5], text)
                .unwrap();
            ids.push(clip);
        }
        session.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let call = |name, args| -> Value {
            serde_json::from_str(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap(),
            )
            .unwrap()
        };
        let report = call(
            "diagnose_song",
            json!({"project":path,"comparisons":[{
                "reference":{"clip":ids[0].0,"notes":[0,1,2,3,4,5]},
                "target":{"clip":ids[1].0,"notes":[0,1,2,3,4,5]}
            }]}),
        );
        let mut args = json!({"project":path,"target":{"clip":ids[1].0,"notes":[0,1,2,3,4,5]},
            "reference":{"clip":ids[0].0,"notes":[0,1,2,3,4,5]},"expected_revision":report["revision"],
            "candidates":[{"text":"きっとあえる"}],"apply":false});
        let preview = call("repair_lyrics", args.clone());
        assert_eq!(preview["selected_candidate"], 1);
        assert_eq!(preview["applied"], false);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        args["apply"] = true.into();
        assert_eq!(call("repair_lyrics", args)["applied"], true);
        let reopened = crate::opened(path.to_str().unwrap()).unwrap();
        for id in ids {
            let original = &session.midi_clip(id).unwrap().notes;
            let repaired = &reopened.midi_clip(id).unwrap().notes;
            for (a, b) in original.iter().zip(repaired) {
                assert_eq!(
                    (a.pitch, a.start, a.length, a.velocity),
                    (b.pitch, b.start, b.length, b.velocity)
                );
            }
        }
    }

    #[test]
    fn saved_creation_ids_are_direct_inputs_to_the_shared_editors() {
        let directory = tempfile::tempdir().unwrap();
        let call = |name, args| {
            serde_json::from_str::<Value>(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap(),
            )
            .unwrap()
        };
        let created = call(
            "create_project",
            json!({"output":directory.path().join("Manual.auris"),"tempo":10,"meter":"6/8"}),
        );
        assert_eq!(created["tempo"].as_f64(), Some(10.0));
        assert!(created["tracks"][0]["track"].is_u64());
        let clip = call(
            "add_clip",
            json!({"project":created["project_id"],"track":created["tracks"][0]["track"],"name":"Phrase","start_bar":1,"bars":1}),
        );
        let read = call(
            "read_notes",
            json!({"project":created["project_id"],"clips":[{"clip":clip["clip"]}]}),
        );
        assert_eq!(read["clips"][0]["total"], 0);
        assert_eq!(read["clips"][0]["bars"], json!([1, 1]));
    }

    #[test]
    fn saved_inspection_uses_the_common_range_and_never_saves() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Inspection.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, Ticks(997))])
            .unwrap();
        session.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let result = crate::runtime::call_saved(
            &crate::ToolGroups::default(),
            "inspect_audio",
            json!({"project":path,"start_bar":1,"bars":1}),
        )
        .unwrap();
        let report: auris_session::audio_inspection::Inspection =
            serde_json::from_str(&result).unwrap();
        let visual = crate::audio_inspection::present(&report).unwrap();
        assert!(!visual.png.is_empty());
        assert!(report.columns > 0);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn saved_and_live_contracts_match_and_removed_names_have_no_dispatch() {
        let saved = crate::tool_catalog();
        for live in live_agent::definitions() {
            if let Some(definition) = definitions()
                .into_iter()
                .find(|tool| tool.name == live.name)
            {
                let mut schema = definition.parameters;
                schema["properties"]
                    .as_object_mut()
                    .unwrap()
                    .remove("project");
                schema["required"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|value| value != "project");
                let mut expected = live.parameters;
                if expected.get("required").is_none() {
                    expected["required"] = json!([]);
                }
                assert_eq!(schema, expected, "{}", live.name);
            }
        }
        for name in REMOVED_TOOLS {
            assert!(!saved.iter().any(|tool| tool.name == *name), "{name}");
            assert!(
                crate::runtime::call_saved(&crate::ToolGroups::default(), name, json!({}))
                    .unwrap_err()
                    .contains("Unknown tool")
            );
            assert!(live_agent::command(name, &json!({})).unwrap().is_none());
        }
    }

    #[test]
    fn exact_score_and_performance_round_trip_through_saved_dispatch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Song.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session.save(&path).unwrap();
        let call = |name, args| {
            crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap()
        };
        let read = || {
            serde_json::from_str::<Value>(&call(
                "read_notes",
                json!({"project":path,"clips":[{"clip":clip.0}]}),
            ))
            .unwrap()
        };
        let initial = read();
        let edits = json!([{"kind":"replace","clip":clip.0,"notes":[{"pitch":60,"bar":1,"beat":2.75,"length_beats":0.125,"velocity":0.73125}]}]);
        call(
            "edit_notes",
            json!({"project":path,"expected_revision":initial["revision"],"input":{"kind":"inline","edits":edits}}),
        );
        let current = read();
        assert_eq!(current["clips"][0]["notes"][0]["beat"], 2.75);
        assert_eq!(current["clips"][0]["notes"][0]["length_beats"], 0.125);
        let bytes = std::fs::read(&path).unwrap();
        call(
            "edit_notes",
            json!({"project":path,"expected_revision":current["revision"],"input":{"kind":"inline","edits":edits}}),
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        call(
            "set_performance",
            json!({"project":path,"clip":clip.0,"settings":{"gate":0.5}}),
        );
        let performance: Value = serde_json::from_str(&call(
            "inspect_performance",
            json!({"project":path,"clip":clip.0}),
        ))
        .unwrap();
        assert_eq!(performance["settings"]["gate"], 0.5);
        assert_eq!(read()["clips"][0]["notes"], current["clips"][0]["notes"]);
    }

    #[test]
    fn harmonize_arpeggiate_and_note_repeat_round_trip_through_saved_dispatch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("PerformTools.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Synth").unwrap();
        let clip = session
            .add_midi_clip(track, "Chord", Ticks::ZERO, Ticks(3840))
            .unwrap();
        for pitch in [60, 64, 67] {
            session
                .add_note(
                    clip,
                    auris_session::prelude::Note::new(pitch, Ticks(0), Ticks(1920)),
                )
                .unwrap();
        }
        session.save(&path).unwrap();

        let call = |name, args| {
            crate::runtime::call_saved(&crate::ToolGroups::default(), name, args)
                .map(|text| serde_json::from_str::<Value>(&text).unwrap())
        };

        // Apply Harmonizer + Arpeggiator + Note Repeat through the saved agent dispatch path.
        let set_resp = call(
            "set_performance",
            json!({
                "project": path,
                "clip": clip.0,
                "settings": {
                    "harmonize": {"mode": "scale", "interval": -3, "velocity": 0.7},
                    "arpeggiate": {"rate": "eighth", "pattern": "up", "octaves": 2},
                    "note_repeat": {"rate": "sixteenth", "min_length": "quarter", "curve": "crescendo"}
                }
            }),
        )
        .unwrap();
        assert_eq!(set_resp["settings"]["harmonize"]["interval"], -3);
        assert_eq!(set_resp["settings"]["arpeggiate"]["octaves"], 2);
        assert_eq!(set_resp["settings"]["note_repeat"]["curve"], "crescendo");

        // Re-open via inspect_performance to confirm persistence across save/load (FORMAT_VERSION 46).
        let inspected = call(
            "inspect_performance",
            json!({"project": path, "clip": clip.0}),
        )
        .unwrap();
        assert_eq!(inspected["settings"]["harmonize"]["mode"], "scale");
        assert_eq!(inspected["settings"]["harmonize"]["interval"], -3);
        assert_eq!(inspected["settings"]["arpeggiate"]["rate"], "eighth");
        assert_eq!(inspected["settings"]["arpeggiate"]["pattern"], "up");
        assert_eq!(inspected["settings"]["note_repeat"]["rate"], "sixteenth");
        assert_eq!(
            inspected["settings"]["note_repeat"]["min_length"],
            "quarter"
        );
        assert_eq!(
            inspected["stage_order"],
            json!(["harmonize", "arpeggiate", "note_repeat"])
        );

        // Reset all three via set_performance and confirm they clear cleanly.
        let cleared = call(
            "set_performance",
            json!({
                "project": path,
                "clip": clip.0,
                "settings": {"reset": ["harmonize", "arpeggiate", "note_repeat"]}
            }),
        )
        .unwrap();
        assert!(cleared["settings"]["harmonize"].is_null());
        assert!(cleared["settings"]["arpeggiate"].is_null());
        assert!(cleared["settings"]["note_repeat"].is_null());
    }

    #[test]
    fn a_glissando_is_drawn_read_back_reshaped_and_baked_through_saved_dispatch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Run.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Piano").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session.save(&path).unwrap();
        let call = |args: Value| {
            crate::runtime::call_saved(&crate::ToolGroups::default(), "edit_glissando", args)
                .map(|text| serde_json::from_str::<Value>(&text).unwrap())
        };
        let read =
            || call(json!({"project":path,"clip":clip.0,"operation":{"kind":"read"}})).unwrap();

        let empty = read();
        assert_eq!(empty["glissandi"], json!([]));
        let stale = call(
            json!({"project":path,"clip":clip.0,"expected_revision":"stale",
            "operation":{"kind":"write","path":[{"bar":1,"beat":1,"pitch":60},{"bar":1,"beat":2,"pitch":72}],"steps":"white"}}),
        );
        assert!(stale.unwrap_err().contains("revision"));

        // C4 up to C5 over one beat on the white keys strikes C..B and leaves the arrival to a note.
        let added = call(json!({"project":path,"clip":clip.0,"expected_revision":empty["revision"],
            "operation":{"kind":"write","path":[{"bar":1,"beat":1,"pitch":60},{"bar":1,"beat":2,"pitch":72}],"steps":"white","velocity":0.9,"velocity_end":0.5}}))
            .unwrap();
        let id = added["glissando"].clone();
        assert_eq!(added["line"]["notes"], 7);

        // What was drawn is what a fresh open reads back, in the units it was written in.
        let line = &read()["glissandi"][0];
        assert_eq!(line["glissando"], id);
        assert_eq!(
            line["path"],
            json!([{"bar":1,"beat":1.0,"pitch":60.0},{"bar":1,"beat":2.0,"pitch":72.0}])
        );
        assert_eq!(line["steps"], json!([0, 2, 4, 5, 7, 9, 11]));
        assert_eq!(line["struck_pitches"], json!([60, 71]));
        assert_eq!(line["struck_endpoints"], json!([60, 71]));
        assert!((line["velocity"].as_f64().unwrap() - 0.9).abs() < 1e-6);
        assert!((line["velocity_end"].as_f64().unwrap() - 0.5).abs() < 1e-6);

        // Reshaping names only what changes; a pentatonic set strikes C D E G A.
        let reshaped = call(
            json!({"project":path,"clip":clip.0,"expected_revision":read()["revision"],
            "operation":{"kind":"write","glissando":id,"steps":[0,2,4,7,9],"legato":2.0}}),
        )
        .unwrap();
        assert_eq!(reshaped["line"]["notes"], 5);
        assert_eq!(reshaped["line"]["legato"], 2.0);
        assert_eq!(reshaped["line"]["path"], line["path"]);

        // The run is performance until baked: read_notes sees nothing, then the five notes.
        let notes = || {
            serde_json::from_str::<Value>(
                &crate::runtime::call_saved(
                    &crate::ToolGroups::default(),
                    "read_notes",
                    json!({"project":path,"clips":[{"clip":clip.0}]}),
                )
                .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(notes()["clips"][0]["total"], 0);
        let baked = call(
            json!({"project":path,"clip":clip.0,"expected_revision":reshaped["revision"],
            "operation":{"kind":"bake","glissando":id}}),
        )
        .unwrap();
        assert_eq!(baked["notes_written"], 5);
        assert!(baked.get("line").is_none());
        assert_eq!(read()["glissandi"], json!([]));
        let written: Vec<_> = notes()["clips"][0]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["pitch"].as_u64().unwrap())
            .collect();
        assert_eq!(written, [60, 62, 64, 67, 69]);
    }

    #[test]
    fn glissando_chord_steps_follow_minor_dominants_and_fall_back_to_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Nocturne.auris");
        let mut session = crate::headless().unwrap();
        session.set_key(
            Ticks::ZERO,
            auris_session::prelude::MusicalKey::new(
                auris_session::prelude::PitchClass::new(4),
                auris_session::prelude::ScaleId::Minor,
            ),
        );
        // Bar 2 (tick 3840) has V7 (B7: B D# F# A = [3, 6, 9, 11]); bar 1 has no chord written.
        session.set_chord(
            Ticks::from_beats(4.0),
            auris_session::prelude::Numeral::parse("V7").unwrap(),
        );
        let track = session.add_default_instrument_track("Harp").unwrap();
        let clip = session
            .add_midi_clip(track, "Harp", Ticks::ZERO, Ticks::from_beats(8.0))
            .unwrap();
        session.save(&path).unwrap();

        let call = |args: Value| -> Value {
            serde_json::from_str(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), "edit_glissando", args)
                    .unwrap(),
            )
            .unwrap()
        };
        let rev = || {
            call(json!({"project":path,"clip":clip.0,"operation":{"kind":"read"}}))["revision"]
                .clone()
        };

        // Over V7 in E minor, `steps: "chord"` strikes B7 chord tones (including D# leading tone).
        let dominant = call(json!({
            "project": path,
            "clip": clip.0,
            "expected_revision": rev(),
            "operation": {
                "kind": "write",
                "path": [{"bar": 2, "beat": 1, "pitch": 59}, {"bar": 2, "beat": 3, "pitch": 71}],
                "steps": "chord",
                "legato": 3.0
            }
        }));
        assert_eq!(dominant["line"]["steps"], json!([3, 6, 9, 11]));
        assert_eq!(dominant["line"]["notes"], 4);

        // Where no chord is written (bar 1), `steps: "chord"` falls back cleanly to E minor key.
        let fallback = call(json!({
            "project": path,
            "clip": clip.0,
            "expected_revision": rev(),
            "operation": {
                "kind": "write",
                "path": [{"bar": 1, "beat": 1, "pitch": 60}, {"bar": 1, "beat": 3, "pitch": 72}],
                "steps": "chord"
            }
        }));
        assert_eq!(fallback["line"]["steps"], json!([0, 2, 4, 6, 7, 9, 11]));

        // Arched paths report the full struck [min, max] span in `struck_pitches` while
        // keeping chronological [first, last] in `struck_endpoints`.
        let arched = call(json!({
            "project": path,
            "clip": clip.0,
            "expected_revision": rev(),
            "operation": {
                "kind": "write",
                "path": [
                    {"bar": 2, "beat": 1, "pitch": 54},
                    {"bar": 2, "beat": 2.5, "pitch": 81},
                    {"bar": 2, "beat": 4, "pitch": 76}
                ],
                "steps": "chord"
            }
        }));
        assert_eq!(arched["line"]["struck_pitches"], json!([54, 81]));
        assert_eq!(arched["line"]["struck_endpoints"], json!([54, 78]));

        // Descending paths also keep `struck_pitches` ordered [low, high] and
        // `struck_endpoints` in strike order [first, last].
        let descending = call(json!({
            "project": path,
            "clip": clip.0,
            "expected_revision": rev(),
            "operation": {
                "kind": "write",
                "path": [{"bar": 1, "beat": 1, "pitch": 72}, {"bar": 1, "beat": 3, "pitch": 60}],
                "steps": "white"
            }
        }));
        assert_eq!(descending["line"]["struck_pitches"], json!([62, 72]));
        assert_eq!(descending["line"]["struck_endpoints"], json!([72, 62]));
    }

    #[test]
    fn a_glissando_outside_its_clip_or_on_a_drum_track_changes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Refused.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_instrument_track("Piano").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        let drums = session
            .add_drum_track("Drums", "auris.synth.noisedrum")
            .unwrap();
        let beat = session
            .add_midi_clip(drums, "Beat", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let call = |clip: u64, operation: Value| {
            let revision = crate::runtime::call_saved(
                &crate::ToolGroups::default(),
                "edit_glissando",
                json!({"project":path,"clip":clip,"operation":{"kind":"read"}}),
            )
            .map(|text| serde_json::from_str::<Value>(&text).unwrap()["revision"].clone())
            .unwrap();
            crate::runtime::call_saved(
                &crate::ToolGroups::default(),
                "edit_glissando",
                json!({"project":path,"clip":clip,"expected_revision":revision,"operation":operation}),
            )
            .unwrap_err()
        };
        let line = json!([{"bar":1,"beat":1,"pitch":60},{"bar":3,"beat":1,"pitch":72}]);
        assert!(
            call(clip.0, json!({"kind":"write","path":line,"steps":"white"}))
                .contains("outside clip")
        );
        let backwards = json!([{"bar":1,"beat":3,"pitch":60},{"bar":1,"beat":2,"pitch":72}]);
        assert!(
            call(
                clip.0,
                json!({"kind":"write","path":backwards,"steps":"white"})
            )
            .contains("forward in time")
        );
        let inside = json!([{"bar":1,"beat":1,"pitch":60},{"bar":1,"beat":2,"pitch":72}]);
        assert!(
            call(clip.0, json!({"kind":"write","path":inside,"steps":[12]}))
                .contains("pitch classes")
        );
        assert!(
            call(
                clip.0,
                json!({"kind":"write","path":inside,"steps":"white","velocity":100})
            )
            .contains("0..1")
        );
        assert!(
            call(
                beat.0,
                json!({"kind":"write","path":inside,"steps":"white"})
            )
            .contains("instrument track")
        );
        assert!(call(clip.0, json!({"kind":"bake","glissando":4})).contains("glissando"));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn the_live_agent_reaches_glissandi_through_the_same_contract() {
        let command = live_agent::command(
            "edit_glissando",
            &json!({"clip":3,"operation":{"kind":"write","path":[{"bar":2,"pitch":84},{"bar":2,"beat":3,"pitch":60}],"steps":"key"},"expected_revision":"r"}),
        )
        .unwrap()
        .unwrap();
        assert!(command.is_mutating());
        let read = live_agent::command(
            "edit_glissando",
            &json!({"clip":3,"operation":{"kind":"read"}}),
        )
        .unwrap()
        .unwrap();
        assert!(!read.is_mutating());
        assert_eq!(crate::tool_group("edit_glissando"), "manual");
    }
    #[test]
    fn sound_design_compares_workspace_samples_and_only_loads_the_selected_drum_hit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("SoundDesign.auris");
        let mut session = crate::headless().unwrap();
        let track = session.add_default_drum_track("Kit").unwrap();
        session.save(&path).unwrap();
        let workspace = session.workspace_folder();
        std::fs::create_dir_all(&workspace).unwrap();
        for (name, decay) in [("short.wav", 0.035_f64), ("long.wav", 0.15_f64)] {
            let mut writer = hound::WavWriter::create(
                workspace.join(name),
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 48_000,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                },
            )
            .unwrap();
            for frame in 0..24_000 {
                let time = f64::from(frame) / 48_000.0;
                let sample =
                    0.5 * (-time / decay).exp() * (std::f64::consts::TAU * 62.0 * time).sin();
                writer.write_sample(sample as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let call = |name, args| {
            serde_json::from_str::<Value>(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap(),
            )
            .unwrap()
        };
        let measured = call(
            "sound_design",
            json!({"project":path,"operation":{
                "kind":"analyze","source":{"kind":"file","path":"short.wav"},
                "compare_to":{"kind":"file","path":"long.wav"},"profile":{}
            }}),
        );
        assert!(
            measured["delta_from_baseline"]["energy90_ms"]
                .as_f64()
                .unwrap()
                < -90.0
        );
        assert!(measured["measured"]["spectrum"]["low"].as_f64().unwrap() > 0.95);
        assert_eq!(measured["baseline_profile"]["start"]["source_frame"], 0);
        let tail_level = |profile: &str| {
            measured[profile]["bands"]["rms_dbfs"][4][0]
                .as_f64()
                .unwrap()
        };
        assert!(tail_level("baseline_profile") - tail_level("profile") > 25.0);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        call(
            "load_sample",
            json!({"project":path,"track":track.0,"samples":[{
                "path":"short.wav","root_note":36,"low_key":36,"high_key":36,"one_shot":true
            }]}),
        );
        let after = crate::opened(path.to_str().unwrap()).unwrap();
        assert_eq!(after.project().audio_sources.len(), 1);
        let hit = call(
            "sound_design",
            json!({"project":path,"operation":{
                "kind":"preview_instrument","track":track.0,"pitch":36,"hold_ms":100,"tail_ms":500,
                "profile":{"include_bands":false}
            }}),
        );
        assert_eq!(hit["measured"]["silent"], false);
        assert_eq!(hit["profile"]["end"]["source_frame"], 28_800);
        assert!(hit["profile"].get("bands").is_none());
    }

    #[test]
    fn sound_design_profiles_raw_clip_windows_and_finds_a_stereo_join() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Seam.auris");
        let wav = folder.path().join("stereo.wav");
        let mut writer = hound::WavWriter::create(
            &wav,
            hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for frame in 0..4_800 {
            let (left, right) = match frame {
                2_300..2_403 => (0.25_f32, 0.5_f32),
                1_440..3_360 => (0.25, -0.25),
                _ => (0.0, 0.0),
            };
            writer.write_sample(left).unwrap();
            writer.write_sample(right).unwrap();
        }
        writer.finalize().unwrap();
        crate::headless().unwrap().save(&project).unwrap();
        let call = |name, args| {
            serde_json::from_str::<Value>(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap(),
            )
            .unwrap()
        };
        let import = call(
            "import_audio",
            json!({"project":project,"path":wav,"at_tick":0}),
        );
        let before = std::fs::read(&project).unwrap();
        let source = json!({"kind":"clip","clip":import["clip"],"start_seconds":0.01});
        let run = |operation| {
            call(
                "sound_design",
                json!({"project":project,"operation":operation}),
            )
        };
        let report = run(json!({"kind":"analyze","source":source,"profile":{}}));
        let profile = &report["profile"];
        assert_eq!(profile["start"]["source_frame"], 480);
        assert_eq!(profile["quiet"]["region_count"], 2);
        let regions = &profile["quiet"]["regions"];
        assert_eq!(regions[0]["start"]["source_frame"], 480);
        assert_eq!(regions[0]["start"]["clip_seconds"], 0.01);
        assert_eq!(regions[0]["end"]["source_frame"], 1_440);
        assert_eq!(regions[1]["start"]["source_frame"], 3_360);
        assert_eq!(regions[1]["end"]["source_frame"], 4_800);
        assert!(profile["broadband"]["rms_dbfs"][0].is_null());
        assert_eq!(profile["broadband"]["rms_dbfs"][2], -12.0);
        let join = |search_ms| {
            run(json!({"kind":"inspect_join",
                "outgoing":{"source":source,"at_seconds":0.0275},
                "incoming":{"source":source,"at_seconds":0.04},"search_ms":search_ms
            }))
        };
        let seam = join(1);
        assert_eq!(seam["measured"]["incoming"]["source_frame"], 2_400);
        assert_eq!(seam["measured"]["channels"][0]["amplitude_step"], 0.0);
        assert_eq!(seam["measured"]["channels"][1]["amplitude_step"], 0.75);
        assert_eq!(seam["nearby_join"]["outgoing"]["source_frame"], 1_800);
        assert_eq!(seam["nearby_join"]["incoming"]["source_frame"], 2_403);
        assert_eq!(seam["nearby_join"]["max_abs_step"], 0.0);
        assert!(join(0)["nearby_join"].is_null());
        assert_eq!(std::fs::read(&project).unwrap(), before);
    }

    #[test]
    fn saved_audio_material_processing_reopens_sources_and_persists_provenance() {
        let directory = tempfile::tempdir().unwrap();
        let wav = directory.path().join("fixture.wav");
        let mut session = crate::headless().unwrap();
        session
            .render_job()
            .render_to_wav(
                &wav,
                &Default::default(),
                &auris_session::prelude::OfflineOptions {
                    end_frames: Some(4800),
                    include_tail: false,
                    ..Default::default()
                },
                &mut Default::default(),
            )
            .unwrap();
        let project = directory.path().join("Materials.auris");
        session.save(&project).unwrap();
        let call = |name, args| {
            serde_json::from_str::<Value>(
                &crate::runtime::call_saved(&crate::ToolGroups::default(), name, args).unwrap(),
            )
            .unwrap()
        };
        let import = call(
            "import_audio",
            json!({"project":project,"path":wav,"at_tick":0}),
        );
        let before = std::fs::read(&project).unwrap();
        let inspect = call(
            "audio_assets",
            json!({"project":project,"operation":{"kind":"inspect","clip":import["clip"]}}),
        );
        assert_eq!(std::fs::read(&project).unwrap(), before);
        assert_eq!(
            inspect["source"]["provenance"]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        let processed = call(
            "audio_assets",
            json!({"project":project,"operation":{"kind":"process","clip":import["clip"],"expected_revision":inspect["revision"],"reverse":true}}),
        );
        let inspect = call(
            "audio_assets",
            json!({"project":project,"operation":{"kind":"inspect","clip":import["clip"]}}),
        );
        assert_eq!(inspect["source"]["id"], processed["source"]);
        assert_ne!(inspect["source"]["id"], import["source"]);
        assert!(inspect["source"]["provenance"]["parent_sha256"].is_string());
    }
}
