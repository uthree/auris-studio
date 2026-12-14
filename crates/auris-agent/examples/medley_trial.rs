//! Asks the workshop for a medley or a mashup of existing projects, headless: the trial that
//! the attached-project path has no logged theme to repeat.
//!
//! ```text
//! cargo run --release -p auris-agent --example medley_trial -- <output folder> <request> [title=]<project.auris>...
//! ```
//!
//! A project is titled by its file name, as an attachment is; `title=` before the path names it
//! instead, which a workshop candidate, saved as `song.auris`, needs.
//!
//! The projects are taken in as a message's attachments would be: each is copied to
//! `<output>/workshop/inputs/<id>`, and its outline reaches the director with the request. The
//! director is asked for the round, and its first direction is composed into the candidate
//! folder after the inputs, `<output>/workshop/<inputs + 1>`, which receives
//! `composer-log.jsonl`, `song/song.auris` and `direction.json` as a workshop candidate would.
//! `AURIS_TRIAL_BACKEND`, `AURIS_TRIAL_MODEL` and `AURIS_TRIAL_EFFORT` choose the model as they
//! do for `workshop_trial`.
//!
//! When it finishes, `joins.json` beside the song counts the composer's `source_material` calls
//! and their failures, lists every excerpt placed (which bars of which input, landing where),
//! and gives the finished song's sections, so a reader sees what was taken, what was written
//! between, and how long it came out.

use std::path::{Path, PathBuf};

use auris_agent::workshop::{Guidance, compose_trial, direct_trial, input_reference};
use auris_session::workshop::{Document, Message, Store};
use auris_session::{Session, SessionOptions, Settings};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let usage = "usage: medley_trial <output folder> <request> [title=]<project.auris>...";
    let mut args = std::env::args().skip(1);
    let output = PathBuf::from(args.next().ok_or(usage)?);
    let request = args.next().ok_or(usage)?;
    let projects: Vec<(Option<String>, PathBuf)> = args
        .map(|arg| match arg.split_once('=') {
            Some((title, path)) if !title.contains(['/', '\\']) => {
                (Some(title.to_owned()), PathBuf::from(path))
            }
            _ => (None, PathBuf::from(arg)),
        })
        .collect();
    if projects.is_empty() {
        return Err(usage.into());
    }
    if output.exists() {
        return Err(format!("{} exists; choose a new folder", output.display()).into());
    }
    std::fs::create_dir_all(&output)?;
    let store = Store::new(output.clone());
    let mut document = Document::default();
    for (index, (title, project)) in projects.iter().enumerate() {
        let id = index as u64 + 1;
        let options = SessionOptions::headless()
            .with_shipped_fonts(true)
            .with_shipped_dictionary(true);
        let mut input = store.capture_input(id, 0, project, options)?;
        if let Some(title) = title {
            input.title = title.clone();
        }
        eprintln!("input {id}: {} ({})", input.title, project.display());
        document.inputs.push(input);
    }
    document.next_id = document.inputs.len() as u64;
    document.messages.push(Message {
        choices: None,
        user: true,
        text: request,
        references: document.inputs.iter().map(input_reference).collect(),
        attachments: Vec::new(),
    });
    let settings = Settings::load();
    let mut prefs = settings.agent.clone();
    if let Ok(backend) = std::env::var("AURIS_TRIAL_BACKEND") {
        prefs.backend = backend;
    }
    if let Ok(model) = std::env::var("AURIS_TRIAL_MODEL") {
        prefs.model = model;
    }
    if let Ok(effort) = std::env::var("AURIS_TRIAL_EFFORT") {
        prefs.effort = serde_json::from_value(serde_json::json!(effort))
            .map_err(|e| format!("unknown AURIS_TRIAL_EFFORT {effort}: {e}"))?;
    }
    eprintln!("asking the director with {} {}", prefs.backend, prefs.model);
    let mut directions = direct_trial(&document, prefs.clone(), &settings)?;
    if directions.is_empty() {
        return Err("the director proposed no direction".into());
    }
    let direction = directions.remove(0);
    eprintln!("{}", serde_json::to_string_pretty(&direction)?);
    // Where the workshop keeps candidate 1, beside the inputs the composer loads.
    let folder = store.candidate_path(document.next_id + 1);
    let started = std::time::Instant::now();
    compose_trial(
        direction.clone(),
        Guidance::Full,
        &document,
        prefs,
        settings,
        folder.clone(),
        None,
        |line| eprintln!("[{:>5.0}s] {line}", started.elapsed().as_secs_f64()),
    )?;
    eprintln!("finished in {:.0}s", started.elapsed().as_secs_f64());
    std::fs::write(
        folder.join("direction.json"),
        serde_json::to_string_pretty(&direction)?,
    )?;
    let joins = joins(&folder)?;
    eprintln!("{}", serde_json::to_string_pretty(&joins)?);
    std::fs::write(
        folder.join("joins.json"),
        serde_json::to_string_pretty(&joins)?,
    )?;
    Ok(())
}

/// What the composer took from the inputs and what came of it, from its log and the score.
fn joins(folder: &Path) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let log = std::fs::read_to_string(folder.join("composer-log.jsonl")).unwrap_or_default();
    let entries: Vec<serde_json::Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    // A call names its operation; its result, matched by id, says whether it held.
    let mut operations = std::collections::BTreeMap::new();
    for entry in &entries {
        if entry["kind"] == "call" && entry["tool"] == "source_material" {
            let operation = entry["args"]["operation"]["kind"]
                .as_str()
                .unwrap_or("?")
                .to_owned();
            operations.insert(
                entry["id"].as_str().unwrap_or_default().to_owned(),
                operation,
            );
        }
    }
    let mut calls = serde_json::Map::new();
    let mut placed = Vec::new();
    for entry in &entries {
        if entry["kind"] != "result" {
            continue;
        }
        let Some(operation) = entry["id"].as_str().and_then(|id| operations.get(id)) else {
            continue;
        };
        let ok = entry["ok"] == true;
        let tally = calls
            .entry(operation.clone())
            .or_insert(serde_json::json!({"ok": 0, "failed": 0}));
        let key = if ok { "ok" } else { "failed" };
        tally[key] = serde_json::json!(tally[key].as_u64().unwrap_or(0) + 1);
        if operation == "place" && ok {
            let report: serde_json::Value =
                serde_json::from_str(entry["text"].as_str().unwrap_or("null"))?;
            placed.push(serde_json::json!({
                "source": report["from_source"]["source"],
                "source_bars": [report["from_source"]["start_bar"], report["from_source"]["bars"]],
                "at_bar": report["start_bar"],
                "tracks": report["placed"].as_array().map_or(0, Vec::len),
                "resing": report["resing"],
                "skipped": report["skipped"],
                "unused_into": report["unused_into"],
            }));
        }
    }
    let mut session = Session::new(SessionOptions::headless())?;
    session.open(&folder.join("song/song.auris"))?;
    let outline = auris_session::source_material::outline(session.project());
    let sections: Vec<_> = outline["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|section| {
            serde_json::json!({"start_bar": section["start_bar"], "bars": section["bars"],
                "section": section["section"], "key": section["key"], "bpm": section["bpm"]})
        })
        .collect();
    Ok(serde_json::json!({
        "source_material_calls": calls,
        "placed": placed,
        "song": {"bars": outline["bars"], "seconds": outline["seconds"], "sections": sections},
    }))
}
