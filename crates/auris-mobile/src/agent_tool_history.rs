//! Match worker results without duplicating Android's richer local edit cards.
use crate::agent_tool_events::{arguments, call_id};
use auris_session::conversations::ConversationContent;
use serde_json::Value;
use std::collections::HashMap;

/// Observe wire events before policy or local history deduplication. The session
/// owns consent, retention, and cancellation of unresolved identities.
pub(crate) fn trace(session: &auris_session::Session, event: &Value) {
    use crate::agent_tool_events::{origin, trace_permission, trace_tool};
    let tool = event["tool"].as_str().unwrap_or_default();
    match event["event"].as_str() {
        Some("call" | "trace_call") => trace_tool(session, &call_id(event, tool), tool, None),
        Some("result" | "trace_result") => trace_tool(
            session,
            &call_id(event, tool),
            tool,
            Some(event["ok"] == true),
        ),
        Some("permission") => {
            if let Some(id) = event["id"].as_u64() {
                trace_permission(session, id, origin(event), tool, &event["args"]);
            }
        }
        Some("ended" | "error") => session.cancel_execution_calls(),
        _ => {}
    }
}

#[derive(Default)]
pub(crate) struct ToolHistory {
    calls: HashMap<String, (String, String)>,
    completed: usize,
    permission: Option<String>,
    local: HashMap<String, bool>,
}

impl ToolHistory {
    /// Number of worker results for the current turn, including edits shown in a local card.
    pub(crate) fn completed(&self) -> usize {
        self.completed
    }

    /// An edit card already represents this outcome. If the worker later fails
    /// while processing a successful edit, that second failure must stay visible.
    pub(crate) fn recorded_edit(&mut self, ok: bool) {
        if let Some(id) = self.permission.take() {
            self.local.insert(id, ok);
        }
    }

    pub(crate) fn observe(&mut self, event: &Value) -> Option<ConversationContent> {
        let name = event["tool"].as_str().unwrap_or_default();
        match event["event"].as_str()? {
            "call" => {
                let id = call_id(event, name);
                self.local.remove(&id);
                self.calls.insert(id, (name.to_owned(), arguments(event)));
            }
            "permission" => {
                // The live edit channel serializes permission and edit requests, even
                // when several model calls are open. An origin is never an edit grant.
                self.permission = event["origin"]["call_id"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| {
                        self.calls
                            .contains_key(&format!("legacy:{name}"))
                            .then(|| format!("legacy:{name}"))
                    });
            }
            "result" => {
                self.completed += 1;
                let id = call_id(event, name);
                if self.permission.as_ref() == Some(&id) {
                    self.permission = None;
                }
                let call = self.calls.remove(&id);
                let ok = event["ok"] == true;
                if self.local.remove(&id) == Some(ok) {
                    return None;
                }
                let (name, args) = call.unwrap_or_else(|| (name.to_owned(), String::new()));
                let detail = event["text"].as_str().unwrap_or_default().to_owned();
                let line = detail
                    .lines()
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if ok { "done" } else { "failed" })
                    .chars()
                    .take(160)
                    .collect();
                return Some(ConversationContent::Tool {
                    name,
                    args,
                    ok,
                    line,
                    detail,
                });
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trace_controls_use_the_catalog_and_match_calls_without_retaining_arguments() {
        use auris_toolbox::live_agent::{command, definitions};
        assert!(crate::agent_modes::available(
            "execution_trace",
            false,
            false
        ));
        assert!(definitions().iter().any(|d| d.name == "execution_trace"));
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::editor::Editor::open(
            root.path(),
            auris_session::prelude::SessionOptions::headless(),
        )
        .unwrap();
        let control = |editor: &mut crate::editor::Editor, kind: &str| {
            let cmd = command("execution_trace", &json!({"operation":{"kind":kind}}))
                .unwrap()
                .unwrap();
            let reply = editor.agent_command(cmd, None).unwrap();
            serde_json::from_str::<Value>(&reply).unwrap()
        };
        let call = json!({"event":"call","tool":"edit_project","call_id":"a","args":{"text":"private-test"}});
        trace(editor.session(), &call);
        assert_eq!(control(&mut editor, "read")["enabled"], false);
        control(&mut editor, "start");
        let session = editor.session();
        trace(session, &call);
        trace(
            session,
            &json!({"event":"permission","id":4,"tool":"edit_project","origin":{"kind":"tool_call","call_id":"a","tool":"edit_project"},"args":{"command":{"action":"inspect"}}}),
        );
        session.record_permission_outcome(4, "denied").unwrap();
        trace(
            session,
            &json!({"event":"result","tool":"edit_project","call_id":"a","ok":false,"text":"private-test"}),
        );
        trace(
            session,
            &json!({"event":"trace_call","tool":"inspect_project","call_id":"b"}),
        );
        trace(session, &json!({"event":"ended"}));
        let report = control(&mut editor, "read");
        assert!(!report.to_string().contains("private-test"));
        let events = report["events"].as_array().unwrap();
        for (id, outcome) in [("a", "denied"), ("a", "failed"), ("b", "cancelled")] {
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e["call_id"] == id && e["outcome"] == outcome)
                    .count(),
                1
            );
        }
        control(&mut editor, "stop");
        assert_eq!(control(&mut editor, "read")["enabled"], false);
    }

