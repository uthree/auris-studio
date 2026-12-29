//! Diagnostics for rejected Responses requests. Only counts and closed vocabulary
//! labels may cross into the issue log. Never retain request data or identifiers.
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
pub(super) struct Shape {
    bytes: usize,
    items: usize,
    tools: usize,
    calls: usize,
    outputs: usize,
    missing_ids: usize,
    duplicate_calls: usize,
    duplicate_outputs: usize,
    orphan_outputs: usize,
    pending_calls: usize,
    duplicate_items: usize,
    invalid_arguments: usize,
    reasoning: usize,
    encrypted: usize,
    max_output_bytes: usize,
    images: usize,
    first_anomaly: Option<usize>,
}

impl Shape {
    pub(super) fn new(body: &Value, bytes: usize) -> Self {
        let mut data = Self {
            bytes,
            tools: body["tools"][0]["tools"].as_array().map_or(0, Vec::len),
            ..Default::default()
        };
        let mut calls = HashSet::new();
        let mut pending = HashSet::new();
        let mut outputs = HashSet::new();
        let mut ids = HashSet::new();
        for (i, item) in body["input"].as_array().into_iter().flatten().enumerate() {
            data.items += 1;
            if let Some(id) = item["id"].as_str()
                && !ids.insert(id)
            {
                data.duplicate_items += 1;
                data.first_anomaly.get_or_insert(i);
            }
            let output = &item["output"];
            for field in [&item["content"], output] {
                for part in field.as_array().into_iter().flatten() {
                    data.images += usize::from(part["type"] == "input_image");
                }
            }
            let is_call = item["type"] == "function_call";
            if is_call {
                data.calls += 1;
                if !item["arguments"]
                    .as_str()
                    .is_some_and(|s| serde_json::from_str::<serde::de::IgnoredAny>(s).is_ok())
                {
                    data.invalid_arguments += 1;
                    data.first_anomaly.get_or_insert(i);
                }
            } else if item["type"] == "function_call_output" {
                data.outputs += 1;
                let size = output.as_str().map_or_else(
                    || {
                        output
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|p| p["text"].as_str().map_or(0, str::len))
                            .sum()
                    },
                    str::len,
                );
                data.max_output_bytes = data.max_output_bytes.max(size);
            } else {
                if item["type"] == "reasoning" {
                    data.reasoning += 1;
                    data.encrypted += usize::from(item["encrypted_content"].is_string());
                }
                continue;
            }
            let Some(id) = item["call_id"].as_str().filter(|id| !id.is_empty()) else {
                data.missing_ids += 1;
                data.first_anomaly.get_or_insert(i);
                continue;
            };
            if is_call {
                if !calls.insert(id) {
                    data.duplicate_calls += 1;
                    data.first_anomaly.get_or_insert(i);
                }
                pending.insert(id);
            } else if !outputs.insert(id) {
                data.duplicate_outputs += 1;
                data.first_anomaly.get_or_insert(i);
            } else if !pending.remove(id) {
                data.orphan_outputs += 1;
                data.first_anomaly.get_or_insert(i);
            }
        }
        data.pending_calls = pending.len();
        data
    }
    pub(super) fn report(&self, status: u16) {
        log::warn!(
            "ChatGPT rejected HTTP {status} bytes={} items={} tools={} calls={} outputs={} reasoning={} encrypted={} images={} max_output_text_bytes={}",
            self.bytes,
            self.items,
            self.tools,
            self.calls,
            self.outputs,
            self.reasoning,
            self.encrypted,
            self.images,
            self.max_output_bytes
        );
        log::warn!(
            "ChatGPT history missing_ids={} pending_calls={} orphan_outputs={} duplicate_calls={} duplicate_outputs={} duplicate_items={} invalid_arguments={} first_anomaly={:?}",
            self.missing_ids,
            self.pending_calls,
            self.orphan_outputs,
            self.duplicate_calls,
            self.duplicate_outputs,
            self.duplicate_items,
            self.invalid_arguments,
            self.first_anomaly
        );
    }
}

// Map only known API fields and plausible array offsets. Unknown suffixes can
// contain arbitrary user-defined schema keys, so stop at the first unknown part.
fn parameter(raw: &str) -> String {
    let mut path = String::new();
    for part in raw.split(['[', ']', '.']).filter(|s| !s.is_empty()).take(8) {
        if !path.is_empty() && part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit()) {
            path.push_str(&format!("[{part}]"));
        } else {
            if !path.is_empty() {
                path.push('.');
            }
            if !matches!(
                part,
                "input"
                    | "tools"
                    | "parameters"
                    | "name"
                    | "namespace"
                    | "id"
                    | "call_id"
                    | "output"
                    | "arguments"
                    | "type"
                    | "content"
                    | "role"
                    | "text"
                    | "encrypted_content"
                    | "reasoning"
                    | "effort"
                    | "model"
                    | "tool_choice"
                    | "instructions"
                    | "image_url"
                    | "file_id"
                    | "summary"
                    | "store"
                    | "stream"
                    | "properties"
                    | "required"
            ) {
                path.push_str("other");
                break;
            }
            path.push_str(part);
        }
    }
    if path.is_empty() { "none".into() } else { path }
}

