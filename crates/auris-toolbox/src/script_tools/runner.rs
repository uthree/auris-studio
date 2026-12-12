//! Bounded stdio exchange with an explicitly selected local interpreter.

use super::{Run, Runtime};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    time::{Duration, Instant},
};

const MAX_MESSAGE: usize = 1024 * 1024;
const CALL_LIMIT: usize = 64;
const TIME_LIMIT: Duration = Duration::from_secs(120);

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Message {
    Call {
        name: String,
        arguments: Map<String, Value>,
    },
    Done {
        result: Value,
    },
    Error {
        message: String,
    },
}

pub(super) fn execute(
    run: Run,
    workspace: &Path,
    cancelled: impl Fn() -> bool,
    mut call: impl FnMut(&str, Map<String, Value>) -> Result<Value, String>,
) -> Result<Value, String> {
    let deadline = Instant::now() + TIME_LIMIT;
    let check = || {
        if cancelled() {
            return Err("Shared script cancelled".to_owned());
        }
        if Instant::now() >= deadline {
            return Err("Shared script reached its 120-second deadline".to_owned());
        }
        Ok(())
    };
    check()?;
    fs::create_dir_all(workspace).map_err(|e| e.to_string())?;
    let workspace = workspace.canonicalize().map_err(|e| e.to_string())?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let manifest = &run.bundle.manifest;
    let (driver_name, source_name, driver) = match manifest.runtime {
        Runtime::Python => ("driver.py", "tool.py", include_str!("driver.py")),
        Runtime::Javascript => ("driver.mjs", "tool.mjs", include_str!("driver.mjs")),
    };
    let driver_path = temp.path().join(driver_name);
    let source_path = temp.path().join(source_name);
    fs::write(&driver_path, driver)
        .and_then(|()| fs::write(&source_path, &run.bundle.source))
        .map_err(|e| e.to_string())?;
    let ready = frame(&json!({"inputs":run.inputs}))?;
    let mut child = Interpreter(start(
        manifest.runtime,
        &driver_path,
        &source_path,
        &workspace,
    )?);
    remember(&workspace, &run)?;
    let mut stdin = child.0.stdin.take().ok_or("Missing interpreter input")?;
    let stdout = child.0.stdout.take().ok_or("Missing interpreter output")?;
    let (input, outgoing) = mpsc::sync_channel::<Vec<u8>>(1);
    let (incoming, output) = mpsc::sync_channel(1);
    // Only these threads wait on pipes. The host can interrupt a script that no longer reads
    // or writes, and closing the channels also releases workers waiting to hand a message over.
    std::thread::Builder::new()
        .spawn(move || {
            for bytes in outgoing {
                if stdin.write_all(&bytes).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match (&mut reader)
                    .take(MAX_MESSAGE as u64 + 1)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) => break,
                    Ok(_) if line.len() <= MAX_MESSAGE => {
                        if incoming.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {
                        let _ = incoming.send(Err("Script message exceeds 1 MiB".into()));
                        break;
                    }
                    Err(e) => {
                        let _ = incoming.send(Err(e.to_string()));
                        break;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    input
        .try_send(ready)
        .map_err(|e| format!("Script input: {e}"))?;
    let mut calls = 0;
    loop {
        check()?;
        let line = match output.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => line?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                return Err("The interpreter stopped before returning a script result".into());
            }
        };
        check()?;
        match serde_json::from_slice(&line)
            .map_err(|e| format!("Invalid script protocol message: {e}"))?
        {
            Message::Call { name, arguments } => {
                if !manifest.tools.contains(&name) {
                    return Err(format!("Script requested undeclared tool {name}"));
                }
                if arguments.contains_key("project") {
                    return Err("A script operates on the project selected by its host".into());
                }
                if calls == CALL_LIMIT {
                    return Err("Shared script reached its 64-call limit".into());
                }
                calls += 1;
                let result =
                    call(&name, arguments).map_err(|e| format!("Script tool {name}: {e}"))?;
                check()?;
                input
                    .try_send(frame(&json!({"result":result}))?)
                    .map_err(|e| format!("Script input: {e}"))?;
            }
            Message::Done { result } => {
                return Ok(
                    json!({"name":manifest.name,"version":manifest.version,"sha256":run.sha256,"tool_calls":calls,"result":result}),
                );
            }
            Message::Error { message } => {
                return Err(format!(
                    "Shared script: {}",
                    message.chars().take(4000).collect::<String>()
                ));
            }
        }
    }
}

fn frame(value: &Value) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() >= MAX_MESSAGE {
        return Err("Script message exceeds 1 MiB".into());
    }
    bytes.push(b'\n');
    Ok(bytes)
}

struct Interpreter(Child);

impl Drop for Interpreter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(
    runtime: Runtime,
    driver: &Path,
    source: &Path,
    workspace: &Path,
) -> Result<Child, String> {
    let (setting, fallback) = match runtime {
        Runtime::Python => (
            "AURIS_SCRIPT_PYTHON",
            if cfg!(windows) { "python" } else { "python3" },
        ),
        Runtime::Javascript => ("AURIS_SCRIPT_NODE", "node"),
    };
    let mut command = Command::new(interpreter_path(setting, fallback)?);
    if matches!(runtime, Runtime::Python) {
        command.args(["-I", "-u"]);
    }
    command.env_clear();
    for key in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "TEMP",
        "TMP",
        "TMPDIR",
        "HOME",
        "LANG",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
        .args([driver, source])
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            format!("Cannot start {fallback}; set {setting} to an installed interpreter: {e}")
        })
}

fn interpreter_path(setting: &str, fallback: &str) -> Result<PathBuf, String> {
    if let Some(path) = env::var_os(setting)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "{setting} must point to an installed interpreter by absolute path"
        ));
    }
    let executable = if cfg!(windows) {
        format!("{fallback}.exe")
    } else {
        fallback.to_owned()
    };
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&executable))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!("Cannot find {executable}; set {setting} to an installed interpreter")
        })
}

fn remember(workspace: &Path, run: &Run) -> Result<(), String> {
    let folder: PathBuf = workspace.join("ScriptTools");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    if !folder
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(workspace)
    {
        return Err("ScriptTools provenance folder leaves the workspace".into());
    }
    let m = &run.bundle.manifest;
    let target = folder.join(format!("{}@{}-{}.json", m.name, m.version, run.sha256));
    let mut file = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(
        &mut file,
        &json!({"name":m.name,"version":m.version,"sha256":run.sha256}),
    )
    .map_err(|e| e.to_string())?;
    match file.persist_noclobber(target) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
