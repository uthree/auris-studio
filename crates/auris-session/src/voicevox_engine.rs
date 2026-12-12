//! The local VOICEVOX Engine: found where VOICEVOX installs it, started when a song needs it,
//! and stopped again when Auris exits.
//!
//! A VOICEVOX voice is an HTTP connection, so singing through one used to mean starting the
//! Engine by hand before Auris could use it. [`VoicevoxSupervisor`] owns at most one Engine
//! process for the whole application — the Engine is a fact about the machine, shared by every
//! open project — and answers three questions for any frontend: is something answering, did
//! Auris start it, and which executable would it start.
//!
//! Two boundaries hold throughout:
//!
//! * **Only an Engine Auris started is Auris's to stop.** One started by the VOICEVOX editor or
//!   by hand is used as it is, reported as running, and never killed — the editor would lose
//!   its connection under the person using it.
//! * **Only a numeric loopback address is started.** A connection naming another machine names
//!   an Engine somebody else runs; `localhost` is refused for the reason
//!   [`auris_singer::automatic_voicevox_url_safe`] gives.
//!
//! [`install_voicevox_launcher`] connects the supervisor to `auris-singer`, so a render that
//! finds nothing answering starts the Engine and waits for it, when
//! [`VoicevoxPreferences::start_when_needed`] allows.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Where a VOICEVOX Engine listens unless told otherwise.
pub const DEFAULT_VOICEVOX_URL: &str = "http://127.0.0.1:50021";

/// The official VOICEVOX Engine's manifest UUID, shared by the editor's bundled copy and the
/// `.vvpp` package. Other VOICEVOX-compatible engines carry their own and may not sing.
const VOICEVOX_ENGINE_UUID: &str = "074fc39e-678b-4c13-8916-ffca8d505d1d";

/// How long a probe waits for `/version`. The Engine is on this machine; an answer slower than
/// this is an Engine still loading its models.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

/// How long a started Engine may take to load its models before it is given up on.
///
/// Measured loads are seconds on an SSD; the margin is for a cold disk and a first run, which
/// unpacks the models.
pub const START_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a stopped Engine may keep its port before a restart starts the next one anyway.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(10);

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const MAX_VERSION_BYTES: u64 = 4_096;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// The local VOICEVOX Engine Auris may start, stop and restart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoicevoxPreferences {
    /// The Engine executable (`run.exe` on Windows, `run` elsewhere).
    ///
    /// `None` uses the first one [`find_voicevox_engines`] finds, so an Engine updated by the
    /// VOICEVOX editor is picked up without visiting the settings.
    pub engine: Option<PathBuf>,
    /// Start the Engine when a VOICEVOX voice has to sing and nothing answers.
    ///
    /// On by default: nothing runs until a song asks for it, and a song that asks has already
    /// chosen VOICEVOX.
    pub start_when_needed: bool,
}

impl Default for VoicevoxPreferences {
    fn default() -> Self {
        Self {
            engine: None,
            start_when_needed: true,
        }
    }
}

impl VoicevoxPreferences {
    /// The executable Auris would start: the chosen one, or the first found.
    pub fn executable(&self) -> Option<PathBuf> {
        self.engine
            .clone()
            .or_else(|| find_voicevox_engines().into_iter().next())
    }
}

/// What answers at an Engine URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoicevoxEngineState {
    /// An Engine answers. `pid` is the process when Auris started it, and `None` when it was
    /// started elsewhere and so is not Auris's to stop.
    Running {
        /// The version the Engine reports.
        version: String,
        /// The process Auris started, if it did.
        pid: Option<u32>,
    },
    /// Auris started an Engine that is still loading.
    Starting {
        /// The process Auris started.
        pid: u32,
    },
    /// Nothing answers.
    Stopped,
}

/// [`VoicevoxEngineState`] together with what a Start would run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoicevoxEngineStatus {
    /// What answers at the URL asked about.
    pub state: VoicevoxEngineState,
    /// The executable Auris would start, or `None` when none is chosen or found.
    pub executable: Option<PathBuf>,
}

