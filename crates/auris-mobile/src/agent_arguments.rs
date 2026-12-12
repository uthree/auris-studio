//! Condensed values for the live approval card. Never change the approved command.
use serde_json::Value;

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

#[cfg(test)]
mod tests {
    use super::*;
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
