use super::*;
use serde_json::{Value, json};

#[test]
fn sparse_long_ghost_clips_do_not_trigger_unbounded_grid_scans_during_inspection() {
    let mut clip = MidiClip::new(ClipId(1), "Sparse", Ticks::ZERO, Ticks::QUARTER * 256);
    clip.notes.push(Note::new(60, Ticks::ZERO, Ticks::QUARTER));
    let result = effects::measure(
        &clip,
        &[NoteTransform::Ghost {
            settings: GhostNotes {
                density: 1.0,
                velocity: 0.3,
                preserve_rests: false,
                ..Default::default()
            },
        }],
        None,
        &Project::new("Probe", 48000.0),
    );
    assert_eq!(result["complete"], false);
    assert_eq!(result["stages"][0]["measured"], false);
}

#[test]
fn arpeggio_reports_ineffective_strum_and_effective_expression_without_changing_the_score() {
    let (mut session, clip) = fixture();
    let before = session.project().midi_clip(clip).unwrap().1.notes.clone();
    let result = edit(
        &mut session,
        clip,
        json!({"strum":{"spread_ms":24,"direction":"low_to_high","clock":"attacks"},"expression":{"timing":0.1,"velocity":0.08,"seed":73}}),
        None,
    )
    .unwrap();
    let stages = &result["note_effects"]["stages"];
    assert_eq!(result["note_effects"]["complete"], true);
    assert_eq!(stages[0]["eligible_chord_groups"], 0);
    assert_eq!(stages[0]["note_events_unchanged"], true);
    assert!(!stages[0]["warnings"].as_array().unwrap().is_empty());
    let expression = stages
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["stage"] == "expression")
        .unwrap();
    assert_eq!(expression["changed_velocities"], 2, "{result}");
    assert_eq!(session.project().midi_clip(clip).unwrap().1.notes, before);
}

#[test]
fn short_lead_preserves_a_stable_pitch_between_gestures() {
    let (session, id) = fixture();
    let mut clip = session.project().midi_clip(id).unwrap().1.clone();
    clip.notes = vec![Note::new(64, Ticks::ZERO, Ticks(120))];
    let (mut stack, _) = auris_core::builtin_performance_preset("lead_guitar")
        .unwrap()
        .stack_for(3, true);
    effects::fit_lead_gestures(&clip, session.project(), &mut stack);
    assert!(stack.iter().any(|stage| matches!(stage,NoteTransform::Pitch{settings} if settings.scoop_ms <= 20. && settings.fall_ms <= 20.)));
}

#[test]
fn written_roll_reports_real_spread_without_grouping_an_arpeggio() {
    let (session, id) = fixture();
    let mut clip = session.project().midi_clip(id).unwrap().1.clone();
    clip.recipe = Some(ClipRecipe::new(ClipPreset::Chords, 42));
    clip.recipe.as_mut().unwrap().strum = 16;
    clip.notes = (0..3)
        .map(|i| Note::new(60 + i as u8, Ticks(i * 120), Ticks(480 - i * 120)))
        .collect();
    assert!((effects::written_stroke(&clip, 178.0).unwrap() - 84.27).abs() < 0.1);
    clip.recipe.as_mut().unwrap().strum = 0;
    assert_eq!(effects::written_stroke(&clip, 178.0), None);
}

#[test]
fn chord_strum_reports_actual_onset_changes_and_readback_agrees() {
    let (mut session, clip) = fixture();
    session
        .replace_notes(
            clip,
            [60, 64, 67]
                .map(|pitch| Note::new(pitch, Ticks::ZERO, Ticks::QUARTER))
                .to_vec(),
        )
        .unwrap();
    let result = edit(
        &mut session,
        clip,
        json!({"strum":{"spread_ms":24,"direction":"low_to_high"}}),
        None,
    )
    .unwrap();
    assert_eq!(
        result["note_effects"]["stages"][0]["eligible_chord_groups"],
        1
    );
    assert_eq!(result["note_effects"]["stages"][0]["changed_onsets"], 2);
    let read: Value =
        serde_json::from_str(&session.agent_inspect_performance(clip, None).unwrap()).unwrap();
    assert_eq!(read["note_effects"], result["note_effects"]);
}

#[test]
fn performance_measurements_are_bounded_and_pitch_curves_are_not_called_inaudible() {
    let (mut session, clip) = fixture();
    session
        .replace_notes(
            clip,
            (0..2050)
                .map(|i| Note::new(60, Ticks(i), Ticks(2)))
                .collect(),
        )
        .unwrap();
    let result = edit(&mut session, clip, json!({"pitch":{"vibrato":0.2}}), None).unwrap();
    assert_eq!(result["note_effects"]["sampled_authored_notes"], 2048);
    assert_eq!(result["note_effects"]["truncated"], true);
    assert!(
        result["note_effects"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|stage| stage["warnings"].as_array().unwrap().is_empty())
    );
}