pub(super) fn hint(message: &str) -> &'static str {
    let lower = message
        .chars()
        .take(2048)
        .collect::<String>()
        .to_ascii_lowercase();
    let has = |s: &str| lower.contains(s);
    if has("no tool output")
        || has("missing tool output")
        || has("did not have a response")
        || has("without a tool output")
    {
        "missing_output"
    } else if has("no tool call")
        || has("no matching tool")
        || has("no function call")
        || has("no matching function call")
    {
        "missing_call"
    } else if has("duplicate") || has("already exists") || has("already been used") {
        "duplicate"
    } else if has("context length") || has("context window") || has("too many tokens") {
        "context"
    } else if has("too long") || has("too large") || has("maximum length") || has("maximum allowed")
    {
        "size"
    } else if has("encrypted") {
        "encrypted"
    } else if has("required subsequent") || has("followed by") || has("preceded by") {
        "item_order"
    } else if has("reasoning") {
        "reasoning"
    } else if has("schema") {
        "schema"
    } else if has("namespace") {
        "namespace"
    } else if has("image") {
        "image"
    } else if has("call_id") || has("function_call") || has("tool call") {
        "tool_history"
    } else if has("unsupported") || has("not supported") {
        "unsupported"
    } else if has("required") || has("missing") {
        "required"
    } else if has("invalid json") {
        "json"
    } else {
        "unknown"
    }
}

pub(super) fn rejection(detail: &Value, code: Option<&str>) -> String {
    let category = match code {
        Some("string_above_max_length") => "string_limit",
        Some("array_above_max_length") => "array_limit",
        Some("invalid_prompt") => "invalid_prompt",
        Some("invalid_encrypted_content") => "encrypted",
        Some("invalid_image") => "image",
        Some("invalid_json") => "json",
        Some(other) => super::rejection_reason(other).unwrap_or("other"),
        None => "none",
    };
    let path = parameter(detail["param"].as_str().unwrap_or_default());
    let cause = hint(detail["message"].as_str().unwrap_or_default());
    format!("category={category} field={path} hint={cause}")
}

pub(super) fn report(body: &Value) {
    let detail = body
        .pointer("/response/error")
        .or_else(|| body.get("error"))
        .unwrap_or(body);
    log::warn!(
        "ChatGPT provider {}",
        rejection(detail, detail["code"].as_str())
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn diagnoses_parallel_history_without_exposing_it() {
        let mut body = json!({"input":[
            {"type":"function_call","call_id":"private-a","arguments":"{}"},
            {"type":"function_call","call_id":"private-b","arguments":"{}"},
            {"type":"function_call_output","call_id":"private-b","output":"private content"},
            {"type":"function_call_output","call_id":"private-a","output":[{"type":"input_image","image_url":"private"}]}
        ]});
        let good = Shape::new(&body, 123);
        assert_eq!(
            (
                good.pending_calls,
                good.orphan_outputs,
                good.images,
                good.max_output_bytes
            ),
            (0, 0, 1, 15)
        );
        assert_eq!(good.first_anomaly, None);
        let items = body["input"].as_array_mut().unwrap();
        items.push(items[3].clone());
        items.push(json!({"type":"function_call_output","call_id":"unknown"}));
        items.push(json!({"type":"function_call","arguments":"{","call_id":"private-c"}));
        let bad = Shape::new(&body, 300);
        assert_eq!(
            (
                bad.duplicate_outputs,
                bad.orphan_outputs,
                bad.pending_calls,
                bad.invalid_arguments
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(bad.first_anomaly, Some(4));
        assert!(!format!("{bad:?}").contains("private"));
    }
    #[test]
    fn never_prints_provider_strings() {
        let detail = json!({"param":"input[23].output.secret","message":"No tool call found for function call output with call_id private"});
        assert_eq!(
            rejection(&detail, Some("private")),
            "category=other field=input[23].output.other hint=missing_call"
        );
        assert_eq!(
            parameter("tools[0].tools[3].parameters"),
            "tools[0].tools[3].parameters"
        );
        assert_eq!(hint("Item with id abc is a duplicate"), "duplicate");
        assert_eq!(parameter("private"), "other");
        assert_eq!(
            hint("function call without a tool output"),
            "missing_output"
        );
        assert_eq!(hint("no matching function call"), "missing_call");
        assert_eq!(
            hint("reasoning item must be followed by another item"),
            "item_order"
        );
        assert_eq!(hint("private"), "unknown");
    }
}
