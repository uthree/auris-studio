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

use auris_session::{Session, agent_policy::Operation, execution_trace::PermissionOrigin};

pub(crate) fn origin(event: &Value) -> PermissionOrigin {
    event
        .get("origin")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_else(|| PermissionOrigin::Independent {
            source: "legacy_transport".into(),
        })
}

pub(crate) fn trace_permission(
    session: &Session,
    id: u64,
    origin: PermissionOrigin,
    tool: &str,
    args: &Value,
) {
    let operation = Operation::parse(tool, args)
        .map(|op| op.name)
        .unwrap_or_else(|_| tool.to_owned());
    let _ = session.record_permission_request(id, origin, &operation);
}

pub(crate) fn trace_tool(session: &Session, id: &str, tool: &str, ok: Option<bool>) {
    if let Some(ok) = ok {
        let _ = session.record_execution_outcome(id, tool, if ok { "success" } else { "failed" });
    } else {
        let _ = session.record_execution_call(id, tool);
    }
}
