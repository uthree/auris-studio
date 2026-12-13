//! Smaller model-facing reads. The host still receives and records the original result.
use serde_json::{Value, json};

pub(super) fn supports(name: &str) -> bool {
    matches!(
        name,
        "inspect_project" | "mixer_graph" | "lint_project" | "inspect_audio" | "read_notes"
    )
}

pub(super) fn is_read(name: &str, args: &Value) -> bool {
    match name {
        "mixer_graph" => matches!(
            args["operation"]["action"].as_str(),
            Some("read" | "parameters")
        ),
        _ => supports(name),
    }
}

// Keep revision, IDs, paging and all values. Only pack homogeneous rows.
fn pack(value: &mut Value) {
    let Some(rows) = value.as_array() else { return };
    let Some(first) = rows.first().and_then(Value::as_object) else {
        return;
    };
    if rows.len() < 3
        || first.is_empty()
        || !rows.iter().all(|row| {
            row.as_object().is_some_and(|fields| {
                fields.len() == first.len() && first.keys().all(|key| fields.contains_key(key))
            })
        })
    {
        return;
    }
    let columns: Vec<_> = first.keys().collect();
    let data: Vec<Vec<_>> = rows
        .iter()
        .map(|row| columns.iter().map(|key| &row[*key]).collect())
        .collect();
    *value = json!({"columns":columns,"rows":data});
}

fn summarize(name: &str, value: &mut Value) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    match name {
        "inspect_project" => {
            for key in ["lyrics", "comments"] {
                fields.remove(key);
            }
            if let Some(tracks) = fields.get_mut("tracks").and_then(Value::as_array_mut) {
                for track in tracks {
                    if let Some(clips) = track.get_mut("clips") {
                        pack(clips);
                    }
                }
            }
        }
        "lint_project" => {
            if let Some(rows) = fields.get_mut("diagnostics").and_then(Value::as_array_mut) {
                let mut seen = std::collections::BTreeSet::new();
                rows.retain(|row| {
                    let Some(rule) = row["rule"].as_str() else {
                        return true;
                    };
                    let severity = row["severity"].as_str().unwrap_or_default();
                    !matches!(severity, "warning" | "info")
                        || seen.insert((
                            rule.to_owned(),
                            severity.to_owned(),
                            row["track"].to_string(),
                        ))
                });
                let shown = rows.len();
                fields.insert("shown".into(), json!(shown));
            }
        }
        "read_notes" => {
            if let Some(clips) = fields.get_mut("clips").and_then(Value::as_array_mut) {
                for clip in clips {
                    if let Some(notes) = clip.get_mut("notes") {
                        pack(notes);
                    }
                }
            }
        }
        "mixer_graph" => {
            for key in ["parameters", "nodes", "edges", "outputs"] {
                if let Some(rows) = fields.get_mut(key) {
                    pack(rows);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn present(name: &str, text: String, compact: bool) -> String {
    if !compact {
        return text;
    }
    if name == "inspect_audio" {
        // Keep the measurements, image legend and caveats. Omit the dense frequency axis.
        if let Some((head, tail)) = text.split_once("\nMel centre frequencies")
            && let Some((_, notes)) = tail.split_once('\n')
        {
            return format!("{head}\nFrequency list omitted (full_response=true).\n{notes}");
        }
        return text;
    }
    let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
        return text;
    };
    if value.get("report_id").is_some() || !value.is_object() {
        return text;
    }
    summarize(name, &mut value);
    value["compact"] = json!("Full detail: full_response=true");
    let brief = value.to_string();
    if brief.len() < text.len() {
        brief
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_preserve_errors() {
        let mut lint = json!({"diagnostics":[
            {"rule":"pitch","severity":"info","track":1},
            {"rule":"pitch","severity":"info","track":1},
            {"rule":"pitch","severity":"error","track":1},
            {"rule":"pitch","severity":"error","track":1}
        ]});
        summarize("lint_project", &mut lint);
        assert_eq!(lint["shown"], 3);
    }

    #[test]
    fn selectable_reads_keep_revisions_and_original_text() {
        let notes: Vec<_> = (0..20)
            .map(|i| json!({"pitch":60,"timeline_index":i,"velocity":0.8}))
            .collect();
        let text = json!({"revision":"r","clips":[{"clip":7,"notes":notes}]}).to_string();
        assert_eq!(present("read_notes", text.clone(), false), text);
        let brief = present("read_notes", text.clone(), true);
        assert!(brief.len() < text.len());
        let parsed: Value = serde_json::from_str(&brief).unwrap();
        assert_eq!(parsed["revision"], "r");
        assert_eq!(
            parsed["clips"][0]["notes"]["rows"]
                .as_array()
                .unwrap()
                .len(),
            20
        );
        assert!(!is_read(
            "mixer_graph",
            &json!({"operation":{"action":"set_parameter"}})
        ));
        assert!(!is_read(
            "production_record",
            &json!({"operation":{"kind":"add"}})
        ));
    }
}