#[test]
fn glide_reports_effective_and_gapped_ineligible_transitions() {
    let (mut session, clip) = fixture();
    session
        .replace_notes(
            clip,
            vec![
                Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                Note::new(67, Ticks::QUARTER, Ticks::QUARTER),
            ],
        )
        .unwrap();
    let result = edit(
        &mut session,
        clip,
        json!({"pitch":{"glide_ms":100.0}}),
        None,
    )
    .unwrap();
    let pitch = result["note_effects"]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["stage"] == "pitch")
        .unwrap();
    assert_eq!(pitch["pitch"]["effective"], true);
    assert!(pitch["pitch"]["max_semitone_delta"].as_f64().unwrap() > 0.0);

    session
        .replace_notes(
            clip,
            vec![
                Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                Note::new(67, Ticks::QUARTER * 2, Ticks::QUARTER),
            ],
        )
        .unwrap();
    let gapped = edit(
        &mut session,
        clip,
        json!({"pitch":{"glide_ms":100.0}}),
        None,
    )
    .unwrap();
    let pitch = gapped["note_effects"]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["stage"] == "pitch")
        .unwrap();
    assert_eq!(pitch["pitch"]["effective"], false);
    assert_eq!(pitch["pitch"]["eligibility"]["eligible_transitions"], 0);
    assert_eq!(pitch["pitch"]["eligibility"]["maximum_gap_ms"], 500.0);
}

#[test]
fn authored_bend_does_not_mask_an_ineffective_glide() {
    let (mut session, clip) = fixture();
    session.set_curve_point(clip, auris_core::project::ClipCurve::Bend, Ticks(200), 0.7);
    session
        .replace_notes(
            clip,
            vec![
                Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                Note::new(67, Ticks::QUARTER * 2, Ticks::QUARTER),
            ],
        )
        .unwrap();
    let result = edit(
        &mut session,
        clip,
        json!({"pitch":{"glide_ms":100.0}}),
        None,
    )
    .unwrap();
    let pitch = result["note_effects"]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["stage"] == "pitch")
        .unwrap();
    assert_eq!(pitch["pitch"]["effective"], false);
    assert_eq!(pitch["pitch"]["max_semitone_delta"], 0.0);
}

#[test]
fn same_pitch_glide_is_reported_as_ineffective_with_a_reason() {
    let (mut session, clip) = fixture();
    session
        .replace_notes(
            clip,
            vec![
                Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                Note::new(60, Ticks::QUARTER, Ticks::QUARTER),
            ],
        )
        .unwrap();
    let result = edit(
        &mut session,
        clip,
        json!({"pitch":{"glide_ms":100.0}}),
        None,
    )
    .unwrap();
    let pitch = result["pitch_effects"][0]["report"].clone();
    assert_eq!(pitch["effective"], false);
    assert_eq!(pitch["eligibility"]["ineligible_reasons"]["same_pitch"], 1);
}

#[test]
fn pitch_measurement_counts_hidden_notes_before_applying_the_note_bound() {
    let mut clip = MidiClip::new(ClipId(9), "Hidden", Ticks::ZERO, Ticks::QUARTER * 4);
    clip.notes = (0..2050)
        .map(|index| Note::new(60, Ticks::QUARTER * 4 + Ticks(index), Ticks::QUARTER))
        .collect();
    let project = Project::new("Probe", 48_000.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::Pitch {
            settings: PitchPerformance {
                glide_ms: 100.0,
                ..Default::default()
            },
        }],
        None,
        &project,
    );
    let report = &result["pitch_effects"][0]["report"];
    assert_eq!(report["measured"], false);
}

#[test]
fn pitch_measurement_stops_before_a_clip_longer_than_sixty_four_beats() {
    let clip = MidiClip::new(ClipId(10), "Long", Ticks::ZERO, Ticks::QUARTER * 65);
    let project = Project::new("Probe", 48_000.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::Pitch {
            settings: PitchPerformance {
                glide_ms: 100.0,
                ..Default::default()
            },
        }],
        None,
        &project,
    );
    let report = &result["pitch_effects"][0]["report"];
    assert_eq!(report["measured"], false);
}

#[test]
fn dense_authored_curve_is_reported_unmeasured_instead_of_ineffective() {
    let mut clip = MidiClip::new(ClipId(11), "Dense", Ticks::ZERO, Ticks::QUARTER * 4);
    clip.notes = vec![
        Note::new(60, Ticks::ZERO, Ticks::QUARTER),
        Note::new(67, Ticks::QUARTER, Ticks::QUARTER),
    ];
    clip.bend = (0..2050)
        .map(|index| auris_core::project::CurvePoint {
            at: Ticks(index),
            value: 0.0,
        })
        .collect();
    let project = Project::new("Probe", 48_000.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::Pitch {
            settings: PitchPerformance {
                glide_ms: 100.0,
                ..Default::default()
            },
        }],
        None,
        &project,
    );
    let report = &result["pitch_effects"][0]["report"];
    assert_eq!(report["measured"], false);
    assert!(report["effective"].is_null());
}

