//! The same DAG operations for saved projects that the live agent uses in memory.

use super::*;
use auris_session::mixer_graph::commands::GraphAction;

/// The tool's wire name.
pub const NAME: &str = "mixer_graph";
/// The model-facing description shared with the MCP registration.
pub const DESCRIPTION: &str = "Reads or edits the mixer DAG. Nodes are strips only: one per track, bus and the master (track:N, track:master). Each node lists its insert effects in processing order with stable effect:N IDs; effects are not nodes and are never connection endpoints. Start with operation {\"action\":\"read\"}; follow next_offset for more nodes and outgoing edges. Inserts process before the fader. connect adds a unity post-fader output from a track node to a bus node or track:master; add_output/set_output set an output's level and pre/post-fader tap; set_sidechain keys an effect from another track. All cycles are rejected before mutation. Parallel effects use a bus. Set track fader/pan/mute/solo, add/remove/move/enable effects (add_effect accepts optional params and returns the effect's parameter list), read/set one or many effect parameters (set_parameter / set_parameters), or bundle up to 16 writes into one atomic Undo step with action \"batch\". Reordering preserves effect IDs. Disconnect removes only that output; removing all outputs leaves the track disconnected. A write answers with what it changed and, for routing and effect-chain edits, that one node's row; read the graph again only to see other nodes. Changed operations are checkpointed and saved; reads and unchanged retries do not save.";

/// A saved project and one shared graph operation.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Project handle or absolute .auris document path.
    pub project: String,
    /// Object with action read, connect, disconnect, add_effect, remove_effect, move_effect,
    /// enable_effect, set_strip, set_outputs, add_output, set_output, set_sidechain, parameters,
    /// set_parameter, set_parameters or batch.
    pub operation: GraphAction,
}

/// Apply the shared session operation and persist only actual document changes.
pub fn run(args: &Args) -> Result<String, String> {
    let mut session = opened(&args.project)?;
    let mut report = session.apply_mixer_graph(&args.operation)?;
    if report["changed"] == true {
        save_from_tool(&mut session)?;
        report["saved"] = true.into();
    }
    Ok(report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn file_and_live_tools_share_the_graph_and_failed_calls_do_not_save() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Song.auris");
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let a = session.add_bus_track("A");
        let b = session.add_bus_track("B");
        session.save(&path).unwrap();
        session.wait_for_versions();
        let project = path.to_string_lossy().into_owned();
        let request = |operation: Value| -> Result<Value, String> {
            run(&serde_json::from_value(json!({"project":project,"operation":operation})).unwrap())
                .map(|reply| serde_json::from_str(&reply).unwrap())
        };
        let before = std::fs::read(&path).unwrap();
        let kept = opened(&project).unwrap().versions().unwrap().len();
        request(json!({"action":"read"})).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(opened(&project).unwrap().versions().unwrap().len(), kept);
        let operation = json!({"action":"connect","source":format!("track:{}",a.0),"target":format!("track:{}",b.0)});
        let live = session
            .agent_command(auris_session::live_agent::Command::MixerGraph {
                operation: serde_json::from_value(operation.clone()).unwrap(),
            })
            .unwrap();
        let file = request(operation.clone()).unwrap();
        assert_eq!(
            file["node"],
            serde_json::from_str::<Value>(&live).unwrap()["node"]
        );
        // A write answers with the node it reshaped, never the whole graph again.
        assert!(file.get("graph").is_none());
        assert_eq!(file["node"]["id"], format!("track:{}", a.0));
        assert_eq!(file["node"]["edges"].as_array().unwrap().len(), 2);
        assert_eq!(file["saved"], true);
        let versions = opened(&project).unwrap().versions().unwrap().len();
        assert_eq!(versions, kept + 1);
        let saved = std::fs::read(&path).unwrap();
        assert_eq!(request(operation).unwrap()["changed"], false);
        assert!(request(json!({"action":"connect","source":format!("track:{}",b.0),"target":format!("track:{}",a.0)})).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        assert_eq!(
            opened(&project).unwrap().versions().unwrap().len(),
            versions
        );
        request(json!({"action":"connect","source":format!("track:{}",a.0),"target":format!("track:{}",b.0)})).unwrap();
        assert_eq!(
            opened(&project)
                .unwrap()
                .project()
                .track(a)
                .unwrap()
                .outputs,
            vec![Output::master(), Output::to_bus(b)]
        );
        for target in ["track:master".to_string(), format!("track:{}", b.0)] {
            request(
                json!({"action":"disconnect","source":format!("track:{}",a.0),"target":target}),
            )
            .unwrap();
        }
        assert!(
            opened(&project)
                .unwrap()
                .project()
                .track(a)
                .unwrap()
                .outputs
                .is_empty()
        );
    }
}