/// Why the Engine could not be started, stopped or waited for.
#[derive(Debug, thiserror::Error)]
pub enum VoicevoxEngineError {
    /// No executable is chosen and none was found where VOICEVOX installs one.
    #[error("no VOICEVOX Engine was found; choose its run executable in Settings")]
    NotFound,
    /// The chosen executable is not there.
    #[error("the VOICEVOX Engine executable was not found: {}", .0.display())]
    Missing(PathBuf),
    /// The Engine answering was started outside Auris.
    #[error("the VOICEVOX Engine at {0} was started outside Auris; stop it where it was started")]
    External(String),
    /// The URL is not one Auris may start an Engine for.
    #[error(
        "Auris starts a VOICEVOX Engine only at a numeric loopback address such as {DEFAULT_VOICEVOX_URL}, not {0}"
    )]
    NotLocal(String),
    /// The process exited before it answered.
    #[error("the VOICEVOX Engine exited before it answered ({0})")]
    Exited(String),
    /// The process is running but did not answer in time.
    #[error("the VOICEVOX Engine did not answer within {0} seconds")]
    Timeout(u64),
    /// The process could not be started or stopped.
    #[error("the VOICEVOX Engine could not be started: {0}")]
    Io(#[from] std::io::Error),
}

/// The one Engine process Auris owns, and the preferences that say how to start it.
#[derive(Default)]
pub struct VoicevoxSupervisor {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    preferences: VoicevoxPreferences,
    engine: Option<Managed>,
}

struct Managed {
    child: Child,
    /// The base URL it was told to listen at.
    url: String,
}

impl Inner {
    /// The managed process when it is still alive and listening at `url`. An exited one is
    /// reaped here, so a crash is noticed by the next question rather than kept as a corpse.
    fn live_pid(&mut self, url: &str) -> Option<u32> {
        let managed = self.engine.as_mut()?;
        match managed.child.try_wait() {
            Ok(None) => (managed.url == url).then(|| managed.child.id()),
            Ok(Some(status)) => {
                log::info!("VOICEVOX Engine exited: {status}");
                self.engine = None;
                None
            }
            Err(error) => {
                log::warn!("could not ask the VOICEVOX Engine whether it is running: {error}");
                None
            }
        }
    }
}

impl VoicevoxSupervisor {
    /// The application's supervisor.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<VoicevoxSupervisor> = OnceLock::new();
        GLOBAL.get_or_init(Self::default)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the preferences the next start reads. A running Engine is left as it is.
    pub fn set_preferences(&self, preferences: VoicevoxPreferences) {
        self.lock().preferences = preferences;
    }

    /// The preferences the next start reads.
    pub fn preferences(&self) -> VoicevoxPreferences {
        self.lock().preferences.clone()
    }

    /// Asks `url` whether an Engine answers, and whether it is the one Auris started.
    ///
    /// Blocks for up to half a second; call it off the UI thread.
    pub fn status(&self, url: &str) -> VoicevoxEngineStatus {
        let url = normalise(url);
        let version = probe(&url);
        let (pid, executable) = {
            let mut inner = self.lock();
            (inner.live_pid(&url), inner.preferences.clone())
        };
        let state = match (version, pid) {
            (Some(version), pid) => VoicevoxEngineState::Running { version, pid },
            (None, Some(pid)) => VoicevoxEngineState::Starting { pid },
            (None, None) => VoicevoxEngineState::Stopped,
        };
        VoicevoxEngineStatus {
            state,
            executable: executable.executable(),
        }
    }

