//! Versioned, per-user scripts that call the current Auris tool host.

mod runner;

use crate::{ToolGroups, cancellation, runtime::call_saved, tool_catalog};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

/// Stable callable for the shared library.
pub const NAME: &str = "script_tools";
/// Overview shared by saved and live catalogs.
pub const DESCRIPTION: &str = "Find, inspect, register or run reusable Python and Node.js tools shared across your projects. Use tool_help for each operation.";

const MAX_SOURCE: usize = 64 * 1024;
const MAX_BUNDLE: usize = 512 * 1024;
const PAGE_SIZE: usize = 16;

/// Shared library and live execution arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// List, inspect, register or run a shared tool.
    pub operation: Operation,
}

/// Shared library arguments for the saved-project host.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedArgs {
    /// Existing saved project path or ID. Required for run only.
    pub project: Option<String>,
    /// List, inspect, register or run a shared tool.
    pub operation: Operation,
}

/// One shared library operation.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Search the tools available to every project for this user.
    List {
        /// Match words in the name or description.
        query: Option<String>,
        /// Offset into the filtered list. Defaults to zero.
        offset: Option<usize>,
    },
    /// Read one version's manifest and source without running it.
    Inspect {
        /// Registered tool name.
        name: String,
        /// Exact registered version.
        version: String,
    },
    /// Register an immutable version of a Python or JavaScript script.
    Register {
        /// Tool identity, runtime, inputs and exact Auris tool names the script may call.
        manifest: Manifest,
        /// UTF-8 source. Define Python main(auris, args) or export a JavaScript default function.
        source: String,
    },
    /// Run a registered version against the current project through the existing tool host.
    Run {
        /// Registered tool name.
        name: String,
        /// Exact version from list or inspect.
        version: String,
        /// Named inputs from the manifest. Omit when there are no inputs.
        inputs: Option<Map<String, Value>>,
    },
}

/// Immutable, language-independent description of a shared script.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Tool name, up to 64 lowercase ASCII letters, digits, hyphens or underscores.
    pub name: String,
    /// Exact version, up to 64 lowercase ASCII letters, digits, dots, hyphens or underscores.
    pub version: String,
    /// What the tool does and when to select it.
    pub description: String,
    /// Installed interpreter to use.
    pub runtime: Runtime,
    /// Exact Auris tool names available to this script, up to 32.
    #[serde(default)]
    pub tools: BTreeSet<String>,
    /// Input names and types. Omit if the script needs no inputs.
    #[serde(default)]
    pub inputs: BTreeMap<String, Input>,
}

/// Supported local interpreters.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    /// Python 3.
    Python,
    /// Node.js running a JavaScript module.
    Javascript,
}

/// One input accepted by a shared script.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    /// JSON value type.
    pub kind: InputKind,
    /// What the input means, including units when appropriate.
    pub description: String,
    /// Whether callers must provide a value. Defaults to false.
    #[serde(default)]
    pub required: bool,
}

/// JSON types supported by script manifests.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    /// Unicode text.
    String,
    /// Integer JSON number.
    Integer,
    /// JSON number.
    Number,
    /// True or false.
    Boolean,
    /// JSON object.
    Object,
    /// JSON array.
    Array,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    manifest: Manifest,
    source: String,
}

fn valid_id(text: &str, version: bool) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text.as_bytes()[0].is_ascii_alphanumeric()
        && text.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'-' | b'_')
                || (version && byte == b'.')
        })
}

impl Bundle {
    fn validate(&self) -> Result<(), String> {
        let m = &self.manifest;
        if !valid_id(&m.name, false) || !valid_id(&m.version, true) {
            return Err("Use a lowercase tool name and version, each up to 64 characters".into());
        }
        if m.description.trim().is_empty() || m.description.len() > 1024 {
            return Err("Supply a description of 1–1024 bytes".into());
        }
        if self.source.trim().is_empty() || self.source.len() > MAX_SOURCE {
            return Err("Supply a nonempty script up to 64 KiB".into());
        }
        if m.tools.len() > 32 || m.tools.iter().any(|t| !valid_id(t, false) || t == NAME) {
            return Err(
                "Declare up to 32 exact Auris tool names. Scripts cannot call script_tools".into(),
            );
        }
        if m.inputs.len() > 32
            || m.inputs
                .iter()
                .any(|(name, input)| !valid_id(name, false) || input.description.len() > 512)
        {
            return Err(
                "Declare up to 32 named inputs with descriptions up to 512 bytes each".into(),
            );
        }
        Ok(())
    }
}

/// The current user's shared library. Paths are owned by Auris, independent of the song.
#[derive(Debug)]
pub struct Library(PathBuf);

impl Default for Library {
    fn default() -> Self {
        Self::new(auris_session::config_dir().join("script-tools"))
    }
}

