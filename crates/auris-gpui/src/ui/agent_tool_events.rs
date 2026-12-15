//! Tool event fields shared by both conversation panels.
use serde_json::Value;

pub(crate) fn call_id(event: &Value, name: &str) -> String {
    event["call_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("legacy:{name}"))
}

pub(crate) fn arguments(event: &Value) -> String {
    let Some(raw) = event.get("args") else {
        return String::new();
    };
    let parsed = raw
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    serde_json::to_string_pretty(parsed.as_ref().unwrap_or(raw)).unwrap_or_default()
}