    /// Starts the Engine at `url` and returns its process id without waiting for it to load.
    ///
    /// An Engine Auris already started there is returned as it is; one started elsewhere is
    /// [`VoicevoxEngineError::External`].
    pub fn start(&self, url: &str) -> Result<u32, VoicevoxEngineError> {
        let url = normalise(url);
        let (host, port) = local_address(&url)?;
        if let Some(pid) = self.lock().live_pid(&url) {
            return Ok(pid);
        }
        if probe(&url).is_some() {
            return Err(VoicevoxEngineError::External(url));
        }
        let mut inner = self.lock();
        // Another thread may have started one while this one probed.
        if let Some(pid) = inner.live_pid(&url) {
            return Ok(pid);
        }
        if inner.engine.is_some() {
            // Auris's Engine listens elsewhere; one process is all it keeps.
            stop_managed(&mut inner);
        }
        let executable = inner
            .preferences
            .executable()
            .ok_or(VoicevoxEngineError::NotFound)?;
        if !executable.is_file() {
            return Err(VoicevoxEngineError::Missing(executable));
        }
        let child = spawn(&executable, &host, port)?;
        let pid = child.id();
        log::info!(
            "started VOICEVOX Engine {} at {url} (PID {pid})",
            executable.display()
        );
        inner.engine = Some(Managed { child, url });
        Ok(pid)
    }

    /// Stops the Engine Auris started. Returns whether there was one.
    ///
    /// When nothing Auris started is running but something answers at `url`, that Engine
    /// belongs to someone else and is [`VoicevoxEngineError::External`].
    pub fn stop(&self, url: &str) -> Result<bool, VoicevoxEngineError> {
        let url = normalise(url);
        let stopped = stop_managed(&mut self.lock());
        if !stopped && probe(&url).is_some() {
            return Err(VoicevoxEngineError::External(url));
        }
        Ok(stopped)
    }

    /// Stops the Engine Auris started, waits for its port, and starts it again.
    pub fn restart(&self, url: &str) -> Result<u32, VoicevoxEngineError> {
        let url = normalise(url);
        local_address(&url)?;
        if self.stop(&url)? {
            let deadline = Instant::now() + RELEASE_TIMEOUT;
            while probe(&url).is_some() && Instant::now() < deadline {
                std::thread::sleep(POLL_INTERVAL);
            }
        }
        self.start(&url)
    }