#[test]
fn whole_drum_scope_does_not_claim_to_measure_nested_writer_stages() {
    let mut clip = MidiClip::new(ClipId(12), "Kit", Ticks::ZERO, Ticks::QUARTER * 4);
    let mut note = Note::new(36, Ticks::ZERO, Ticks::QUARTER);
    note.drum_voice = "kick".into();
    clip.notes.push(note);
    let project = Project::new("Probe", 48_000.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::ForDrumVoice {
            voice: "kick".into(),
            transforms: vec![NoteTransform::Gate { amount: 0.5 }],
        }],
        None,
        &project,
    );
    assert_eq!(result["complete"], false);
    assert_eq!(result["stages"][0]["stage"], "for_drum_voice");
    assert!(
        result["stages"][0]["warnings"].as_array().unwrap()[0]
            .as_str()
            .unwrap()
            .contains("Select drum_voice")
    );
}

#[test]
fn pitch_time_and_generated_sample_bounds_remain_unknown() {
    for (beats, bpm) in [(64, 60.0), (32, 120.0)] {
        let length = Ticks::QUARTER * beats;
        let mut clip = MidiClip::new(ClipId(17), "Bounded", Ticks::ZERO, length);
        let half = Ticks(length.raw() / 2);
        clip.notes.push(Note::new(60, Ticks::ZERO, half));
        clip.notes.push(Note::new(67, half, half));
        let mut project = Project::new("Probe", 48_000.0);
        project.tempo_map.set_point(Ticks::ZERO, bpm);
        let result = effects::measure(
            &clip,
            &[NoteTransform::Pitch {
                settings: PitchPerformance {
                    glide_ms: 120.0,
                    ..Default::default()
                },
            }],
            None,
            &project,
        );
        let report = &result["pitch_effects"][0]["report"];
        assert_eq!(report["measured"], false, "{result}");
        assert!(report["effective"].is_null(), "{result}");
        assert_eq!(result["complete"], false);
    }
}

#[test]
fn same_pitch_glide_stays_ineffective_with_authored_bend_and_vibrato() {
    let mut clip = MidiClip::new(ClipId(14), "Same pitch", Ticks::ZERO, Ticks::QUARTER * 4);
    clip.notes = vec![
        Note::new(60, Ticks::ZERO, Ticks::QUARTER),
        Note::new(60, Ticks::QUARTER, Ticks::QUARTER),
    ];
    clip.bend.push(auris_core::project::CurvePoint {
        at: Ticks(120),
        value: 0.7,
    });
    let project = Project::new("Probe", 48_000.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::Pitch {
            settings: PitchPerformance {
                glide_ms: 100.0,
                vibrato: 0.4,
                ..Default::default()
            },
        }],
        None,
        &project,
    );
    let report = &result["pitch_effects"][0]["report"];
    assert_eq!(report["effective"], false);
    assert_eq!(report["eligibility"]["ineligible_reasons"]["same_pitch"], 1);
}

#[test]
fn glide_eligibility_uses_tempo_map_seconds_at_each_note_boundary() {
    let mut clip = MidiClip::new(ClipId(15), "Tempo", Ticks::ZERO, Ticks::QUARTER * 4);
    clip.notes = vec![
        Note::new(60, Ticks::ZERO, Ticks(480)),
        Note::new(67, Ticks(600), Ticks(960)),
    ];
    let mut project = Project::new("Probe", 48_000.0);
    project.tempo_map.set_point(Ticks::ZERO, 120.0);
    project.tempo_map.set_point(Ticks(480), 600.0);
    let result = effects::measure(
        &clip,
        &[NoteTransform::Pitch {
            settings: PitchPerformance {
                glide_ms: 100.0,
                ..Default::default()
            },
        }],
        None,
        &project,
    );
    let report = &result["pitch_effects"][0]["report"];
    assert_eq!(report["eligibility"]["eligible_transitions"], 1);
    assert_eq!(report["effective"], true);
}

fn fixture() -> (Session, ClipId) {
    let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
    let track = session.add_default_instrument_track("Lead").unwrap();
    session
        .agent_edit_harmony(
            1,
            4,
            Some("C major"),
            Some("| I | IV | V | I |"),
            false,
            None,
        )
        .unwrap();
    let clip = session
        .generate_clip(
            track,
            Ticks::ZERO,
            Ticks::QUARTER * 16,
            ClipRecipe::new(ClipPreset::Lead, 42),
        )
        .unwrap();
    session.set_clip_transforms(clip, Vec::new()).unwrap();
    session
        .replace_notes(
            clip,
            vec![
                Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                Note::new(64, Ticks(240), Ticks::QUARTER),
            ],
        )
        .unwrap();
    (session, clip)
}

