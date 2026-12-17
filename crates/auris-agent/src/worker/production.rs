//! Runtime persistence and trusted tool observations for a conversation's production record.
use super::*;
use auris_session::production_record::{Operation, Phase, Record};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct State {
    history: Option<HistoryGeneration>,
    record: Record,
    document: Value,
    /// The phase whose instructions have already been delivered in this worker's conversation,
    /// so repeated `production_record read` calls do not re-inject multi-kilobyte instructions.
    delivered_instructions: Option<Phase>,
    /// Optional highest phase this worker owns (used when the workshop splits Score, Arrangement
    /// and Mix into separate fresh sessions). Attempting to enter a later phase returns a
    /// concise handoff notice instead of expanding that phase's instructions.
    phase_ceiling: Option<Phase>,
}

/// What introduces the song's style guidance at the end of a phase's instructions. It is read
/// last and says it wins: the general guidance, before it and in the system prompt, was written
/// for songs with a chorus that lifts, and the style is where a jazz head or a lo-fi loop is
/// told otherwise.
const STYLE_HEADING: &str = "\nThis song's style (where it differs from the general guidance, here or in the system prompt, follow it)\n";

/// Appended to a phase's instructions when a dedicated worker owns only that phase.
const PHASE_HANDOFF_NOTE: &str = "\nSession boundary: this worker owns ONLY the current phase. Do not enter the next phase; finish with a short summary once this phase is complete so the host can hand off immediately to the next phase in a fresh session.";

/// The phase instructions and optional style slice for `phase`, matching what `enter_phase` delivers.
pub(crate) fn phase_instructions_text(
    phase: Phase,
    writing_order: Option<auris_session::production_record::WritingOrder>,
    style: &Value,
    hearing: bool,
    capped: bool,
) -> String {
    let mut text = toolbox::composition_workflows::instructions_for(phase, writing_order, hearing);
    if let Some(style) = toolbox::styles::guidance(style, phase) {
        text.push_str(STYLE_HEADING);
        text.push_str(&style);
    }
    if capped {
        text.push_str(PHASE_HANDOFF_NOTE);
    }
    text
}

/// The record as a tool answers with it, with the current phase's instructions when asked for.
///
/// The instructions go on after the record is paged, not inside it: a long record is cut into
/// `read_report` pages, and the one text a model must not miss would otherwise be behind them.
/// Only entering a phase (or the first read of a resumed session) carries them; repeating several
/// kilobytes on every `put` or later `read` wastes context on every subsequent turn.
fn record_view(
    record: &Record,
    document: &Value,
    instructions: bool,
    hearing: bool,
    capped: bool,
) -> Result<Value, String> {
    let text = toolbox::present_domain_report(&record.view(document).to_string())?;
    let mut view: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if instructions && let Some(state) = &record.phase {
        view["phase_instructions"] = phase_instructions_text(
            state.phase,
            state.writing_order,
            &document["style"],
            hearing,
            capped,
        )
        .into();
    }
    Ok(view)
}

/// The phase as the record view states it, with only the checks still unmet.
///
/// What a put or remove answers with: whether the work is done is the one thing the model
/// does not already know after writing a note.
fn unmet_checks(phase: &Value) -> Value {
    if phase.is_null() {
        return Value::Null;
    }
    let checks: Vec<Value> = phase["checks"]
        .as_object()
        .into_iter()
        .flat_map(|by_phase| by_phase.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter(|check| check["met"] == false)
        .cloned()
        .collect();
    json!({"current":phase["current"],"unmet_checks":checks})
}

/// The record saved beside a conversation's history, or an empty one when there is none.
///
/// Under the lock the record's own save renames under, since on Windows that rename fails for
/// as long as another thread has the file open.
fn read_record(path: &Path) -> Result<Record, String> {
    match auris_session::settings::read_published_file(path, 1024 * 1024) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Record::default()),
        Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => {
            Err("Production record exceeds 1 MiB".into())
        }
        Err(e) => Err(e.to_string()),
    }
}

impl Bridge {
    pub(crate) fn bind_production_history(
        &self,
        history: Option<&HistoryGeneration>,
    ) -> Result<(), String> {
        self.0
            .production
            .lock()
            .map_err(|_| "Production record lock failed")?
            .history = history.cloned();
        Ok(())
    }

