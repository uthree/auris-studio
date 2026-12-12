//! Condensed values for the live approval card. Never change the approved command.
use serde_json::Value;

/// Spell out every target, including the middle of a long set of backing parts.
pub(super) fn accompaniment(operation: &Value) -> Option<String> {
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

pub(super) fn performance(settings: &Value) -> Option<String> {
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
    fn prune(value: &mut Value) {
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

pub(super) fn mixer(operation: &Value) -> Option<String> {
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
pub(super) fn arrangement(operation: &Value) -> Option<String> {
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