impl Library {
    /// Uses the supplied local directory as the shared library root.
    pub fn new(root: PathBuf) -> Self {
        Self(root)
    }
    fn path(&self, name: &str, version: &str) -> Result<PathBuf, String> {
        if !valid_id(name, false) || !valid_id(version, true) {
            return Err("Use a valid registered tool name and version".into());
        }
        Ok(self
            .0
            .join(format!("tool-{name}"))
            .join(format!("v-{version}.json")))
    }

    fn read(&self, name: &str, version: &str) -> Result<(Bundle, String), String> {
        let path = self.path(name, version)?;
        let mut bytes = Vec::new();
        let root = self
            .0
            .canonicalize()
            .map_err(|e| format!("Shared tool library: {e}"))?;
        let path = path
            .canonicalize()
            .map_err(|e| format!("Shared tool {name}@{version}: {e}"))?;
        if !path.starts_with(root) || !path.is_file() {
            return Err("Shared tool bundle leaves the library or is not a file".into());
        }
        File::open(path)
            .and_then(|f| f.take(MAX_BUNDLE as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BUNDLE {
            return Err("Shared tool bundle is too large".into());
        }
        let bundle: Bundle = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        bundle.validate()?;
        if bundle.manifest.name != name || bundle.manifest.version != version {
            return Err("Shared tool bundle does not match its path".into());
        }
        Ok((bundle, hex::encode(Sha256::digest(bytes))))
    }

    fn register(&self, bundle: Bundle) -> Result<Value, String> {
        bundle.validate()?;
        let m = &bundle.manifest;
        let path = self.path(&m.name, &m.version)?;
        let parent = path.parent().ok_or("Missing shared library folder")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        if !parent
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(self.0.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("Shared tool bundle leaves the library".into());
        }
        let bytes = serde_json::to_vec(&bundle).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BUNDLE {
            return Err("Shared tool bundle is too large".into());
        }
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        staged.write_all(&bytes).map_err(|e| e.to_string())?;
        cancellation::begin_commit()?;
        match staged.persist_noclobber(&path) {
            Ok(_) => Ok(json!({"manifest":m,"sha256":sha256,"registered":true})),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                let (_, existing) = self.read(&m.name, &m.version)?;
                if existing != sha256 {
                    return Err(
                        "That version already contains different code; choose a new version".into(),
                    );
                }
                Ok(json!({"manifest":m,"sha256":sha256,"registered":false}))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn list(&self, query: Option<String>, offset: usize) -> Result<Value, String> {
        let words = query.unwrap_or_default().to_lowercase();
        let mut matches = Vec::new();
        for folder in directories(&self.0)? {
            let file_name = folder.file_name();
            let Some(name) = file_name.to_str().and_then(|f| f.strip_prefix("tool-")) else {
                continue;
            };
            if !folder.file_type().map_err(|e| e.to_string())?.is_dir() {
                continue;
            }
            for entry in directories(&folder.path())? {
                let file_name = entry.file_name();
                let Some(version) = file_name
                    .to_str()
                    .and_then(|f| f.strip_prefix("v-"))
                    .and_then(|f| f.strip_suffix(".json"))
                else {
                    continue;
                };
                if let Ok((bundle, sha256)) = self.read(name, version) {
                    let m = bundle.manifest;
                    let text = format!("{} {}", m.name, m.description).to_lowercase();
                    if words.split_whitespace().all(|word| text.contains(word)) {
                        matches.push((m.name, m.version, m.description, m.runtime, sha256));
                    }
                }
            }
        }
        matches.sort_unstable_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let total = matches.len();
        let tools: Vec<_> = matches.into_iter().skip(offset).take(PAGE_SIZE)
            .map(|(name, version, description, runtime, sha256)| json!({"name":name,"version":version,"description":description,"runtime":runtime,"sha256":sha256})).collect();
        let next = offset.saturating_add(tools.len());
        Ok(json!({"tools":tools,"total":total,"next_offset":(next < total).then_some(next)}))
    }

    /// Performs a library operation or stages a particular script and its inputs for execution.
    pub fn prepare(&self, operation: Operation) -> Result<Prepared, String> {
        cancellation::check()?;
        match operation {
            Operation::List { query, offset } => {
                self.list(query, offset.unwrap_or(0)).map(Prepared::Report)
            }
            Operation::Inspect { name, version } => {
                let (bundle, sha256) = self.read(&name, &version)?;
                Ok(Prepared::Report(
                    json!({"manifest":bundle.manifest,"source":bundle.source,"sha256":sha256}),
                ))
            }
            Operation::Register { manifest, source } => self
                .register(Bundle { manifest, source })
                .map(Prepared::Report),
            Operation::Run {
                name,
                version,
                inputs,
            } => {
                let (bundle, sha256) = self.read(&name, &version)?;
                let inputs = inputs.unwrap_or_default();
                if inputs
                    .keys()
                    .any(|key| !bundle.manifest.inputs.contains_key(key))
                {
                    return Err("An input does not appear in the script manifest".into());
                }
                for (key, input) in &bundle.manifest.inputs {
                    if let Some(value) = inputs.get(key) {
                        let matches_kind = match input.kind {
                            InputKind::String => value.is_string(),
                            InputKind::Integer => value.is_i64() || value.is_u64(),
                            InputKind::Number => value.is_number(),
                            InputKind::Boolean => value.is_boolean(),
                            InputKind::Object => value.is_object(),
                            InputKind::Array => value.is_array(),
                        };
                        if !matches_kind {
                            return Err(format!("Invalid JSON type for script input {key}"));
                        }
                    } else if input.required {
                        return Err(format!("Missing required script input {key}"));
                    }
                }
                Ok(Prepared::Run(Box::new(Run {
                    bundle,
                    sha256,
                    inputs,
                })))
            }
        }
    }
}

fn directories(path: &Path) -> Result<Vec<fs::DirEntry>, String> {
    match fs::read_dir(path) {
        Ok(entries) => entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// A finished library result or a bound script ready for permission and execution.
pub enum Prepared {
    /// Library response.
    Report(Value),
    /// Immutable code and validated inputs.
    Run(Box<Run>),
}

/// Loaded script version and validated inputs; the host chooses its project and permissions.
pub struct Run {
    bundle: Bundle,
    sha256: String,
    inputs: Map<String, Value>,
}

impl Run {
    /// The resolved manifest for permission and tool-availability checks.
    pub fn manifest(&self) -> &Manifest {
        &self.bundle.manifest
    }

    /// Exact version and source shown on the process approval path.
    pub fn authorization(&self) -> Value {
        json!({"manifest":self.bundle.manifest,"sha256":self.sha256,"source":self.bundle.source,"inputs":self.inputs})
    }

    /// Execute via a host callback; every script call is checked against the declared tools.
    pub fn execute(
        self,
        workspace: &Path,
        cancelled: impl Fn() -> bool,
        call: impl FnMut(&str, Map<String, Value>) -> Result<Value, String>,
    ) -> Result<Value, String> {
        runner::execute(self, workspace, cancelled, call)
    }
}

/// Converts ordinary model-facing reports to values while preserving text replies.
pub fn report_value(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

pub(crate) fn saved(groups: &ToolGroups, args: SavedArgs) -> Result<String, String> {
    let run = match Library::default().prepare(args.operation)? {
        Prepared::Run(run) => run,
        Prepared::Report(report) => return Ok(report.to_string()),
    };
    let project = crate::resolve_project(
        args.project
            .as_deref()
            .ok_or("Supply project when running a script")?,
    )?;
    let project = project.to_str().ok_or("Script project path is not UTF-8")?;
    let mut bound_tools = BTreeMap::new();
    for tool in &run.manifest().tools {
        let definition = tool_catalog()
            .into_iter()
            .find(|d| &d.name == tool && groups.allows(tool))
            .ok_or_else(|| format!("Saved tool {tool} is unavailable"))?;
        let project_arg = definition.parameters["properties"].get("project").is_some();
        if !project_arg
            && !matches!(
                tool.as_str(),
                "capabilities" | "tool_help" | "discover_tools"
            )
        {
            return Err(format!(
                "Saved scripts can only call project tools and discovery; {tool} is not project-scoped"
            ));
        }
        bound_tools.insert(tool.clone(), project_arg);
    }
    let workspace = crate::opened(project)?.workspace_folder();
    let parent = cancellation::current();
    run.execute(
        &workspace,
        || parent.is_cancelled(),
        |name, mut arguments| {
            if bound_tools[name] {
                arguments.insert("project".into(), project.into());
            }
            let parent = parent.clone();
            let subcall = std::sync::Arc::new(crate::Cancellation::with_probe(move || {
                parent.is_cancelled()
            }));
            crate::with_cancellation(subcall, || {
                call_saved(groups, name, Value::Object(arguments))
            })
            .map(report_value)
        },
    )
    .map(|report| report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_versions_are_discoverable_and_immutable() {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::new(folder.path().to_path_buf());
        let register = |source| {
            let operation = serde_json::from_value(json!({"kind":"register","manifest":{
                "name":"test-tool","version":"1.0","description":"Find acoustic endings","runtime":"python"},"source":source})).unwrap();
            library.prepare(operation)
        };
        let Prepared::Report(first) = register("def main(auris, args): return 1").unwrap() else {
            panic!("Expected registration")
        };
        let Prepared::Report(retry) = register("def main(auris, args): return 1").unwrap() else {
            panic!("Expected registration")
        };
        assert_eq!(first["sha256"], retry["sha256"]);
        assert_eq!(retry["registered"], false);
        assert!(register("def main(auris, args): return 2").is_err());
        let Prepared::Report(list) = library
            .prepare(Operation::List {
                query: Some("acoustic endings".into()),
                offset: None,
            })
            .unwrap()
        else {
            panic!("Expected library listing")
        };
        assert_eq!(list["total"], 1);
        assert_eq!(list["tools"][0]["sha256"], first["sha256"]);
        assert!(
            library
                .prepare(Operation::Inspect {
                    name: "../test-tool".into(),
                    version: "1.0".into()
                })
                .is_err()
        );
    }
}