    #[test]
    fn rejected_and_invalid_calls_survive_parallel_edits_without_duplicate_cards() {
        let mut history = ToolHistory::default();
        for id in ["edit", "rejected", "invalid"] {
            history.observe(&json!({"event":"call","tool":"read_notes","call_id":id,"args":json!({"clip":id}).to_string()}));
        }
        for id in ["edit", "rejected"] {
            history.observe(&json!({"event":"permission","origin":{"call_id":id}}));
            if id == "edit" {
                history.recorded_edit(false);
            }
        }
        for id in ["invalid", "edit", "rejected"] {
            let result = history.observe(&json!({"event":"result","tool":"read_notes","call_id":id,"ok":false,"text":"bad clip\nreason"}));
            if id == "edit" {
                assert!(result.is_none());
                assert_eq!(history.completed(), 2);
                continue;
            }
            let Some(ConversationContent::Tool {
                args,
                ok,
                line,
                detail,
                ..
            }) = result
            else {
                panic!()
            };
            assert!(!ok);
            assert_eq!(serde_json::from_str::<Value>(&args).unwrap()["clip"], id);
            assert_eq!(line, "bad clip");
            assert_eq!(detail, "bad clip\nreason");
        }
    }

    #[test]
    fn processing_failure_after_local_success_is_visible() {
        let mut history = ToolHistory::default();
        history.observe(&json!({"event":"permission","origin":{"call_id":"listen-1"}}));
        history.recorded_edit(true);
        let row = history.observe(&json!({"event":"result","tool":"listen","call_id":"listen-1","ok":false,"text":"audio refused"}));
        assert!(
            matches!(row,Some(ConversationContent::Tool{ok:false,detail,..}) if detail=="audio refused")
        );
    }

    #[test]
    fn reference_tools_and_unmatched_failures_get_their_own_rows() {
        let mut history = ToolHistory::default();
        history.observe(&json!({"event":"call","tool":"tool_help","args":{"name":"sing"}}));
        let row =
            history.observe(&json!({"event":"result","tool":"tool_help","ok":true,"text":"help"}));
        assert!(
            matches!(row,Some(ConversationContent::Tool{ok:true,args,..}) if args.contains("sing"))
        );
        let row = history.observe(&json!({"event":"result","tool":"sing","ok":false}));
        assert!(matches!(row,Some(ConversationContent::Tool{ok:false,line,..}) if line=="failed"));
    }
}
