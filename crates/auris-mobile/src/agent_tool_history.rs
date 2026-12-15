//! Match worker results without duplicating Android's richer local edit cards.
use crate::agent_tool_events::{arguments, call_id};
use auris_session::conversations::ConversationContent;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct ToolHistory {
    calls: HashMap<String, (String, String)>,
    permission: Option<String>,
    local: HashMap<String, bool>,
}

impl ToolHistory {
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