fn edit(
    session: &mut Session,
    clip: ClipId,
    settings: Value,
    voice: Option<&str>,
) -> Result<Value, String> {
    let command = serde_json::from_value(
        json!({"action":"set_performance","clip":clip.0,"drum_voice":voice,"settings":settings}),
    )
    .map_err(|e| e.to_string())?;
    let text = session.agent_command(command)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[test]
fn edits_change_the_performance_preserve_the_complete_score_and_undo_separately() {
    let (mut session, clip) = fixture();
    session.set_curve_point(clip, auris_core::project::ClipCurve::Bend, Ticks(200), 0.7);
    session
        .set_clip_transforms(
            clip,
            vec![
                NoteTransform::Pitch {
                    settings: PitchPerformance {
                        vibrato: 0.4,
                        ..Default::default()
                    },
                },
                NoteTransform::Expression {
                    settings: Expression {
                        group: 99,
                        seed: 777,
                        ..Default::default()
                    },
                },
            ],
        )
        .unwrap();
    let before = session.project().clone();
    let patch =
        json!({"gate":0.5,"expression":{"velocity":0.4,"delay_ms":12.5},"pitch":{"scoop":1.5}});
    let result = edit(&mut session, clip, patch.clone(), None).unwrap();
    assert_eq!(result["settings"]["expression"]["group"], 99);
    assert_eq!(result["settings"]["expression"]["seed"], 777);
    let actual = session.project().midi_clip(clip).unwrap().1;
    let mut expected = before.midi_clip(clip).unwrap().1.clone();
    expected.transforms = actual.transforms.clone();
    assert_eq!(
        actual, &expected,
        "notes, recipe, source curves, placement and loop state are preserved"
    );
    let held_pitch = actual
        .transforms
        .iter()
        .find_map(|slot| match &slot.transform {
            NoteTransform::Pitch { settings } => Some(settings),
            _ => None,
        })
        .unwrap();
    assert_eq!(held_pitch.vibrato, 0.4);
    let active = actual.active_transforms();
    let performed = auris_core::performed_notes(
        actual.playable_notes().collect(),
        &active,
        auris_core::PerformanceContext {
            bpm: 120.0,
            pass: 0,
            start: actual.start,
            length: actual.length,
            signatures: &session.project().signatures,
            dynamics: &actual.dynamics,
            harmony: Some(&session.project().harmony),
        },
    );
    assert_eq!(performed[0].pitch, 60);
    assert_eq!(performed[0].length, Ticks(480));
    assert_eq!(performed[0].start, Ticks(24));
    let after_first = session.project().clone();
    edit(&mut session, clip, patch, None).unwrap();
    assert_eq!(
        session.project(),
        &after_first,
        "an identical retry is a no-op"
    );
    edit(&mut session, clip, json!({"gate":0.25}), None).unwrap();
    session.undo();
    assert_eq!(
        session.project(),
        &after_first,
        "successive tool calls are separate Undo steps"
    );
    session.undo();
    assert_eq!(session.project(), &before);
    assert!(session.path().is_none());
}

#[test]
fn invalid_batches_and_unknown_fields_leave_document_and_history_untouched() {
    let (mut session, clip) = fixture();
    let before = session.project().clone();
    for settings in [
        json!({}),
        json!({"gate":0.5,"strum":{}}),
        json!({"reset":vec!["gate";13]}),
        json!({"gate":0.5,"reset":["expression"],"ghost":{"length_ms":500}}),
        json!({"swing_percent":49}),
        json!({"pitch":{"vibrato_hz":12}}),
        json!({"expression":{"typo":0.5}}),
        json!({"strum":{"direction":"sideways"}}),
        json!({"ghost":{"target_pitch":128}}),
        json!({"ghost":{"target_pitch":42,"clear_target_pitch":true}}),
    ] {
        assert!(
            edit(&mut session, clip, settings.clone(), None).is_err(),
            "{settings}"
        );
        assert_eq!(session.project(), &before);
    }
    let patch = PerformancePatch {
        gate: Some(f32::NAN),
        ..Default::default()
    };
    assert!(
        session
            .agent_set_performance_edits(vec![PerformanceEdit {
                clip: Some(clip.0),
                settings: Some(patch),
                ..Default::default()
            }])
            .is_err()
    );
    assert_eq!(session.project(), &before);
    session.undo();
    assert_ne!(
        session.project(),
        &before,
        "failed calls added no empty Undo step"
    );
}

#[test]
fn scoped_drum_edits_preserve_other_writers_global_stages_and_stored_notes() {
    let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
    let track = session.add_default_drum_track("Beat").unwrap();
    let clip = session
        .add_midi_clip(track, "Kit", Ticks::ZERO, Ticks::QUARTER * 4)
        .unwrap();
    let mut kick = Note::new(36, Ticks::ZERO, Ticks::QUARTER);
    kick.drum_voice = "kick".into();
    let mut hat = Note::new(42, Ticks::ZERO, Ticks::QUARTER);
    hat.drum_voice = "hat".into();
    session.replace_notes(clip, vec![kick, hat]).unwrap();
    let kick_stage = NoteTransform::ForDrumVoice {
        voice: "kick".into(),
        transforms: vec![NoteTransform::Gate { amount: 0.9 }],
    };
    let global = NoteTransform::Expression {
        settings: Expression {
            delay_ms: 4.0,
            ..Default::default()
        },
    };
    session
        .set_clip_transforms(
            clip,
            vec![
                kick_stage.clone(),
                global.clone(),
                NoteTransform::ForDrumVoice {
                    voice: "hat".into(),
                    transforms: vec![NoteTransform::Expression {
                        settings: Expression {
                            timing: 0.1,
                            velocity: 0.1,
                            seed: 33,
                            ..Default::default()
                        },
                    }],
                },
            ],
        )
        .unwrap();
    let before = session.project().clone();
    let result = edit(
        &mut session,
        clip,
        json!({"gate":0.5,"expression":{"timing":0.2}}),
        Some("hat"),
    )
    .unwrap();
    assert_eq!(result["settings"]["expression"]["seed"], 33);
    assert_eq!(result["settings"]["gate"], 0.5);
    assert_eq!(session.clip_transforms(clip).unwrap()[0], kick_stage);
    assert_eq!(session.clip_transforms(clip).unwrap()[1], global);
    assert_eq!(
        session.project().midi_clip(clip).unwrap().1.notes,
        before.midi_clip(clip).unwrap().1.notes
    );
    let after = session.project().clone();
    assert!(edit(&mut session, clip, json!({"gate":0.8}), Some("unknown")).is_err());
    assert!(
        edit(
            &mut session,
            clip,
            json!({"pitch":{"scoop":1.0}}),
            Some("hat")
        )
        .is_err()
    );
    assert_eq!(session.project(), &after);
    let result = edit(
        &mut session,
        clip,
        json!({"reset":["expression","gate"]}),
        Some("hat"),
    )
    .unwrap();
    assert_eq!(result["settings"]["gate"], 1.0);
    assert!(result["settings"]["expression"].is_null());
    assert_eq!(session.clip_transforms(clip).unwrap()[0], kick_stage);
    session.undo();
    assert_eq!(session.project(), &after);
}

#[test]
fn performance_inspection_is_read_only_and_exposes_panel_units() {
    let (mut session, clip) = fixture();
    session.set_clip_transforms(clip, Vec::new()).unwrap();
    let before = session.project().clone();
    let result: Value = serde_json::from_str(
        &session
            .agent_command(Command::InspectPerformance {
                clip: clip.0,
                drum_voice: None,
            })
            .unwrap(),
    )
    .unwrap();
    assert_eq!(result["settings"]["swing_percent"], 50);
    assert_eq!(result["settings"]["gate"], 1.0);
    assert_eq!(result["units"]["times"], "milliseconds");
    assert_eq!(session.project(), &before);
}

#[test]
fn swinging_one_part_alone_is_reported_and_swinging_every_part_is_not() {
    let (mut session, lead) = fixture();
    let track = session.add_default_instrument_track("Bass").unwrap();
    let bass = session
        .add_midi_clip(track, "Bass", Ticks::ZERO, Ticks::QUARTER * 4)
        .unwrap();
    session
        .add_note(bass, Note::new(36, Ticks(480), Ticks::QUARTER))
        .unwrap();
    let swung = edit(
        &mut session,
        lead,
        json!({"swing_percent":57,"swing_grid":"eighth"}),
        None,
    )
    .unwrap();
    let warning = swung["swing_warning"].as_str().unwrap();
    assert!(warning.contains("57% eighth"), "{warning}");
    assert!(warning.contains("straight: Bass"), "{warning}");
    let together = edit(
        &mut session,
        bass,
        json!({"swing_percent":57,"swing_grid":"eighth"}),
        None,
    )
    .unwrap();
    assert!(together.get("swing_warning").is_none(), "{together}");
    let gate = edit(&mut session, lead, json!({"gate":0.8}), None).unwrap();
    assert!(gate.get("swing_warning").is_none());
}

#[test]
fn interpretation_reads_back_in_canonical_order_and_resets_cleanly() {
    let (mut session, clip) = fixture();
    let result = edit(
        &mut session,
        clip,
        json!({"voicing":0.5,"expression":{"timing":0.2,"velocity":0.2},"contour":0.75,"articulation":0.25,"gate":0.9}),
        None,
    )
    .unwrap();
    assert_eq!(result["settings"]["contour"], 0.75);
    assert_eq!(result["settings"]["voicing"], 0.5);
    assert_eq!(result["settings"]["articulation"], 0.25);
    let stack = session
        .project()
        .midi_clip(clip)
        .unwrap()
        .1
        .transforms
        .clone();
    let kinds: Vec<_> = stack
        .iter()
        .map(|slot| serde_json::to_value(&slot.transform).unwrap()["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        vec![json!("gate"), json!("interpretation"), json!("expression")],
        "{stack:?}"
    );
    assert!(edit(&mut session, clip, json!({"voicing":1.5}), None).is_err());
    edit(&mut session, clip, json!({"voicing":0,"contour":0}), None).unwrap();
    let stack = &session.project().midi_clip(clip).unwrap().1.transforms;
    assert!(stack.iter().any(|slot| matches!(
        &slot.transform,
        NoteTransform::Interpretation { settings }
            if settings.contour == 0.0 && settings.voicing == 0.0 && settings.articulate == 0.25
    )));
    edit(
        &mut session,
        clip,
        json!({"reset":["interpretation"]}),
        None,
    )
    .unwrap();
    assert!(
        !session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .transforms
            .iter()
            .any(|slot| matches!(&slot.transform, NoteTransform::Interpretation { .. }))
    );
}

#[test]
fn the_harmonic_pedal_and_the_players_touch_read_back_and_validate() {
    let (mut session, clip) = fixture();
    let result = edit(
        &mut session,
        clip,
        json!({
            "legato": 0.75,
            "pitch": {"brightness": 0.5, "vibrato_variation": 0.25, "intonation": 0.5}
        }),
        None,
    )
    .unwrap();
    assert_eq!(result["settings"]["legato"], 0.75);
    assert_eq!(result["settings"]["pitch"]["brightness"], 0.5);
    assert_eq!(result["settings"]["pitch"]["vibrato_variation"], 0.25);
    assert_eq!(result["settings"]["pitch"]["intonation"], 0.5);
    let target = session.project().midi_clip(clip).unwrap().1.clone();
    assert!(target.has_generated_curve(auris_core::project::ClipCurve::BRIGHTNESS));
    assert!(
        target.controllers.is_empty(),
        "the curves are generated, not written"
    );
    for invalid in [
        json!({"legato": 1.5}),
        json!({"pitch": {"brightness": -0.1}}),
        json!({"pitch": {"intonation": 2}}),
    ] {
        assert!(
            edit(&mut session, clip, invalid.clone(), None).is_err(),
            "{invalid}"
        );
    }
    edit(&mut session, clip, json!({"reset":["legato"]}), None).unwrap();
    assert!(
        !session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .transforms
            .iter()
            .any(|slot| matches!(&slot.transform, NoteTransform::Legato { .. }))
    );
}

#[test]
fn a_tight_strum_reports_its_measured_spread_and_says_it_is_heard_as_one_hit() {
    let (mut session, clip) = fixture();
    session
        .replace_notes(
            clip,
            (0..4)
                .flat_map(|bar| {
                    [40, 47, 52].map(|pitch| Note::new(pitch, Ticks(bar * 3840), Ticks::QUARTER))
                })
                .collect(),
        )
        .unwrap();
    let heard_as_one = |stage: &Value| {
        stage["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("every string at once"))
    };
    let tight = edit(
        &mut session,
        clip,
        json!({"strum":{"spread_ms":7,"variation":0,"direction":"low_to_high","clock":"attacks"}}),
        None,
    )
    .unwrap();
    let stage = &tight["note_effects"]["stages"][0];
    assert_eq!(stage["strum_spread"]["chords"], 4, "{stage}");
    assert_eq!(stage["strum_spread"]["median_ms"], 6.8, "{stage}");
    assert!(heard_as_one(stage), "{stage}");
    let wide = edit(&mut session, clip, json!({"strum":{"spread_ms":24}}), None).unwrap();
    let stage = &wide["note_effects"]["stages"][0];
    assert!(!heard_as_one(stage), "{stage}");
    assert!(
        stage["strum_spread"]["median_ms"].as_f64().unwrap() > 15.0,
        "{stage}"
    );
}

#[test]
fn an_unsuited_technique_is_applied_with_a_warning_and_inspection_lists_what_suits() {
    let (mut session, clip) = fixture();
    let track = session.project().midi_clip(clip).unwrap().0;
    session.rename_track(track, "Piano").unwrap();
    let inspected: Value = serde_json::from_str(
        &session
            .agent_command(
                serde_json::from_value(json!({"action":"inspect_performance","clip":clip.0}))
                    .unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inspected["instrument_family"], "keys");
    let suited = inspected["suited_stages"].as_array().unwrap();
    assert!(suited.contains(&json!("legato")));
    assert!(!suited.contains(&json!("pitch")));

    let pitched = edit(&mut session, clip, json!({"pitch":{"vibrato":0.3}}), None).unwrap();
    assert!(
        pitched["instrument_warning"]
            .as_str()
            .is_some_and(|text| text.contains("pitch")),
        "{pitched}"
    );
    let again = edit(&mut session, clip, json!({"pitch":{"vibrato":0.4}}), None).unwrap();
    assert!(again.get("instrument_warning").is_none(), "{again}");
    let connected = edit(&mut session, clip, json!({"legato":0.5}), None).unwrap();
    assert!(connected.get("instrument_warning").is_none(), "{connected}");
}

#[test]
fn shape_scales_contour_swell_and_accent_together() {
    let (mut session, clip) = fixture();
    edit(
        &mut session,
        clip,
        json!({"contour":0.4,"expression":{"swell":0.2,"accent":-0.2}}),
        None,
    )
    .unwrap();
    let shaped = edit(&mut session, clip, json!({"shape":0.8}), None).unwrap();
    assert_eq!(shaped["settings"]["shape"], 0.8);
    let parts = ShapeParts::of(&session.clip_transforms(clip).unwrap());
    assert_eq!((parts.contour, parts.swell, parts.accent), (0.8, 0.4, -0.4));
    assert!(edit(&mut session, clip, json!({"shape":0.5,"contour":0.1}), None).is_err());
}

#[test]
fn set_performance_batches_presets_and_overrides_across_tracks_in_one_undo_step() {
    let (mut session, lead_clip) = fixture();
    let lead_track = session.project().midi_clip(lead_clip).unwrap().0;
    let piano_track = session.add_default_instrument_track("Piano").unwrap();
    let piano_a = session
        .add_midi_clip(piano_track, "Verse", Ticks::ZERO, Ticks::QUARTER * 4)
        .unwrap();
    let piano_b = session
        .add_midi_clip(
            piano_track,
            "Chorus",
            Ticks::QUARTER * 4,
            Ticks::QUARTER * 4,
        )
        .unwrap();
    let before = session.project().clone();

    let command: Command = serde_json::from_value(json!({
        "action": "set_performance",
        "edits": [
            {"track": piano_track.0, "preset": "piano_pop_comp", "settings": {"legato": 0.4}},
            {"track": lead_track.0, "preset": "lead_guitar"}
        ]
    }))
    .unwrap();
    let text = session.agent_command(command).unwrap();
    let result: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(result["clips_updated"].as_array().unwrap().len(), 3);
    assert_eq!(result["count"], 3);
    assert!(
        session
            .clip_transforms(piano_a)
            .unwrap()
            .iter()
            .any(|s| matches!(s, NoteTransform::Legato { amount } if (*amount - 0.4).abs() < 1e-6))
    );
    assert!(
        session
            .clip_transforms(piano_b)
            .unwrap()
            .iter()
            .any(|s| matches!(s, NoteTransform::Legato { amount } if (*amount - 0.4).abs() < 1e-6))
    );
    assert!(
        session
            .clip_transforms(lead_clip)
            .unwrap()
            .iter()
            .any(|s| matches!(s, NoteTransform::Pitch { .. }))
    );

    session.undo().unwrap();
    assert_eq!(session.project(), &before);
}

#[test]
fn harmonize_arpeggiate_and_note_repeat_round_trip_via_agent_and_freeze() {
    let (mut session, _) = fixture();
    // Set C major harmony with | I | IV | so chord-mode harmoniser has distinct targets per bar.
    let harmony_cmd: Command = serde_json::from_value(json!({
        "action": "edit_harmony",
        "start_bar": 1,
        "bars": 2,
        "key": "C major",
        "chords": "| I | IV |"
    }))
    .unwrap();
    session.agent_command(harmony_cmd).unwrap();

    // 1. Harmonizer on a melodic track (bar 1: G4 on I -> C5; bar 2: C4 on IV -> F4).
    let lead_track = session.add_default_instrument_track("Lead").unwrap();
    let lead_clip = session
        .add_midi_clip(lead_track, "Melody", Ticks::ZERO, Ticks(3840 * 2))
        .unwrap();
    session
        .add_note(lead_clip, Note::new(67, Ticks(0), Ticks(480)))
        .unwrap();
    session
        .add_note(lead_clip, Note::new(60, Ticks(3840), Ticks(480)))
        .unwrap();

    let harm_resp = edit(
        &mut session,
        lead_clip,
        json!({"harmonize": {"mode": "chord", "interval": 3, "velocity": 0.8, "keep_original": true}}),
        None,
    )
    .unwrap();
    assert_eq!(harm_resp["settings"]["harmonize"]["mode"], "chord");
    assert_eq!(harm_resp["settings"]["harmonize"]["interval"], 3);
    assert_eq!(harm_resp["stage_order"], json!(["harmonize"]));

    // Freeze via session and verify the baked notes include the chord-snapped harmony voices.
    let before_freeze = session.project().clone();
    session.freeze_clip_transforms(lead_clip).unwrap();
    let frozen_pitches: Vec<u8> = session
        .project()
        .midi_clip(lead_clip)
        .unwrap()
        .1
        .notes
        .iter()
        .map(|n| n.pitch)
        .collect();
    assert_eq!(frozen_pitches, vec![67, 60, 72, 65]);
    session.undo().unwrap();
    assert_eq!(session.project(), &before_freeze);

    // 2. Arpeggiator on a held triad clip.
    let arp_track = session.add_default_instrument_track("Synth").unwrap();
    let arp_clip = session
        .add_midi_clip(arp_track, "Pad", Ticks::ZERO, Ticks(1920))
        .unwrap();
    for pitch in [60, 64, 67] {
        session
            .add_note(arp_clip, Note::new(pitch, Ticks(0), Ticks(1920)))
            .unwrap();
    }
    let arp_resp = edit(
        &mut session,
        arp_clip,
        json!({"arpeggiate": {"rate": "eighth", "pattern": "up_down", "octaves": 1, "gate": 0.5, "reset": "beat_sync"}}),
        None,
    )
    .unwrap();
    assert_eq!(arp_resp["settings"]["arpeggiate"]["rate"], "eighth");
    assert_eq!(arp_resp["settings"]["arpeggiate"]["pattern"], "up_down");
    let (_, arp_ref) = session.project().midi_clip(arp_clip).unwrap();
    let arp_pitches: Vec<u8> = arp_ref
        .sounding_notes_with_harmony(
            120.0,
            session.project().signatures.clone(),
            Some(session.project().harmony.clone()),
        )
        .map(|n| n.pitch)
        .collect();
    assert_eq!(arp_pitches, vec![60, 64, 67, 64]);

    // 3. Note Repeat on mixed short + long notes (only quarter-note+ is subdivided).
    let repeat_track = session.add_default_instrument_track("Strings").unwrap();
    let repeat_clip = session
        .add_midi_clip(repeat_track, "Tremolo", Ticks::ZERO, Ticks(1920))
        .unwrap();
    session
        .add_note(repeat_clip, Note::new(60, Ticks(0), Ticks(480)))
        .unwrap();
    session
        .add_note(repeat_clip, Note::new(64, Ticks(960), Ticks(960)))
        .unwrap();
    let rep_resp = edit(
        &mut session,
        repeat_clip,
        json!({"note_repeat": {"rate": "sixteenth", "min_length": "quarter", "gate": 0.5, "curve": "crescendo"}}),
        None,
    )
    .unwrap();
    assert_eq!(rep_resp["settings"]["note_repeat"]["rate"], "sixteenth");
    assert_eq!(rep_resp["settings"]["note_repeat"]["curve"], "crescendo");
    let (_, rep_ref) = session.project().midi_clip(repeat_clip).unwrap();
    let rep_notes: Vec<Note> = rep_ref
        .sounding_notes_with_harmony(
            120.0,
            session.project().signatures.clone(),
            Some(session.project().harmony.clone()),
        )
        .collect();
    assert_eq!(rep_notes.len(), 5);
    assert_eq!(rep_notes[0].pitch, 60);
    assert!(rep_notes[1].velocity < rep_notes[4].velocity);

    // 4. Drum track rejects harmonize/arpeggiate but accepts note_repeat.
    let drum_track = session.add_default_drum_track("Drums").unwrap();
    let drum_clip = session
        .add_midi_clip(drum_track, "Fill", Ticks::ZERO, Ticks(1920))
        .unwrap();
    session
        .add_note(drum_clip, Note::new(38, Ticks(0), Ticks(960)))
        .unwrap();
    assert!(
        edit(
            &mut session,
            drum_clip,
            json!({"harmonize": {"interval": 3}}),
            None
        )
        .is_err()
    );
    assert!(
        edit(
            &mut session,
            drum_clip,
            json!({"arpeggiate": {"rate": "sixteenth"}}),
            None
        )
        .is_err()
    );
    let drum_rep = edit(
        &mut session,
        drum_clip,
        json!({"note_repeat": {"rate": "sixteenth", "min_length": "all", "curve": "crescendo"}}),
        None,
    )
    .unwrap();
    assert_eq!(drum_rep["settings"]["note_repeat"]["rate"], "sixteenth");

    // 5. Validation rejects invalid arguments without mutating state, and reset clears stages.
    let before_invalid = session.project().clone();
    for bad in [
        json!({"harmonize": {"interval": 0}}),
        json!({"harmonize": {"interval": 1}}),
        json!({"harmonize": {"interval": 9}}),
        json!({"arpeggiate": {"octaves": 5}}),
        json!({"note_repeat": {"gate": 0.05}}),
    ] {
        assert!(
            edit(&mut session, lead_clip, bad.clone(), None).is_err(),
            "{bad}"
        );
        assert_eq!(session.project(), &before_invalid);
    }

    let cleared = edit(
        &mut session,
        lead_clip,
        json!({"reset": ["harmonize"]}),
        None,
    )
    .unwrap();
    assert!(cleared["settings"]["harmonize"].is_null());
}