    fn with_production<T>(
        &self,
        operation: impl FnOnce(&mut State) -> Result<T, String>,
        write: bool,
    ) -> Result<T, String> {
        self.history(|| {
            let mut state = self
                .0
                .production
                .lock()
                .map_err(|_| "Production record lock failed")?;
            let binding = state.history.clone();
            let _file_lock = binding
                .as_ref()
                .map(|h| history_file_lock(&h.path))
                .transpose()?;
            if let Some(history) = &binding {
                if read_history_generation(&history.path)? != history.generation {
                    return Err("Conversation was reset; production record is stale".into());
                }
                state.record = read_record(&history.path.with_extension("production.json"))?;
            }
            let result = operation(&mut state)?;
            if write && let Some(history) = binding {
                let bytes = serde_json::to_vec(&state.record).map_err(|e| e.to_string())?;
                auris_session::settings::write_config_bytes(
                    &history.path.with_extension("production.json"),
                    &bytes,
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(result)
        })
    }

    pub(crate) fn production_record(&self, operation: Operation) -> Result<Value, String> {
        let write = !matches!(operation, Operation::Read);
        let entering = matches!(operation, Operation::EnterPhase { .. });
        let reading = matches!(operation, Operation::Read);
        // A note the model has just written is not news to it: put and remove answer with
        // what they did and where the phase stands, not the record they changed. The whole
        // record on every put cost several kilobytes each, three hundred times in the logs.
        let acknowledged = match &operation {
            Operation::Put { entry } => Some(json!({"stored":entry.key})),
            Operation::Remove { key } => Some(json!({"removed":key})),
            _ => None,
        };
        let hearing = self.hearing();
        self.with_production(
            |state| {
                if !state.document["revision"].is_string() {
                    return Err(
                        "Call inspect_project before reading or updating production_record".into(),
                    );
                }
                if let Operation::EnterPhase { phase, .. } = &operation
                    && let Some(ceiling) = state.phase_ceiling
                    && *phase > ceiling
                {
                    return Ok(json!({
                        "handoff": true,
                        "current_phase": ceiling,
                        "requested_phase": phase,
                        "message": "This worker owns only the current phase. End your turn now with a brief summary so the host can hand off immediately to the next phase in a fresh session."
                    }));
                }
                state
                    .record
                    .update_with_document(operation, &state.document)?;
                if let Some(mut answer) = acknowledged {
                    // Read from the unpaged view: a long record pages the phase away.
                    answer["entries"] = state.record.entries.len().into();
                    answer["phase"] = unmet_checks(&state.record.view(&state.document)["phase"]);
                    answer["next"] = "production_record read shows the whole record.".into();
                    return Ok(answer);
                }
                let current_phase = state.record.phase.as_ref().map(|p| p.phase);
                let send_instructions = entering
                    || (reading
                        && current_phase.is_some()
                        && state.delivered_instructions != current_phase);
                let capped = state
                    .phase_ceiling
                    .is_some_and(|ceiling| current_phase == Some(ceiling) && ceiling < Phase::Mix);
                let mut view =
                    record_view(&state.record, &state.document, send_instructions, hearing, capped)?;
                if send_instructions {
                    state.delivered_instructions = current_phase;
                }
                view["persistence"] = json!(if state.history.is_some() {
                    "conversation"
                } else {
                    "worker_lifetime"
                });
                Ok(view)
            },
            write,
        )
    }

    /// The record as it stands, for a host that keeps it beside the document it describes.
    pub(crate) fn production_snapshot(&self) -> Result<Record, String> {
        self.with_production(|state| Ok(state.record.clone()), false)
    }

    /// Start from a record a host kept, before the model's first turn.
    pub(crate) fn seed_production(&self, record: Record) -> Result<(), String> {
        self.with_production(
            |state| {
                state.record = record;
                Ok(())
            },
            false,
        )
    }

    /// Pre-seed the live document snapshot and mark the current phase's instructions delivered
    /// when a phase worker's opening prompt already carries both.
    pub(crate) fn seed_phase_context(
        &self,
        document: Value,
        delivered: Option<Phase>,
        ceiling: Option<Phase>,
    ) -> Result<(), String> {
        self.with_production(
            |state| {
                state.document = document;
                state.delivered_instructions = delivered;
                state.phase_ceiling = ceiling;
                Ok(())
            },
            false,
        )
    }

    /// What the phase in force keeps fixed, for the owner to hold an edit to.
    pub(crate) fn phase_lock(&self) -> Result<Option<auris_session::phase::Lock>, String> {
        self.with_production(|state| Ok(state.record.lock()), false)
    }

    pub(crate) fn inspected_production_document(&self, document: &mut Value) -> Result<(), String> {
        let view = self.with_production(
            |state| {
                state.document = document.clone();
                record_view(&state.record, &state.document, false, false, false)
            },
            false,
        )?;
        // Per-bar digests are for the record to compare, not for the model to read: several
        // kilobytes of hex in every inspection would crowd out what the model needs.
        if let Some(facts) = document["phase_facts"].as_object_mut() {
            facts.remove("score_bars");
        }
        document["production_record"] = view;
        Ok(())
    }

    /// Keep the inspected document's style current after an edit that chose one, so the next
    /// phase instructions follow it without the model having to inspect the project again.
    pub(crate) fn observed_style(&self, style: Value) -> Result<(), String> {
        self.with_production(
            |state| {
                if state.document.is_object() {
                    state.document["style"] = style;
                }
                Ok(())
            },
            false,
        )
    }

    pub(crate) fn observe_production(
        &self,
        tool: &str,
        revision: u64,
        identity: Option<(&str, &str)>,
        range: Option<(u64, u64)>,
        track: Option<u64>,
        result: Value,
    ) -> Result<(), String> {
        self.with_production(
            |state| {
                if let Some((content_revision, instance)) =
                    identity.filter(|(rev, inst)| !rev.is_empty() && !inst.is_empty())
                {
                    state.record.observe_with_identity(
                        content_revision,
                        instance,
                        revision,
                        tool,
                        range,
                        track,
                        result,
                    );
                } else {
                    state
                        .record
                        .observe(&state.document, tool, revision, range, track, result);
                }
                Ok(())
            },
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_succeeds_while_another_thread_reads_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.production.json");
        let read = path.clone();
        let bytes = serde_json::to_vec(&Record::default()).unwrap();
        crate::tests::assert_writes_survive_a_reader(
            move || read_record(&read).map(drop),
            |_| {
                auris_session::settings::write_config_bytes(&path, &bytes)
                    .map_err(|e| e.to_string())
            },
        );
    }
    #[test]
    fn the_phase_instructions_end_with_the_documents_style() {
        let mut record = Record::default();
        record
            .update(
                serde_json::from_value(
                    json!({"kind":"enter_phase","phase":"score","reason":"start"}),
                )
                .unwrap(),
            )
            .unwrap();
        let styled = json!({"revision":"r","style":{"genre":"jazz","usage":"loop_bgm"}});
        let text = record_view(&record, &styled, true, false, false).unwrap()["phase_instructions"]
            .as_str()
            .unwrap()
            .to_owned();
        let style = text.split_once(STYLE_HEADING).unwrap().1;
        assert!(style.starts_with("Genre: Jazz."), "{style}");
        assert!(
            style.contains(
                "
Usage: Loop background music."
            ),
            "{style}"
        );
        let plain = record_view(&record, &json!({"revision":"r"}), true, false, false).unwrap();
        assert!(
            !plain["phase_instructions"]
                .as_str()
                .unwrap()
                .contains("This song's style")
        );
        assert!(
            !plain["phase_instructions"]
                .as_str()
                .unwrap()
                .contains("Listening pass")
        );
        let hearing = record_view(&record, &json!({"revision":"r"}), true, true, false).unwrap();
        assert!(
            hearing["phase_instructions"]
                .as_str()
                .unwrap()
                .contains("Listening pass")
        );
    }

    #[test]
    fn large_records_use_bounded_report_pages_without_dropping_stored_context() {
        let mut record = Record::default();
        for index in 0..12 {
            record
                .update(
                    serde_json::from_value(json!({"kind":"put","entry":{
                "key":format!("decision_{index}"),"category":"decision","source":"agent_assumption",
                "basis":"explicit development choice","text":"x".repeat(1024)}}))
                    .unwrap(),
                )
                .unwrap();
        }
        let view = record_view(&record, &json!({"revision":"today"}), false, false, false).unwrap();
        assert!(view["report_id"].is_string());
        assert!(view.to_string().len() <= 8192);
        assert_eq!(record.entries.len(), 12);

        // The phase's instructions arrive whole beside a paged record, never inside its pages.
        record
            .update(serde_json::from_value(json!({"kind":"set_roles","foreground":[1]})).unwrap())
            .unwrap();
        record
            .update(
                serde_json::from_value(
                    json!({"kind":"enter_phase","phase":"arrangement","reason":"dress it"}),
                )
                .unwrap(),
            )
            .unwrap();
        let view = record_view(&record, &json!({"revision":"today"}), true, false, false).unwrap();
        assert!(view["report_id"].is_string());
        let instructions = view["phase_instructions"].as_str().unwrap();
        assert!(instructions.starts_with("Arrangement phase"));
        assert!(instructions.contains("Techniques"));
        let quiet =
            record_view(&record, &json!({"revision":"today"}), false, false, false).unwrap();
        assert!(quiet.get("phase_instructions").is_none());
    }
    #[test]
    fn a_put_answers_with_its_key_and_the_unmet_checks_not_the_record() {
        let (bridge, _, _) = test_bridge();
        bridge
            .inspected_production_document(&mut json!({"revision":"one"}))
            .unwrap();
        bridge
            .production_record(Operation::EnterPhase {
                phase: auris_session::production_record::Phase::Score,
                reason: "new song".into(),
                writing_order: None,
            })
            .unwrap();
        let put = |key: &str| {
            bridge
                .production_record(
                    serde_json::from_value(json!({"kind":"put","entry":{
                "key":key,"category":"motif","source":"agent_assumption","basis":"opening phrase",
                "text":"keep the rising third"}}))
                    .unwrap(),
                )
                .unwrap()
        };
        put("motif");
        let answer = put("hook");
        assert_eq!(answer["stored"], "hook");
        assert_eq!(answer["entries"], 2);
        assert_eq!(answer["phase"]["current"], "score");
        let unmet = answer["phase"]["unmet_checks"].as_array().unwrap();
        assert!(!unmet.is_empty());
        assert!(unmet.iter().all(|check| check["met"] == false));
        // The record itself, and the phase instructions, stay behind read.
        assert!(answer.get("evidence").is_none() && answer.get("coverage").is_none());
        assert!(answer.get("phase_instructions").is_none());
        let removed = bridge
            .production_record(Operation::Remove { key: "hook".into() })
            .unwrap();
        assert_eq!(
            (removed["removed"].as_str(), removed["entries"].as_u64()),
            (Some("hook"), Some(1))
        );
        assert_eq!(
            bridge.production_record(Operation::Read).unwrap()["entries"][0]["entry"]["key"],
            "motif"
        );
    }

    #[test]
    fn records_resume_and_reset_rejects_a_late_writer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("memory.json");
        let (_, generation) = HistoryGeneration::load(&path, false).unwrap();
        let (bridge, _, _) = test_bridge();
        bridge.bind_production_history(Some(&generation)).unwrap();
        bridge
            .inspected_production_document(&mut json!({"revision":"one"}))
            .unwrap();
        bridge.production_record(serde_json::from_value(json!({"kind":"put","entry":{
            "key":"motif","category":"motif","source":"agent_assumption","basis":"opening phrase","text":"keep the rising third"}})).unwrap()).unwrap();
        bridge
            .production_record(Operation::EnterPhase {
                phase: auris_session::production_record::Phase::Score,
                reason: "new song".into(),
                writing_order: Some(auris_session::production_record::WritingOrder::MelodyFirst),
            })
            .unwrap();
        let (resumed, _, _) = test_bridge();
        resumed.bind_production_history(Some(&generation)).unwrap();
        resumed
            .inspected_production_document(&mut json!({"revision":"two"}))
            .unwrap();
        assert_eq!(
            resumed.production_record(Operation::Read).unwrap()["entries"][0]["entry"]["text"],
            "keep the rising third"
        );
        assert_eq!(
            resumed.production_record(Operation::Read).unwrap()["phase"]["current"],
            "score"
        );
        assert_eq!(
            resumed.production_record(Operation::Read).unwrap()["phase"]["writing_order"],
            "melody_first"
        );
        clear_history(&path).unwrap();
        assert!(
            bridge
                .production_record(Operation::Remove {
                    key: "motif".into()
                })
                .is_err()
        );
        assert!(!path.with_extension("production.json").exists());
    }
}
