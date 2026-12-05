//! Run local scripts through the same live tool host as the active conversation.

use super::*;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use toolbox::script_tools::{Args, Library, NAME, Operation, Prepared, report_value};

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl ToolHost {
    pub(super) async fn script_tools(&self, args: Value) -> Result<Value, String> {
        self.script_tools_in(args, Library::default()).await
    }

    async fn script_tools_in(&self, args: Value, library: Library) -> Result<Value, String> {
        if self.bridge.withheld().iter().any(|name| name == NAME) {
            return Err("Shared scripts are unavailable in this conversation".into());
        }
        let request: Args = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let stopped = Arc::new(AtomicBool::new(false));
        let _stop = CancelOnDrop(stopped.clone());
        let prepared = {
            // Acquire the same serial gate to prepare and authorize as an ordinary tool call.
            // Release it before execution so a script's own calls can acquire it in turn.
            let _guard = self.bridge.tool_lock().await;
            self.bridge.reserve_tool_call()?;
            permissions::authorize(Some(&self.bridge), NAME, &args.to_string()).await?;
            if matches!(request.operation, Operation::Register { .. }) {
                permissions::authorize(Some(&self.bridge), "cli_file_change", &args.to_string())
                    .await?;
            }
            let control = self.bridge.analysis_control();
            let stopped = stopped.clone();
            tokio::task::spawn_blocking(move || {
                let control = Arc::new(toolbox::Cancellation::with_probe(move || {
                    stopped.load(Ordering::Acquire) || control.is_cancelled()
                }));
                toolbox::with_cancellation(control, || library.prepare(request.operation))
            })
            .await
            .map_err(|e| e.to_string())??
        };
        let run = match prepared {
            Prepared::Report(report) => return Ok(ok(report)),
            Prepared::Run(run) => run,
        };
        let catalog = Self::catalog();
        for name in &run.manifest().tools {
            if !catalog.iter().any(|tool| &tool.name == name)
                || self.bridge.withheld().contains(name)
            {
                return Err(format!("Live tool {name} is unavailable"));
            }
        }
        let arguments = run.authorization();
        {
            let _guard = self.bridge.tool_lock().await;
            permissions::authorize(Some(&self.bridge), "cli_command", &arguments.to_string())
                .await?;
        }
        let workspace = self.call_builtin("workspace", json!({})).await?;
        let workspace = reply_value(workspace)?;
        let workspace = workspace["workspace"]
            .as_str()
            .map(PathBuf::from)
            .ok_or("Missing current workspace")?;
        let host = Self::new(self.bridge.clone());
        let runtime = tokio::runtime::Handle::current();
        let control = self.bridge.analysis_control();
        let report = tokio::task::spawn_blocking(move || {
            run.execute(
                &workspace,
                || stopped.load(Ordering::Acquire) || control.is_cancelled(),
                |name, arguments| {
                    let id = format!("script-{}", uuid::Uuid::new_v4());
                    let origin = permissions::call_origin(Some(&id), name, "shared_script");
                    host.bridge
                        .emit(json!({"event":"trace_call","call_id":id,"tool":name}));
                    let reply = runtime
                        .block_on(permissions::with_origin(
                            origin,
                            host.call_builtin(name, Value::Object(arguments)),
                        ))
                        .and_then(reply_value);
                    host.bridge.emit(
                        json!({"event":"trace_result","call_id":id,"tool":name,"ok":reply.is_ok()}),
                    );
                    reply
                },
            )
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(ok(report))
    }
}

fn reply_value(reply: Value) -> Result<Value, String> {
    let text = reply["text"].as_str().ok_or("Missing live tool response")?;
    if reply["ok"] != true {
        return Err(text.to_owned());
    }
    Ok(report_value(text.to_owned()))
}

fn ok(report: Value) -> Value {
    json!({"event":"edit_result","ok":true,"text":report.to_string()})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    #[ignore = "requires Node.js on PATH or AURIS_SCRIPT_NODE"]
    async fn a_live_script_checks_nested_edit_permissions_and_preserves_undo() {
        tokio::time::timeout(Duration::from_secs(15), async {
            for allowed in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let library = Library::new(folder.path().to_path_buf());
                let source = "export default auris => auris.call('add_track', { name: 'Script test', kind: 'audio' });";
                library.prepare(serde_json::from_value(json!({"kind":"register","manifest":{
                    "name":"add-test","version":"1","description":"Add a test track","runtime":"javascript","tools":["add_track"]},"source":source})).unwrap()).unwrap();
                let mut song = auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
                let (bridge, commands, events) = crate::worker::test_bridge();
                let host = ToolHost::new(bridge);
                let call = host.script_tools_in(json!({"operation":{"kind":"run","name":"add-test","version":"1"}}), library);
                let owner = async {
                    loop {
                        let event = loop {
                            if let Ok(event) = events.try_recv() { break event; }
                            tokio::task::yield_now().await;
                        };
                        if event["event"] == "permission" {
                            let op = auris_session::agent_policy::Operation::parse(event["tool"].as_str().unwrap(), &event["args"]).unwrap();
                            if op.name == "cli_command" { assert_eq!(event["args"]["source"], source); }
                            let permitted = op.name != "edit_project.add_track" || allowed;
                            commands.send(json!({"event":"permission_result","id":event["id"],"ok":permitted,"reason":"Fixture denial"}).to_string()).unwrap();
                            if !permitted { break; }
                        } else if event["event"] == "edit" {
                            let text = song.agent_command(serde_json::from_value(event["command"].clone()).unwrap()).unwrap();
                            commands.send(json!({"event":"edit_result","ok":true,"text":text}).to_string()).unwrap();
                            if event["command"]["action"] == "add_track" { break; }
                        }
                    }
                };
                let (result, ()) = tokio::join!(call, owner);
                assert_eq!(result.is_ok(), allowed, "{result:?}");
                assert!(song.path().is_none());
                assert_eq!(song.project().tracks.iter().any(|t| t.name == "Script test"), allowed);
                if allowed {
                    song.undo();
                    assert!(!song.project().tracks.iter().any(|t| t.name == "Script test"));
                }
            }
        }).await.unwrap();
    }
}