    /// Waits until the Engine at `url` answers, and returns the version it reports.
    ///
    /// Gives up early when the Engine Auris started there exits.
    pub fn wait_until_ready(
        &self,
        url: &str,
        timeout: Duration,
    ) -> Result<String, VoicevoxEngineError> {
        let url = normalise(url);
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(version) = probe(&url) {
                return Ok(version);
            }
            {
                let mut inner = self.lock();
                if let Some(managed) = inner.engine.as_mut()
                    && managed.url == url
                    && let Ok(Some(status)) = managed.child.try_wait()
                {
                    inner.engine = None;
                    return Err(VoicevoxEngineError::Exited(status.to_string()));
                }
            }
            if Instant::now() >= deadline {
                return Err(VoicevoxEngineError::Timeout(timeout.as_secs()));
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    /// Makes sure an Engine answers at `url` before a render talks to it.
    ///
    /// Does nothing for an address Auris may not start, when an Engine already answers, when
    /// starting is turned off, or when no Engine is installed: the render then reports the
    /// connection as it always has. Otherwise starts one and waits for it to load.
    pub fn ensure_running(&self, url: &str) -> Result<(), VoicevoxEngineError> {
        let url = normalise(url);
        if local_address(&url).is_err() || probe(&url).is_some() {
            return Ok(());
        }
        if !self.preferences().start_when_needed {
            return Ok(());
        }
        match self.start(&url) {
            Ok(_) => self.wait_until_ready(&url, START_TIMEOUT).map(drop),
            // Nothing to start, or it came up on its own in the meantime.
            Err(
                VoicevoxEngineError::NotFound
                | VoicevoxEngineError::Missing(_)
                | VoicevoxEngineError::External(_),
            ) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Stops the Engine Auris started, for an application that is exiting.
    pub fn shut_down(&self) {
        stop_managed(&mut self.lock());
    }
}

/// Lets a VOICEVOX render start the Engine through [`VoicevoxSupervisor::global`].
pub fn install_voicevox_launcher() {
    auris_singer::set_voicevox_launcher(Some(Arc::new(|url: &str| {
        VoicevoxSupervisor::global()
            .ensure_running(url)
            .map_err(|error| error.to_string())
    })));
}

fn stop_managed(inner: &mut Inner) -> bool {
    let Some(mut managed) = inner.engine.take() else {
        return false;
    };
    let pid = managed.child.id();
    if let Err(error) = managed.child.kill() {
        // Already exited, most likely; waiting below reaps it either way.
        log::debug!("could not stop VOICEVOX Engine (PID {pid}): {error}");
    }
    let _ = managed.child.wait();
    log::info!("stopped VOICEVOX Engine (PID {pid})");
    true
}

fn spawn(executable: &Path, host: &str, port: u16) -> std::io::Result<Child> {
    let mut command = Command::new(executable);
    if let Some(folder) = executable.parent() {
        command.current_dir(folder);
    }
    command
        .args(["--host", host, "--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_console(&mut command);
    command.spawn()
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

fn normalise(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// The host and port an Engine for `url` is told to listen at, when Auris may start one there.
fn local_address(url: &str) -> Result<(String, u16), VoicevoxEngineError> {
    let refuse = || VoicevoxEngineError::NotLocal(url.to_string());
    if !auris_singer::automatic_voicevox_url_safe(url) {
        return Err(refuse());
    }
    let parsed = url::Url::parse(url).map_err(|_| refuse())?;
    if parsed.scheme() != "http" || !matches!(parsed.path(), "" | "/") {
        return Err(refuse());
    }
    let host = match parsed.host() {
        Some(url::Host::Ipv4(address)) => IpAddr::V4(address),
        Some(url::Host::Ipv6(address)) => IpAddr::V6(address),
        _ => return Err(refuse()),
    };
    let port = parsed.port_or_known_default().ok_or_else(refuse)?;
    Ok((host.to_string(), port))
}

/// The version an Engine at `url` reports, or `None` when nothing answers like one.
fn probe(url: &str) -> Option<String> {
    use std::io::Read;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(PROBE_TIMEOUT))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent.get(&format!("{url}/version")).call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_VERSION_BYTES)
        .read_to_end(&mut body)
        .ok()?;
    serde_json::from_slice::<String>(&body).ok()
}

/// Every VOICEVOX Engine executable found where VOICEVOX installs one, preferred first.
///
/// An Engine installed from a `.vvpp` package comes first — somebody installed it on purpose,
/// usually because it is newer — then the one bundled with the editor.
pub fn find_voicevox_engines() -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Some(config) = dirs::config_dir() {
        found.extend(vvpp_engines(&config.join("voicevox").join("vvpp-engines")));
    }
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    found.extend(
        bundled_engine_candidates(
            cfg!(windows),
            dirs::data_local_dir().as_deref(),
            program_files.as_deref(),
            dirs::home_dir().as_deref(),
        )
        .into_iter()
        .filter(|path| path.is_file()),
    );
    found
}

/// Where the VOICEVOX editor keeps the Engine it bundles, on Windows or on macOS.
fn bundled_engine_candidates(
    windows: bool,
    local_app_data: Option<&Path>,
    program_files: Option<&Path>,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    if windows {
        [
            local_app_data.map(|folder| folder.join("Programs").join("VOICEVOX")),
            program_files.map(|folder| folder.join("VOICEVOX")),
        ]
        .into_iter()
        .flatten()
        .map(|install| install.join("vv-engine").join("run.exe"))
        .collect()
    } else {
        let app = Path::new("VOICEVOX.app")
            .join("Contents")
            .join("Resources")
            .join("vv-engine")
            .join("run");
        [
            Some(PathBuf::from("/Applications")),
            home.map(|home| home.join("Applications")),
        ]
        .into_iter()
        .flatten()
        .map(|folder| folder.join(&app))
        .collect()
    }
}

/// The official Engine's executables among the `.vvpp` packages the editor unpacked into
/// `root`, each named by its own manifest's `command`.
fn vvpp_engines(root: &Path) -> Vec<PathBuf> {
    #[derive(Deserialize)]
    struct Manifest {
        uuid: String,
        command: String,
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter_map(|folder| {
            use std::io::Read;
            let mut text = String::new();
            std::fs::File::open(folder.join("engine_manifest.json"))
                .ok()?
                .take(MAX_MANIFEST_BYTES)
                .read_to_string(&mut text)
                .ok()?;
            let manifest: Manifest = serde_json::from_str(&text).ok()?;
            let command = Path::new(&manifest.command);
            // The command is a file beside the manifest; anything that climbs out is ignored.
            let plain = command
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
            (manifest.uuid == VOICEVOX_ENGINE_UUID && plain)
                .then(|| folder.join(command))
                .filter(|path| path.is_file())
        })
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn only_a_numeric_loopback_http_address_is_one_auris_may_start() {
        assert_eq!(
            local_address("http://127.0.0.1:50021").unwrap(),
            ("127.0.0.1".into(), 50021)
        );
        assert_eq!(
            local_address("http://[::1]:50100").unwrap(),
            ("::1".into(), 50100)
        );
        assert_eq!(
            local_address("http://127.0.0.1").unwrap(),
            ("127.0.0.1".into(), 80)
        );
        for refused in [
            "http://localhost:50021",
            "http://192.168.1.4:50021",
            "https://127.0.0.1:50021",
            "http://127.0.0.1:50021/engine",
            "ftp://127.0.0.1:50021",
        ] {
            assert!(
                matches!(
                    local_address(refused),
                    Err(VoicevoxEngineError::NotLocal(_))
                ),
                "{refused}"
            );
        }
    }

    #[test]
    fn the_editor_bundled_engine_is_looked_for_where_each_platform_installs_it() {
        let windows = bundled_engine_candidates(
            true,
            Some(Path::new("C:/Users/me/AppData/Local")),
            Some(Path::new("C:/Program Files")),
            None,
        );
        assert_eq!(
            windows,
            [
                Path::new("C:/Users/me/AppData/Local/Programs/VOICEVOX/vv-engine/run.exe"),
                Path::new("C:/Program Files/VOICEVOX/vv-engine/run.exe"),
            ]
        );
        let mac = bundled_engine_candidates(false, None, None, Some(Path::new("/Users/me")));
        assert_eq!(
            mac,
            [
                Path::new("/Applications/VOICEVOX.app/Contents/Resources/vv-engine/run"),
                Path::new("/Users/me/Applications/VOICEVOX.app/Contents/Resources/vv-engine/run"),
            ]
        );
    }

    #[test]
    fn vvpp_packages_are_found_by_the_official_engine_manifest_alone() {
        let root = tempfile::tempdir().unwrap();
        let package = |name: &str, uuid: &str, command: &str| {
            let folder = root.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(
                folder.join("engine_manifest.json"),
                serde_json::json!({ "uuid": uuid, "command": command }).to_string(),
            )
            .unwrap();
            std::fs::write(folder.join("run.exe"), b"").unwrap();
            folder
        };
        let official = package("VOICEVOX_Engine+1", VOICEVOX_ENGINE_UUID, "run.exe");
        package("Other+2", "00000000-0000-0000-0000-000000000000", "run.exe");
        package("Escaping+3", VOICEVOX_ENGINE_UUID, "../run.exe");
        package("Missing+4", VOICEVOX_ENGINE_UUID, "engine.exe");
        assert_eq!(vvpp_engines(root.path()), [official.join("run.exe")]);
        assert!(vvpp_engines(&root.path().join("absent")).is_empty());
    }

    /// Answers every request with `version` as a VOICEVOX Engine would, until dropped.
    fn fake_engine(version: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = [0_u8; 1024];
                let _ = stream.read(&mut request);
                let body = format!("\"{version}\"");
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    fn unused_url() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    }

    #[test]
    fn an_engine_started_elsewhere_is_used_but_never_stopped() {
        let url = fake_engine("0.26.2");
        let supervisor = VoicevoxSupervisor::default();
        assert_eq!(
            supervisor.status(&url).state,
            VoicevoxEngineState::Running {
                version: "0.26.2".into(),
                pid: None
            }
        );
        assert!(supervisor.ensure_running(&url).is_ok());
        assert!(matches!(
            supervisor.stop(&url),
            Err(VoicevoxEngineError::External(_))
        ));
        assert!(matches!(
            supervisor.start(&url),
            Err(VoicevoxEngineError::External(_))
        ));
    }

    #[test]
    fn nothing_is_started_when_starting_is_off_or_nothing_is_installed() {
        let url = unused_url();
        let supervisor = VoicevoxSupervisor::default();
        supervisor.set_preferences(VoicevoxPreferences {
            engine: Some(PathBuf::from("/no/such/voicevox/run")),
            start_when_needed: false,
        });
        assert!(supervisor.ensure_running(&url).is_ok());
        assert_eq!(supervisor.status(&url).state, VoicevoxEngineState::Stopped);

        // On, but the chosen executable is gone: the render reports the connection instead.
        supervisor.set_preferences(VoicevoxPreferences {
            engine: Some(PathBuf::from("/no/such/voicevox/run")),
            start_when_needed: true,
        });
        assert!(supervisor.ensure_running(&url).is_ok());
        assert!(matches!(
            supervisor.start(&url),
            Err(VoicevoxEngineError::Missing(_))
        ));
        assert!(!supervisor.stop(&url).unwrap());
    }

    #[test]
    fn a_remote_engine_is_never_started() {
        let supervisor = VoicevoxSupervisor::default();
        assert!(matches!(
            supervisor.start("http://192.0.2.1:50021"),
            Err(VoicevoxEngineError::NotLocal(_))
        ));
        // A render through a remote connection is left to report its own connection.
        assert!(supervisor.ensure_running("http://192.0.2.1:50021").is_ok());
    }

    #[test]
    fn a_started_process_that_exits_is_reported_rather_than_waited_for() {
        // Any executable that exits at once stands in for an Engine that crashed while loading.
        let executable = std::env::current_exe().unwrap();
        let url = unused_url();
        let supervisor = VoicevoxSupervisor::default();
        supervisor.set_preferences(VoicevoxPreferences {
            engine: Some(executable),
            start_when_needed: true,
        });
        let error = supervisor.ensure_running(&url).unwrap_err();
        assert!(matches!(error, VoicevoxEngineError::Exited(_)), "{error}");
        assert_eq!(supervisor.status(&url).state, VoicevoxEngineState::Stopped);
    }

    /// Starts, restarts and stops the Engine this machine has installed, on a spare port.
    #[test]
    #[ignore = "needs VOICEVOX installed; run with --ignored"]
    fn the_installed_engine_starts_restarts_and_stops() {
        let url = "http://127.0.0.1:50121";
        let supervisor = VoicevoxSupervisor::default();
        assert!(
            supervisor.preferences().executable().is_some(),
            "no VOICEVOX Engine installed"
        );
        supervisor.ensure_running(url).unwrap();
        let first = match supervisor.status(url).state {
            VoicevoxEngineState::Running { pid: Some(pid), .. } => pid,
            other => panic!("{other:?}"),
        };
        let second = supervisor.restart(url).unwrap();
        assert_ne!(first, second);
        supervisor.wait_until_ready(url, START_TIMEOUT).unwrap();
        assert!(supervisor.stop(url).unwrap());
        assert_eq!(supervisor.status(url).state, VoicevoxEngineState::Stopped);
    }
}
