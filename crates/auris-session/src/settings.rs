//! Preferences that outlive a session, and where they are kept.
//!
//! These are *application* settings, not document settings: which audio device to open, at what
//! rate. A project file never carries them, because the machine that opens the file is rarely
//! the machine that wrote it.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use auris_i18n::Language;
use auris_io::{
    AudioExportFormat, AudioExportSettings, Mp3Bitrate, VorbisQuality, WavBitDepth,
    WavExportSettings,
};
use serde::{Deserialize, Serialize};

use crate::error::SessionError;

mod toolbar;
pub use toolbar::{ToolbarEntry, ToolbarItem, ToolbarPreferences};

/// Folder name used under the user's configuration directory.
const APP_FOLDER: &str = "auris-studio";

/// Preference files are hand-editable, but none should approach this eight-megabyte ceiling.
const CONFIG_TEXT_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// Serialises final-file reads and publication inside this process.
///
/// Windows cannot replace a destination while another thread still has it open. An atomic rename
/// prevents partial contents, but it does not by itself prevent that sharing violation, so readers
/// and the short publication step use the same lock. Staging and synchronising the private sibling
/// remain concurrent.
static CONFIG_FILE_LOCK: Mutex<()> = Mutex::new(());

/// Reads a small UTF-8 configuration file without trusting a stale pathname size check.
///
/// The opened handle supplies both metadata and bytes. The `take` limit catches a file that grows
/// after metadata was read and prevents a corrupt preference from exhausting memory at startup.
pub fn read_config_text(path: &Path) -> std::io::Result<String> {
    let _read = CONFIG_FILE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > CONFIG_TEXT_MAX_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "configuration file is larger than 8 MiB",
        ));
    }
    let mut text = String::new();
    text.try_reserve_exact(size as usize)
        .map_err(|_| std::io::Error::other("not enough memory to read configuration file"))?;
    file.take(CONFIG_TEXT_MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > CONFIG_TEXT_MAX_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "configuration file grew beyond 8 MiB while it was read",
        ));
    }
    Ok(text)
}

/// Reads a file that [`write_file_atomic`] publishes, refusing one larger than `limit` bytes.
///
/// Every reader of such a file goes through here or through [`read_config_text`], never
/// `std::fs::read`: on Windows the publishing rename fails with `PermissionDenied` for as long as
/// another thread has the destination open, so the read holds the lock the rename takes. A file
/// over `limit`, including one that grows past it while it is read, is
/// [`std::io::ErrorKind::FileTooLarge`], for the caller to word in its own terms.
pub fn read_published_file(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let too_large = || {
        std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            format!("file is larger than {limit} bytes"),
        )
    };
    let _read = CONFIG_FILE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(|_| std::io::Error::other("not enough memory to read the file"))?;
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Writes configuration bytes through a private sibling and atomically replaces `path`.
///
/// The eight-megabyte ceiling is for hand-editable preferences. Machine-managed files with
/// their own budgets — agent transcripts allow 64 MiB — use [`write_file_atomic`] directly.
pub fn write_config_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.len() as u64 > CONFIG_TEXT_MAX_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "configuration file is larger than 8 MiB",
        ));
    }
    write_file_atomic(path, bytes)
}

/// Writes bytes through a private sibling and atomically replaces `path`, with no size ceiling.
///
/// The temporary file is exclusively created and synchronised before the short publication step,
/// so a crash cannot leave a partially truncated settings or conversation file. The caller must
/// create the parent directory and enforce its own budget before calling this function.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.flush()?;
    staged.as_file().sync_all()?;

    let _publish = CONFIG_FILE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    staged
        .persist(path)
        .map(drop)
        .map_err(|error| error.error)?;
    sync_config_parent(parent)
}

#[cfg(unix)]
pub(crate) fn sync_config_parent(parent: &Path) -> std::io::Result<()> {
    // On Unix, making the rename durable requires flushing the directory entry as well as the
    // staged file. Windows has no equivalent operation through Rust's portable File API.
    File::open(parent)?.sync_all()
}

#[cfg(not(unix))]
pub(crate) fn sync_config_parent(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Environment variable naming the configuration directory outright.
pub const CONFIG_DIR_VAR: &str = "AURIS_CONFIG_DIR";

/// Audio backend preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioPreferences {
    /// Audio backend name. `None` selects the platform default.
    pub host: Option<String>,
    /// Output device to open, by name. `None` follows the system default.
    pub device: Option<String>,
    /// Input device to record from, by name. `None` follows the system default.
    ///
    /// ASIO uses the output's driver; the session normalizes this field to match `device`.
    /// Other hosts keep their own field: recording through an interface while listening on
    /// the laptop's own output is the ordinary arrangement, not the exotic one. The rate and
    /// block size are not repeated — a take asks for the project's rate and the same block size
    /// as playback, and a second pair of controls for numbers nobody would set differently would
    /// be two more things to get wrong.
    pub input_device: Option<String>,
    /// Sample rate to request. `None` takes whatever the device prefers.
    pub sample_rate: Option<u32>,
    /// Callback size to request, in frames.
    pub block_frames: u32,
    /// Measured corrections to where a take lands, one per arrangement of devices.
    ///
    /// The round trip `auris_engine::capture` takes off a take is what the operating system
    /// *reports*, and a report leaves out whatever happens past the driver: a USB interface's
    /// converters, a Bluetooth headset's buffering. [`Session::start_input_calibration`]
    /// measures what is left over, and only the entry whose devices are the ones open now is
    /// applied — a figure measured through one interface says nothing about another.
    ///
    /// [`Session::start_input_calibration`]: crate::Session::start_input_calibration
    pub input_calibrations: Vec<InputCalibration>,
    /// How late a key of the typing keyboard arrives after it was pressed, once measured.
    ///
    /// One figure rather than one per device: the output's own latency is already read off its
    /// clock, so what is left is the keyboard, the operating system and the window's event loop,
    /// none of which changes with the audio interface. See
    /// [`Session::start_typing_calibration`](crate::Session::start_typing_calibration).
    pub typing_calibration: Option<TypingCalibration>,
    /// How late a MIDI keyboard's notes arrive against what is being heard, once measured.
    ///
    /// Measured the same way, by tapping along to a click, and kept beside it: the keyboard's
    /// own scan, its USB link and driver, and the player's habit. One figure rather than one
    /// per keyboard, because most desks have one. See
    /// [`Session::start_midi_calibration`](crate::Session::start_midi_calibration).
    pub midi_calibration: Option<TypingCalibration>,
}

/// How late the typing keyboard's notes arrive, as measured by tapping along to a click.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TypingCalibration {
    /// How much later than the click the taps arrived, in milliseconds: the median.
    ///
    /// Includes the player's own habit of pressing early or late, which is the point — what is
    /// taken off a recorded note is the distance between where it was meant to be and where it
    /// arrived, whatever made it.
    pub offset_ms: f64,
    /// The median distance of a tap from that, in milliseconds.
    pub spread_ms: f64,
}

/// A measured correction to where recorded audio lands, for one arrangement of devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputCalibration {
    /// The backend it was measured on, as [`AudioPreferences::host`] names it.
    pub host: Option<String>,
    /// The output device, as [`AudioPreferences::device`] names it.
    pub output: Option<String>,
    /// The input device, as [`AudioPreferences::input_device`] names it.
    pub input: Option<String>,
    /// The callback size it was measured at: a driver's buffering moves with it.
    pub block_frames: u32,
    /// How much later than the reported round trip a performance arrives, in milliseconds.
    ///
    /// Positive when takes landed late, which is the usual direction: something between the
    /// driver and the air that nobody reported. Negative when the report overstated it.
    pub offset_ms: f64,
    /// How far the individual clicks of the measurement strayed from it, in milliseconds.
    ///
    /// The median distance from the median, so one click that a cough landed on does not count.
    pub spread_ms: f64,
}

impl InputCalibration {
    /// Whether this was measured on the devices `audio` opens.
    pub fn applies_to(&self, audio: &AudioPreferences) -> bool {
        self.host == audio.host
            && self.output == audio.device
            && self.input == audio.input_device
            && self.block_frames == audio.block_frames
    }
}

impl Default for AudioPreferences {
    fn default() -> Self {
        Self {
            host: None,
            device: None,
            input_device: None,
            sample_rate: None,
            // ~11 ms at 48 kHz: responsive enough to audition notes against, long enough that
            // per-block overhead stays small.
            block_frames: 512,
            input_calibrations: Vec::new(),
            typing_calibration: None,
            midi_calibration: None,
        }
    }
}

impl AudioPreferences {
    /// Whether input and output must share one ASIO driver.
    pub fn uses_asio(&self) -> bool {
        self.host
            .as_deref()
            .is_some_and(|host| host.eq_ignore_ascii_case("ASIO"))
    }

    /// The measured correction for the devices these preferences open, if there is one.
    pub fn input_calibration(&self) -> Option<&InputCalibration> {
        self.input_calibrations
            .iter()
            .find(|calibration| calibration.applies_to(self))
    }

    /// Keeps `calibration`, replacing whatever was measured on the same devices before.
    pub fn set_input_calibration(&mut self, calibration: InputCalibration) {
        self.input_calibrations.retain(|kept| {
            !(kept.host == calibration.host
                && kept.output == calibration.output
                && kept.input == calibration.input
                && kept.block_frames == calibration.block_frames)
        });
        self.input_calibrations.push(calibration);
    }

    /// Forgets the correction for the devices these preferences open.
    pub fn clear_input_calibration(&mut self) {
        let current = self.clone();
        self.input_calibrations
            .retain(|kept| !kept.applies_to(&current));
    }

    /// Buffer sizes offered in a settings panel, in frames.
    pub const BLOCK_CHOICES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

    /// Sample rates offered when a device does not advertise a usable list.
    pub const RATE_CHOICES: [u32; 5] = [44_100, 48_000, 88_200, 96_000, 192_000];

    /// Latency one block represents at `sample_rate`, in milliseconds.
    ///
    /// This is the requested duration of one buffer, not measured device or round-trip latency.
    pub fn block_latency_ms(&self, sample_rate: f64) -> f64 {
        if sample_rate <= 0.0 {
            0.0
        } else {
            self.block_frames as f64 / sample_rate * 1000.0
        }
    }
}

/// Where the window was when it was last put away.
///
/// Plain numbers rather than a toolkit's rectangle, because nothing at this level may name a UI
/// toolkit — and because the file is meant to be readable by a person who has opened it to fix
/// something. The size is what the window restores to, so a maximised window that is unmaximised
/// after being reopened lands back where it was rather than filling the screen for ever.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlacement {
    /// Distance from the left of the desktop, in logical pixels.
    pub x: f32,
    /// Distance from the top of the desktop.
    pub y: f32,
    /// Width of the window.
    pub width: f32,
    /// Height of the window.
    pub height: f32,
    /// Whether it was maximised. The rectangle above is then the restore size.
    pub maximized: bool,
}

/// How a bounce is written.
///
/// Kept with the settings rather than in the document: the depth somebody masters at is a fact
/// about them and their delivery, not about the song, and a project handed to somebody else
/// should be exported the way *they* export. The desktop copies these values into its export
/// dialog and saves the confirmed choices, so a quick bounce starts with the last delivery's
/// settings without making them part of the project.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportPreferences {
    /// Container and codec used for the export.
    pub format: AudioExportFormat,
    /// Sample format written to the file.
    pub bit_depth: WavBitDepth,
    /// Add TPDF dither before quantising. Only ever applied at an integer depth — see
    /// [`Self::dither_applies`].
    pub dither: bool,
    /// Rate to render and write at. `None` uses the project's own rate.
    ///
    /// Rendering at a rate is not the same as writing one into the header: the render is done at
    /// this rate, so asking for 44.1 from a 48 kHz project resamples the whole mix rather than
    /// mislabelling it.
    pub sample_rate: Option<u32>,
    /// Constant bitrate used for MP3 output.
    pub mp3_bitrate: Mp3Bitrate,
    /// Variable-bitrate quality used for Ogg Vorbis output.
    pub vorbis_quality: VorbisQuality,
    /// Cut the silence before the first sound and after the last.
    pub trim_silence: bool,
    /// Fold the file to one channel.
    pub mono: bool,
    /// The level each file is brought to.
    pub normalize: ExportNormalize,
}

/// The levels the export dialog offers to normalise a delivery to.
///
/// A short list of presets rather than a free number: a sound effect wants its peak set, a
/// piece of music its loudness, and the values here are the ones those are delivered at.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportNormalize {
    /// Leave the level where the mix put it.
    #[default]
    Off,
    /// Sample peak at -1 dBFS.
    PeakMinus1,
    /// Sample peak at -3 dBFS.
    PeakMinus3,
    /// Integrated loudness of -16 LUFS, the usual target for game music and streaming.
    Lufs16,
    /// Integrated loudness of -23 LUFS (EBU R 128, broadcast).
    Lufs23,
}

impl ExportNormalize {
    /// Every preset, in the order the dialog shows them.
    pub const CHOICES: [Self; 5] = [
        Self::Off,
        Self::PeakMinus1,
        Self::PeakMinus3,
        Self::Lufs16,
        Self::Lufs23,
    ];

    /// The normalisation this preset asks for, if any.
    pub fn normalize(self) -> Option<crate::Normalize> {
        match self {
            Self::Off => None,
            Self::PeakMinus1 => Some(crate::Normalize::Peak { dbfs: -1.0 }),
            Self::PeakMinus3 => Some(crate::Normalize::Peak { dbfs: -3.0 }),
            Self::Lufs16 => Some(crate::Normalize::Loudness { lufs: -16.0 }),
            Self::Lufs23 => Some(crate::Normalize::Loudness { lufs: -23.0 }),
        }
    }
}

impl ExportPreferences {
    /// Common high-quality rates offered for MP3 output.
    pub const MP3_RATE_CHOICES: [u32; 3] = [32_000, 44_100, 48_000];

    /// Whether dither can do anything at the chosen depth.
    ///
    /// A float file stores what the render produced, so there is nothing to dither *to*. The
    /// switch is shown greyed rather than hidden, because a control that disappears when a
    /// neighbour moves reads as a bug in the window.
    pub fn dither_applies(&self) -> bool {
        self.format.has_bit_depth() && self.bit_depth.is_integer()
    }

    /// Makes dependent choices valid after changing the output format.
    pub fn normalize_for_project_rate(&mut self, project_rate: f64) {
        if matches!(self.format, AudioExportFormat::Flac)
            && matches!(self.bit_depth, WavBitDepth::Float32)
        {
            self.bit_depth = WavBitDepth::Int24;
        }
        let effective_rate = self
            .sample_rate
            .unwrap_or_else(|| project_rate.round().max(1.0) as u32);
        if !self.format.supports_sample_rate(effective_rate) {
            self.sample_rate = Some(44_100);
        }
    }

    /// What the chosen trimming, mono fold and normalisation do to each file.
    pub fn shaping(&self) -> crate::DeliveryShaping {
        crate::DeliveryShaping {
            trim_silence: self.trim_silence,
            mono: self.mono,
            normalize: self.normalize.normalize(),
        }
    }

    /// Settings for the selected encoder, at the rate the render actually ran at.
    pub fn audio_settings(&self, rendered_rate: f64) -> AudioExportSettings {
        AudioExportSettings {
            format: self.format,
            bit_depth: self.bit_depth,
            sample_rate: rendered_rate.round().max(1.0) as u32,
            dither: self.dither && self.dither_applies(),
            mp3_bitrate: self.mp3_bitrate,
            vorbis_quality: self.vorbis_quality,
            loop_points: None,
        }
    }

    /// The settings a WAV writer should be given, at the rate the render actually ran at.
    ///
    /// The rate is passed in rather than read from here because those two can disagree: a render
    /// that could not be run at the asked-for rate must not be labelled with it.
    pub fn wav_settings(&self, rendered_rate: f64) -> WavExportSettings {
        let settings = self.audio_settings(rendered_rate);
        WavExportSettings {
            bit_depth: settings.bit_depth,
            sample_rate: settings.sample_rate,
            dither: settings.dither,
        }
    }
}

/// How much deliberate reasoning the agent asks a model to use.
///
/// `Default` leaves the request untouched. The other values are sent in the provider's native
/// request format; a provider or model may reject levels it does not implement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    /// Keep the model or server default.
    #[default]
    Default,
    /// Disable deliberate reasoning when the model supports doing so.
    None,
    /// Use the smallest reasoning budget.
    Minimal,
    /// Use a low reasoning budget.
    Low,
    /// Use a medium reasoning budget.
    Medium,
    /// Use a high reasoning budget.
    High,
    /// Use an extra-high reasoning budget.
    Xhigh,
    /// Use the provider's maximum reasoning budget.
    Max,
}

impl From<ReasoningEffort> for atelier_bridge::ReasoningEffort {
    fn from(value: ReasoningEffort) -> Self {
        match value {
            ReasoningEffort::Default => Self::Default,
            ReasoningEffort::None => Self::None,
            ReasoningEffort::Minimal => Self::Minimal,
            ReasoningEffort::Low => Self::Low,
            ReasoningEffort::Medium => Self::Medium,
            ReasoningEffort::High => Self::High,
            ReasoningEffort::Xhigh => Self::Xhigh,
            ReasoningEffort::Max => Self::Max,
        }
    }
}

impl From<atelier_bridge::ReasoningEffort> for ReasoningEffort {
    fn from(value: atelier_bridge::ReasoningEffort) -> Self {
        match value {
            atelier_bridge::ReasoningEffort::Default => Self::Default,
            atelier_bridge::ReasoningEffort::None => Self::None,
            atelier_bridge::ReasoningEffort::Minimal => Self::Minimal,
            atelier_bridge::ReasoningEffort::Low => Self::Low,
            atelier_bridge::ReasoningEffort::Medium => Self::Medium,
            atelier_bridge::ReasoningEffort::High => Self::High,
            atelier_bridge::ReasoningEffort::Xhigh => Self::Xhigh,
            atelier_bridge::ReasoningEffort::Max => Self::Max,
        }
    }
}

impl ReasoningEffort {
    /// The lowercase value used by provider APIs and command-line flags.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// Parse the provider-facing spelling of a reasoning effort.
    pub fn named(value: &str) -> Option<Self> {
        Some(match value {
            "default" | "auto" => Self::Default,
            "none" | "off" => Self::None,
            "minimal" => Self::Minimal,
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            "xhigh" => Self::Xhigh,
            "max" => Self::Max,
            _ => return None,
        })
    }
}

/// Ollama connection and workshop scheduling preferences, in minutes except for concurrency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OllamaSettings {
    /// Minutes to retain the model. Negative keeps it loaded, zero unloads immediately.
    pub keep_alive: i32,
    /// Maximum time without a streaming event.
    pub idle_minutes: u32,
    /// Base production time allowed per candidate attempt.
    pub candidate_minutes: u32,
    /// Number of candidates allowed to run concurrently.
    pub parallel: u32,
}

impl Default for OllamaSettings {
    fn default() -> Self {
        Self {
            keep_alive: 30,
            idle_minutes: 20,
            candidate_minutes: 120,
            parallel: 1,
        }
    }
}

impl OllamaSettings {
    /// Apply the supported bounds to hand-edited preferences.
    pub fn bounded(self) -> Self {
        Self {
            keep_alive: self.keep_alive.clamp(-1, 1440),
            idle_minutes: self.idle_minutes.clamp(1, 1440),
            candidate_minutes: self.candidate_minutes.clamp(1, 1440),
            parallel: self.parallel.clamp(1, 3),
        }
    }

    /// Idle budget shared by the streaming driver and agent watchdog.
    pub fn idle_timeout(self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.bounded().idle_minutes) * 60)
    }
}

/// How the built-in agent dials a language model.
///
/// A fact about the machine, like a plugin folder: which server answers, and as which model.
/// `auris-agent` reads these as its flag defaults and the desktop's agent panel reads them as
/// its whole configuration, so setting them once points both doors at the same place. Strings
/// rather than richer types on purpose — the *agent* is where a provider name is validated,
/// and a preference file should not go stale because that list grew.
///
/// The API key is *named*, never stored: `api_key_env` is which environment variable to read,
/// and the value stays in the environment where it was put.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentPreferences {
    /// Native Ollama requests and candidate workers.
    pub ollama: OllamaSettings,
    /// Auris tool calls allowed per user request or candidate attempt. Absent uses 1000.
    /// Hand-edited values are clamped to 100 through 10000.
    pub max_tool_calls: Option<u32>,
    /// Failed attempts allowed per tool and argument signature in one turn. Absent uses five.
    /// Auris-managed tool loops clamp hand-edited values to 1 through 20.
    pub max_tool_failures: Option<u8>,
    /// Replacement live-agent system prompt. Blank uses the current built-in prompt.
    /// Shared by all backends; independent of permission policy and reviewer instructions.
    pub system_prompt: String,
    /// API configuration to rediscover after choosing a model on another backend.
    pub discovery_endpoint: Option<AgentEndpoint>,
    /// Conversation runtime: empty or "rig", "codex", "claude", "opencode", or "antigravity".
    pub backend: String,
    /// Optional native Codex executable path. Empty searches the installed CLI.
    pub codex_path: String,
    /// Optional native Claude Code executable path. Empty searches PATH and the native install.
    pub claude_path: String,
    /// Optional native OpenCode executable path. Empty searches PATH and standard installs.
    pub opencode_path: String,
    /// Optional Antigravity CLI executable path. Empty searches PATH and `.local/bin`.
    pub antigravity_path: String,
    /// Data-driven CLI executable path overrides keyed by [`ExternalAgentApp::cli_path_key`].
    ///
    /// Supplants fixed per-agent path fields so new agents added in `atelier-bridge` work
    /// automatically without schema changes. Legacy fixed fields above remain populated and are
    /// migrated on load for backward compatibility with older `settings.json` files.
    #[serde(default)]
    pub external_cli_paths: CliPaths,
    /// Live agent mode and operation allow/deny rules, including the embedded live MCP.
    pub policy: crate::agent_policy::Policy,
    /// Auto-compaction threshold in percent; absent means 85, zero disables it.
    pub auto_compact_percent: Option<u8>,
    /// Ollama request context window. Absent uses 32768 tokens, independently of server defaults.
    pub context_tokens: Option<u32>,
    /// Ollama output limit per response. Absent uses 4096 tokens.
    pub output_tokens: Option<u32>,
    /// Ollama thinking override; absent keeps the model's default.
    ///
    /// Kept for settings written before `effort` existed. New controls write `effort` and clear
    /// this field.
    pub thinking: Option<bool>,
    /// Requested reasoning effort. `Default` keeps the provider or model default.
    pub effort: ReasoningEffort,
    /// Request the backend's faster service tier independently of reasoning effort.
    /// Availability and additional usage charges are determined by the provider.
    pub fast_mode: bool,
    /// The API dialect: "ollama", or "openai" for any OpenAI-compatible endpoint. Empty means
    /// ollama.
    pub provider: String,
    /// The model to ask for, in the provider's own naming. Empty means not configured.
    pub model: String,
    /// Base URL override. Empty uses the provider's default.
    pub url: String,
    /// Environment variable holding the API key. Empty means no key.
    pub api_key_env: String,
    /// Preferred external coding agent desktop app launched from Auris Studio.
    #[serde(default = "default_external_agent")]
    pub external_agent: ExternalAgentApp,
    /// Inherit MCP servers already configured in host CLI backends (Codex, Claude Code,
    /// OpenCode, and Antigravity). External MCP calls remain subject to the approval policy.
    #[serde(default)]
    pub inherit_cli_mcp: bool,
    /// Inherit skills already installed in host CLI backends (Codex, Claude Code, OpenCode,
    /// and Antigravity).
    #[serde(default)]
    pub inherit_cli_skills: bool,
    /// Live tools left out of the catalog a worker offers its model, by tool name. Never saved:
    /// a caller that runs a narrower agent, such as a workshop composer, sets it on its own copy.
    #[serde(skip)]
    pub withheld_tools: Vec<String>,
}

fn default_external_agent() -> ExternalAgentApp {
    ExternalAgentApp::CodexDesktop
}

impl Default for AgentPreferences {
    fn default() -> Self {
        Self {
            ollama: OllamaSettings::default(),
            max_tool_calls: None,
            max_tool_failures: None,
            system_prompt: String::new(),
            discovery_endpoint: None,
            backend: String::new(),
            codex_path: String::new(),
            claude_path: String::new(),
            opencode_path: String::new(),
            antigravity_path: String::new(),
            external_cli_paths: CliPaths::default(),
            policy: crate::agent_policy::Policy::default(),
            auto_compact_percent: None,
            context_tokens: None,
            output_tokens: None,
            thinking: None,
            effort: ReasoningEffort::default(),
            fast_mode: false,
            provider: String::new(),
            model: String::new(),
            url: String::new(),
            api_key_env: String::new(),
            external_agent: default_external_agent(),
            inherit_cli_mcp: false,
            inherit_cli_skills: false,
            withheld_tools: Vec::new(),
        }
    }
}

pub use atelier_bridge::{AgentVendor, CLI_PATH_SPECS, CliPathSpec, CliPaths, ExternalAgentApp};

/// A configured API connection, independent of the currently selected model's runtime.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentEndpoint {
    /// API dialect: `ollama` or `openai`.
    pub provider: String,
    /// Optional base URL override.
    pub url: String,
    /// Environment variable containing the API key, never the key itself.
    pub api_key_env: String,
}

impl AgentPreferences {
    /// Returns the merged [`CliPaths`] map, backfilling any empty entries from the legacy fixed
    /// CLI path fields (`codex_path`, `claude_path`, `opencode_path`, `antigravity_path`).
    pub fn cli_paths(&self) -> CliPaths {
        let mut paths = self.external_cli_paths.clone();
        for (key, legacy) in [
            ("codex", self.codex_path.as_str()),
            ("claude", self.claude_path.as_str()),
            ("opencode", self.opencode_path.as_str()),
            ("antigravity", self.antigravity_path.as_str()),
        ] {
            if paths.get(key).is_empty() && !legacy.trim().is_empty() {
                paths.set(key, legacy);
            }
        }
        paths
    }

    /// Updates a single CLI path override in [`Self::external_cli_paths`] and keeps the matching
    /// legacy field synchronized for older backends and serialized settings compatibility.
    pub fn set_cli_path(&mut self, key: &str, value: impl Into<String>) {
        let trimmed = value.into().trim().to_string();
        self.external_cli_paths.set(key, trimmed.clone());
        match key {
            "codex" => self.codex_path = trimmed,
            "claude" => self.claude_path = trimmed,
            "opencode" => self.opencode_path = trimmed,
            "antigravity" => self.antigravity_path = trimmed,
            _ => {}
        }
    }

    /// Replaces [`Self::external_cli_paths`] with `paths` and synchronizes the legacy fixed fields.
    pub fn apply_cli_paths(&mut self, paths: &CliPaths) {
        self.external_cli_paths = paths.clone();
        self.codex_path = paths.get("codex").to_owned();
        self.claude_path = paths.get("claude").to_owned();
        self.opencode_path = paths.get("opencode").to_owned();
        self.antigravity_path = paths.get("antigravity").to_owned();
    }

    /// Migrates legacy fixed CLI path fields into [`Self::external_cli_paths`] (and mirrors
    /// `external_cli_paths` back into empty legacy fields) after loading `settings.json`.
    pub fn migrate_legacy_cli_paths(&mut self) {
        let merged = self.cli_paths();
        self.apply_cli_paths(&merged);
    }

    /// Effective tool-call allowance shared by the agent panel and song workshop.
    pub fn tool_call_limit(&self) -> usize {
        self.max_tool_calls.unwrap_or(1000).clamp(100, 10000) as usize
    }
    /// Effective failure budget for one tool and normalized argument signature.
    pub fn tool_failure_limit(&self) -> usize {
        usize::from(self.max_tool_failures.unwrap_or(5).clamp(1, 20))
    }
    /// Whether this connection exposes a native fast service tier.
    pub fn supports_fast_mode(&self) -> bool {
        matches!(self.backend.as_str(), "codex" | "claude")
            || (matches!(self.backend.as_str(), "" | "rig")
                && self.provider == "openai"
                && (self.url.trim().is_empty()
                    || url::Url::parse(self.url.trim()).is_ok_and(|url| {
                        url.scheme() == "https" && url.host_str() == Some("api.openai.com")
                    })))
    }

    /// Whether enough is set for the agent to place a call at all.
    ///
    /// The model is the one field with no sensible default — everything else falls back.
    pub fn is_configured(&self) -> bool {
        !self.model.trim().is_empty()
    }

    /// Take over another surface's model choice: the route, the model and its reasoning.
    ///
    /// The choice is what the editor's agent and the song workshop share, so that whichever was
    /// used last is what both open with next time. Everything else — paths, permissions,
    /// limits, the system prompt — stays as this side has it.
    pub fn adopt_choice(&mut self, from: &AgentPreferences) {
        self.backend.clone_from(&from.backend);
        self.provider.clone_from(&from.provider);
        self.url.clone_from(&from.url);
        self.api_key_env.clone_from(&from.api_key_env);
        if from.discovery_endpoint.is_some() {
            self.discovery_endpoint.clone_from(&from.discovery_endpoint);
        }
        self.model.clone_from(&from.model);
        self.effort = from.effort;
        self.thinking = from.thinking;
        self.fast_mode = from.fast_mode;
    }
}

#[cfg(test)]
mod agent_choice_tests {
    use super::{AgentEndpoint, AgentPreferences, ReasoningEffort};

    #[test]
    fn adopting_a_choice_moves_the_route_and_reasoning_but_nothing_else() {
        let mut saved = AgentPreferences {
            backend: "rig".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "MY_KEY".into(),
            model: "old".into(),
            codex_path: "C:/Tools/codex.exe".into(),
            system_prompt: "custom".into(),
            max_tool_calls: Some(200),
            ..Default::default()
        };
        let chosen = AgentPreferences {
            backend: "codex".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "MY_KEY".into(),
            model: "gpt-fixture".into(),
            effort: ReasoningEffort::High,
            fast_mode: true,
            ..Default::default()
        };
        saved.adopt_choice(&chosen);
        assert_eq!(saved.backend, "codex");
        assert_eq!(saved.model, "gpt-fixture");
        assert_eq!(saved.effort, ReasoningEffort::High);
        assert!(saved.fast_mode);
        assert_eq!(saved.codex_path, "C:/Tools/codex.exe");
        assert_eq!(saved.system_prompt, "custom");
        assert_eq!(saved.max_tool_calls, Some(200));
    }

    #[test]
    fn a_choice_without_a_discovery_endpoint_keeps_the_saved_one() {
        let endpoint = AgentEndpoint {
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "MY_KEY".into(),
        };
        let mut saved = AgentPreferences {
            discovery_endpoint: Some(endpoint.clone()),
            ..Default::default()
        };
        saved.adopt_choice(&AgentPreferences {
            model: "m".into(),
            ..Default::default()
        });
        assert_eq!(saved.discovery_endpoint, Some(endpoint));
    }
}

#[cfg(test)]
mod agent_failure_limit_tests {
    use super::AgentPreferences;

    #[test]
    fn tool_call_limit_defaults_and_round_trips_with_bounded_hand_edits() {
        let mut prefs: AgentPreferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.tool_call_limit(), 1000);
        for (stored, expected) in [(0, 100), (100, 100), (2000, 2000), (u32::MAX, 10000)] {
            prefs.max_tool_calls = Some(stored);
            let restored: AgentPreferences =
                serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
            assert_eq!(restored.tool_call_limit(), expected);
        }
    }

    #[test]
    fn old_settings_default_to_five_and_hand_edits_are_bounded() {
        let mut prefs: AgentPreferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.tool_failure_limit(), 5);
        for (stored, expected) in [(0, 1), (1, 1), (8, 8), (20, 20), (255, 20)] {
            prefs.max_tool_failures = Some(stored);
            let restored: AgentPreferences =
                serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
            assert_eq!(restored.tool_failure_limit(), expected);
        }
    }
}

/// The piano roll's independent snap grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PianoRollGrid {
    /// Follow the ruler's visible subdivision as the editor is zoomed.
    #[default]
    Smart,
    /// One bar in the time signature at the edit position.
    Bar,
    /// One beat in the time signature at the edit position.
    Beat,
    /// Follow the project's division setting.
    Division,
    /// A whole note.
    Whole,
    /// A half note.
    Half,
    /// A quarter note.
    Quarter,
    /// An eighth note.
    Eighth,
    /// A sixteenth note.
    Sixteenth,
    /// A thirty-second note.
    ThirtySecond,
    /// A sixty-fourth note.
    SixtyFourth,
    /// A whole-note triplet.
    WholeTriplet,
    /// A half-note triplet.
    HalfTriplet,
    /// A quarter-note triplet.
    QuarterTriplet,
    /// An eighth-note triplet.
    EighthTriplet,
    /// A sixteenth-note triplet.
    SixteenthTriplet,
    /// A thirty-second-note triplet.
    ThirtySecondTriplet,
    /// A sixty-fourth-note triplet.
    SixtyFourthTriplet,
    /// Free editing at the document's one-tick resolution.
    Off,
}

/// Everything the application remembers between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether the optional desktop setup guide has been dismissed or completed.
    pub setup_guide_seen: bool,
    /// Audio backend preferences.
    pub audio: AudioPreferences,
    /// Interface language. `None` follows the system.
    ///
    /// The *window's* language, and no other frontend's: `auris` prints English whatever this
    /// says, because a terminal cannot promise to render anything else. It stays down here rather
    /// than in `auris-gpui` because it is a preference like the sample rate — a fact about the
    /// installation, kept where every frontend can read it — and because a second frontend with a
    /// window of its own should find it already answered.
    pub language: Option<Language>,
    /// Keep a recovery snapshot in private working storage as the document changes.
    ///
    /// On unless turned off. The snapshot never replaces the user-chosen project file; see
    /// [`should_autosave`](crate::session::should_autosave).
    pub autosave: bool,
    /// Let the editor render and measure the song in the background after an edit, for the
    /// music linter's audio rules.
    ///
    /// On by default. It runs only once the document has held still after a change and nothing
    /// else is playing or rendering; see [`crate::lint`].
    pub background_lint: bool,
    /// Check for and install desktop updates automatically when a release is available.
    ///
    /// On by default. Older settings files omit this field and receive the default so the
    /// updater is enabled for existing installations as well.
    pub auto_update: bool,
    /// Send a system notification when a long-running task finishes while the window is not
    /// focused.
    ///
    /// On by default. Older settings files omit this field and receive the default so desktop
    /// notifications remain enabled unless turned off.
    pub desktop_notifications: bool,
    /// Snap a note's right edge to the piano roll's editing grid while it is dragged.
    ///
    /// On by default. This is an editing preference rather than project data: two people can
    /// shape the same notes with different pointer behaviour without changing the file merely by
    /// opening it.
    pub snap_note_lengths: bool,
    /// Piano-roll grid, independent of the arrangement's division.
    pub piano_roll_grid: PianoRollGrid,
    /// Preserve off-grid timing when dragging notes or their ends. Defaults to absolute snapping.
    pub relative_note_snap: bool,
    /// Visibility and ordering of the desktop toolbar's controls.
    pub toolbar: ToolbarPreferences,
    /// How a bounce is written.
    pub export: ExportPreferences,
    /// How a note-roll video looks.
    ///
    /// A person's taste rather than a song's property, like [`Self::export`]: the next project's
    /// video starts from the look the last one ended with.
    pub video: auris_video::NoteRollStyle,
    /// Where the window was when it was last put away. `None` on a first run.
    pub window: Option<WindowPlacement>,
    /// Projects opened lately, most recent first.
    ///
    /// Capped at [`Settings::RECENT`]. A path rather than a handle, so a project moved or
    /// deleted since simply fails to open and says so — checking the disk to draw a menu would
    /// mean waking a sleeping network share every time somebody looked at File.
    pub recent: Vec<PathBuf>,
    /// Extra places to look for CLAP plugins, on top of the conventional folders.
    ///
    /// Each is a `.clap` taken as it stands or a directory walked for them. Kept here rather
    /// than in the document because a plugin folder is a fact about the machine: a project
    /// carried to another one names the plugins it uses, and where *that* machine keeps them is
    /// that machine's business.
    pub plugin_paths: Vec<PathBuf>,
    /// Folder holding a compiled Japanese dictionary — a prebuilt `naist-jdic` — for reading
    /// kanji lyrics on a singer track.
    ///
    /// A fact about the machine for the reason a plugin folder is: kana lyrics need nothing
    /// installed, and a document written with kanji opens fine on a machine without this — only
    /// the command that turns *new* kanji into phonemes asks for it, and it names this setting
    /// when it is missing.
    pub japanese_dictionary: Option<PathBuf>,
    /// Where a singer voice's inference runs: on the GPU when one is offered, or on the CPU.
    ///
    /// Auto by default, which sings on the GPU wherever the runtime has one to offer —
    /// DirectML on Windows, Core ML on macOS — and on the CPU everywhere else. A machine
    /// fact like the device above it: the same project renders through whichever of these
    /// the machine that opens it prefers, and a frozen take keeps what it was sung with.
    pub singer_acceleration: auris_singer::Acceleration,
    /// Extra folders holding singer voice models, on top of the `Voices` library folders.
    ///
    /// Each is a directory searched for supported voice entries by
    /// [`crate::library::installed_voices_in`] — the [`Self::plugin_paths`] arrangement,
    /// and a fact about the machine for the same reason: a voice is hundreds of
    /// megabytes somebody keeps where they keep it, and registering it in the library means
    /// remembering where it lies, never copying it.
    pub voice_paths: Vec<PathBuf>,
    /// The local VOICEVOX Engine Auris may start, stop and restart.
    pub voicevox: crate::voicevox_engine::VoicevoxPreferences,
    /// How the built-in agent dials a language model.
    pub agent: AgentPreferences,
    /// MIDI keyboards, and what a note take does with what they play.
    pub midi: MidiPreferences,
    /// Manual library family/icon corrections, keyed by stable source identity.
    pub sound_icons: std::collections::BTreeMap<String, crate::SoundIcon>,
}

/// How hard a key has to be struck for how loud a note.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VelocityCurve {
    /// As the keyboard reads it.
    #[default]
    Linear,
    /// A light touch plays louder — for stiff keys, whose top is out of reach.
    Soft,
    /// A light touch plays quieter — for a heavy hand.
    Hard,
    /// Every note at the same velocity.
    Fixed,
}

impl VelocityCurve {
    /// Every curve, in the order a picker lists them.
    pub const ALL: [Self; 4] = [Self::Linear, Self::Soft, Self::Hard, Self::Fixed];

    /// The engine's reading of this curve.
    pub fn response(self) -> auris_engine::VelocityResponse {
        use auris_engine::VelocityResponse;
        match self {
            Self::Linear => VelocityResponse::Curve(1.0),
            Self::Soft => VelocityResponse::Curve(0.6),
            Self::Hard => VelocityResponse::Curve(1.6),
            Self::Fixed => VelocityResponse::Fixed(crate::DEFAULT_VELOCITY),
        }
    }
}

/// MIDI keyboards, and what a note take does with what they play.
///
/// A fact about this machine and its player, not about a song: which keyboards are plugged in,
/// how heavy their keys are, how somebody likes to record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiPreferences {
    /// Whether MIDI keyboards are listened to at all.
    pub enabled: bool,
    /// Inputs not to listen to, by name: a control surface that sends notes, a loopback port.
    pub ignored_inputs: Vec<String>,
    /// How hard a key has to be struck for how loud a note.
    pub velocity: VelocityCurve,
    /// How many octaves up (below zero, down) every key sounds from the note it sends.
    ///
    /// Kept rather than reset on launch: a small keyboard is usually moved to where its owner
    /// plays, and finding it back at the factory octave every morning would be a chore.
    pub octave: i8,
    /// What a note take does with what was there before it.
    pub record_mode: crate::NoteRecordMode,
    /// The grid a note take is pulled to, as notes to a whole note: 4 is quarters, 16
    /// sixteenths, 12 and 24 triplets. Zero leaves a take as it was played.
    pub quantize_division: u32,
    /// How far towards the grid, 0 to 1.
    pub quantize_strength: f32,
    /// Whether a note take also follows the microphone, writing down what is sung or hummed.
    pub voice_input: bool,
}

impl Default for MidiPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            ignored_inputs: Vec::new(),
            velocity: VelocityCurve::default(),
            octave: 0,
            record_mode: crate::NoteRecordMode::default(),
            quantize_division: 0,
            quantize_strength: 1.0,
            voice_input: false,
        }
    }
}

impl MidiPreferences {
    /// The divisions a picker offers, coarsest first, zero being off.
    pub const DIVISIONS: [u32; 7] = [0, 4, 8, 12, 16, 24, 32];

    /// The quantise a note take applies, if any.
    pub fn record_quantize(&self) -> Option<crate::RecordQuantize> {
        if self.quantize_division == 0 {
            return None;
        }
        let whole = auris_core::time::TICKS_PER_QUARTER * 4;
        Some(crate::RecordQuantize {
            grid: auris_core::Ticks(whole / i64::from(self.quantize_division).max(1)),
            strength: self.quantize_strength.clamp(0.0, 1.0),
        })
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            setup_guide_seen: false,
            audio: AudioPreferences::default(),
            language: None,
            // Written out rather than derived, because `bool`'s own default is the wrong one here
            // and a settings file written before this field existed is filled in from exactly
            // this value.
            autosave: true,
            background_lint: true,
            auto_update: true,
            desktop_notifications: true,
            snap_note_lengths: true,
            piano_roll_grid: PianoRollGrid::default(),
            relative_note_snap: false,
            toolbar: ToolbarPreferences::default(),
            export: ExportPreferences::default(),
            video: auris_video::NoteRollStyle::default(),
            window: None,
            recent: Vec::new(),
            plugin_paths: Vec::new(),
            japanese_dictionary: None,
            singer_acceleration: auris_singer::Acceleration::default(),
            voice_paths: Vec::new(),
            voicevox: Default::default(),
            agent: AgentPreferences::default(),
            midi: MidiPreferences::default(),
            sound_icons: Default::default(),
        }
    }
}

impl Settings {
    /// How many recently opened projects are remembered.
    ///
    /// Ten. Long enough to hold a week of work on two or three pieces, short enough that the
    /// list is still something an eye takes in at once rather than a second file dialog.
    pub const RECENT: usize = 10;

    /// Puts `path` at the head of the recent list, without letting it appear twice.
    ///
    /// Called on opening and on saving under a new name — the two moments at which a path
    /// becomes the one being worked on. Saving over the same file does not reorder anything,
    /// because it was already at the top.
    pub fn remember_recent(&mut self, path: &Path) {
        self.recent.retain(|kept| kept != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(Self::RECENT);
    }

    /// The language to use, resolving "follow the system" against the environment.
    pub fn language(&self) -> Language {
        Language::resolve(self.language)
    }

    /// Where the settings file lives.
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    /// Loads the settings, falling back to defaults.
    ///
    /// A missing file is normal on a first run. A *malformed* file is logged and then also
    /// falls back, because refusing to start over a broken preference would be a poor trade.
    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = read_config_text(&path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut settings) => {
                settings.recent.truncate(Self::RECENT);
                settings.toolbar.normalize();
                settings.audio.sample_rate = settings.audio.sample_rate.map(|rate| rate.max(8_000));
                settings.audio.block_frames = settings.audio.block_frames.max(1);
                settings.agent.migrate_legacy_cli_paths();
                settings
            }
            Err(error) => {
                log::warn!("ignoring malformed {}: {error}", path.display());
                Self::default()
            }
        }
    }

    /// Loads preferences for a controlled update, refusing malformed or unreadable files.
    /// A missing file uses defaults; errors never cause existing preferences to be replaced.
    pub fn load_for_update() -> Result<Self, String> {
        Self::read_for_update(&Self::path())
    }

    fn read_for_update(path: &Path) -> Result<Self, String> {
        let text = match read_config_text(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(format!(
                    "could not read settings {}: {error}",
                    path.display()
                ));
            }
        };
        serde_json::from_str::<Self>(&text)
            .map(|mut settings| {
                settings.agent.migrate_legacy_cli_paths();
                settings
            })
            .map_err(|error| {
                format!(
                    "could not edit malformed settings {}: {error}",
                    path.display()
                )
            })
    }

    /// Adds/removes up to 64 extra plugin paths atomically in memory.
    /// Additions must be absolute. Removals use the exact stored path. Duplicate additions
    /// and already-absent removals are no-ops. No folders are walked or created by this method.
    pub fn edit_plugin_paths(
        &mut self,
        add: &[PathBuf],
        remove: &[PathBuf],
    ) -> Result<bool, String> {
        if add.len().saturating_add(remove.len()) > 64 {
            return Err("at most 64 plugin path additions/removals are allowed".into());
        }
        for path in add {
            if !path.is_absolute() {
                return Err(format!("plugin path must be absolute: {}", path.display()));
            }
            if remove.contains(path) {
                return Err("a plugin path cannot be added and removed in the same request".into());
            }
        }
        let mut paths = self.plugin_paths.clone();
        paths.retain(|path| !remove.contains(path));
        for path in add {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        let changed = paths != self.plugin_paths;
        self.plugin_paths = paths;
        Ok(changed)
    }

    /// Writes the settings, creating the configuration directory if needed.
    ///
    /// Editors holding independent snapshots should use [`Self::save_changes`] instead.
    pub fn save(&self) -> Result<(), SessionError> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SessionError::SettingsWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let text = serde_json::to_string_pretty(self).map_err(auris_io::IoError::from)?;
        if text.len() as u64 > CONFIG_TEXT_MAX_BYTES {
            return Err(SessionError::SettingsWrite {
                path,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "settings are larger than 8 MiB",
                ),
            });
        }
        write_config_bytes(&path, text.as_bytes())
            .map_err(|source| SessionError::SettingsWrite { path, source })
    }

    /// Saves only changes relative to an editor's previous snapshot.
    ///
    /// Unchanged fields retain the latest on-disk value, including individual fields inside
    /// preference groups. Calls must be serialized by the application's UI thread.
    pub fn save_changes(&self, previous: &Self) -> Result<(), SessionError> {
        let latest = Self::load_for_update().map_err(|message| SessionError::SettingsWrite {
            path: Self::path(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidData, message),
        })?;
        let current = serde_json::to_value(self).map_err(auris_io::IoError::from)?;
        let previous = serde_json::to_value(previous).map_err(auris_io::IoError::from)?;
        let mut merged = serde_json::to_value(latest).map_err(auris_io::IoError::from)?;
        merge_settings_changes(&mut merged, &previous, &current);
        let merged: Self = serde_json::from_value(merged).map_err(auris_io::IoError::from)?;
        merged.save()
    }
}

fn merge_settings_changes(
    latest: &mut serde_json::Value,
    previous: &serde_json::Value,
    current: &serde_json::Value,
) {
    if previous == current {
        return;
    }
    if let (Some(latest), Some(previous), Some(current)) = (
        latest.as_object_mut(),
        previous.as_object(),
        current.as_object(),
    ) {
        for key in previous.keys().filter(|key| !current.contains_key(*key)) {
            latest.remove(key);
        }
        for (key, value) in current {
            if key == "recent"
                && previous.get(key) != Some(value)
                && let (Some(added), Some(kept)) = (
                    value.as_array(),
                    latest.get(key).and_then(serde_json::Value::as_array),
                )
                && !added.is_empty()
            {
                let mut recent = added.clone();
                for entry in kept {
                    if !recent.contains(entry) {
                        recent.push(entry.clone());
                    }
                }
                recent.truncate(Settings::RECENT);
                latest.insert(key.clone(), serde_json::Value::Array(recent));
                continue;
            }
            merge_settings_changes(
                latest.entry(key.clone()).or_insert(serde_json::Value::Null),
                previous.get(key).unwrap_or(&serde_json::Value::Null),
                value,
            );
        }
    } else {
        *latest = current.clone();
    }
}

/// Directory this application keeps its configuration in.
///
/// `~/.config/auris-studio` on every platform, including the two that have a convention of their
/// own. That is deliberate: these files are small, hand-editable and worth version-controlling,
/// and the people who do that keep a dotfiles repository checked out over `~/.config`. A
/// configuration in `%APPDATA%` or in `~/Library/Application Support` cannot join it.
///
/// [`CONFIG_DIR_VAR`] overrides the answer outright, and `XDG_CONFIG_HOME` moves the parent —
/// so a dotfiles setup that already relocates one can relocate this too.
pub fn config_dir() -> PathBuf {
    #[cfg(any(test, feature = "testkit"))]
    if let Some(directories) = crate::testkit::thread_directories() {
        return directories.config;
    }
    resolve_config_dir(
        std::env::var_os(CONFIG_DIR_VAR).map(PathBuf::from),
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        &home(),
    )
}

/// [`config_dir`] with the environment passed in, so it can be tested without setting variables.
///
/// An empty variable counts as unset. A shell that exports `XDG_CONFIG_HOME=` would otherwise
/// put the configuration in `/auris-studio`.
fn resolve_config_dir(override_dir: Option<PathBuf>, xdg: Option<PathBuf>, home: &Path) -> PathBuf {
    let named = |dir: PathBuf| (!dir.as_os_str().is_empty()).then_some(dir);
    if let Some(dir) = override_dir.and_then(named) {
        return dir;
    }
    xdg.and_then(named)
        .unwrap_or_else(|| home.join(".config"))
        .join(APP_FOLDER)
}

/// The user's home directory.
///
/// `USERPROFILE` before `HOME` on Windows, where nothing sets `HOME` unless a Unix-flavoured
/// shell has been installed.
fn home() -> PathBuf {
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };

    names
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn adding_the_first_icon_correction_merges_other_windows_corrections() {
        let previous = serde_json::json!({"sound_icons":{}});
        let current = serde_json::json!({"sound_icons":{"piano":"guitar"}});
        let mut latest = serde_json::json!({"sound_icons":{"bass":"bass"}});
        super::merge_settings_changes(&mut latest, &previous, &current);
        assert_eq!(
            latest,
            serde_json::json!({"sound_icons":{"piano":"guitar","bass":"bass"}})
        );
    }

    #[test]
    fn removing_an_icon_correction_preserves_other_windows_corrections() {
        let previous = serde_json::json!({"sound_icons":{"piano":"guitar"}});
        let current = serde_json::json!({"sound_icons":{}});
        let mut latest = serde_json::json!({"sound_icons":{"piano":"guitar","bass":"bass"}});
        super::merge_settings_changes(&mut latest, &previous, &current);
        assert_eq!(latest, serde_json::json!({"sound_icons":{"bass":"bass"}}));
    }

    #[test]
    fn icon_corrections_round_trip_and_older_settings_use_automatic_icons() {
        let mut settings: super::Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.sound_icons.is_empty());
        settings
            .sound_icons
            .insert("instrument:piano".into(), crate::SoundIcon::Guitar);
        let encoded = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<super::Settings>(&encoded).unwrap(),
            settings
        );
    }

    #[test]
    fn concurrent_settings_edits_preserve_other_windows_changes() {
        let previous = serde_json::json!({"audio":{"device":"A","block_frames":256},"language":"en", "recent":[]});
        let current = serde_json::json!({"audio":{"device":"A","block_frames":512},"language":"en", "recent":["B.auris"]});
        let mut latest = serde_json::json!({"audio":{"device":"B","block_frames":256},"language":"ja", "recent":["A.auris"]});
        super::merge_settings_changes(&mut latest, &previous, &current);
        assert_eq!(
            latest,
            serde_json::json!({"audio":{"device":"B","block_frames":512},"language":"ja", "recent":["B.auris","A.auris"]})
        );
        let mut cleared = current.clone();
        cleared["recent"] = serde_json::json!([]);
        super::merge_settings_changes(&mut latest, &current, &cleared);
        assert_eq!(latest["recent"], serde_json::json!([]));
        assert_eq!(latest["audio"]["device"], "B");
    }

    #[test]
    fn agent_prompt_defaults_and_unicode_survive_settings_round_trip() {
        let mut settings: super::Settings =
            serde_json::from_str(r#"{"agent":{"model":"existing"}}"#).unwrap();
        assert!(settings.agent.system_prompt.is_empty());
        settings.agent.system_prompt = "二番も歌う。\nPreserve the melody.\n".into();
        let encoded = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<super::Settings>(&encoded).unwrap(),
            settings
        );
    }

    use super::*;

    #[test]
    fn plugin_path_edits_are_atomic_idempotent_and_preserve_other_preferences() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("私の音源");
        let second = root.path().join("Other plugins");
        let mut settings = Settings::default();
        let preferences = settings.agent.clone();
        assert!(
            settings
                .edit_plugin_paths(std::slice::from_ref(&first), &[])
                .unwrap()
        );
        assert!(
            !settings
                .edit_plugin_paths(std::slice::from_ref(&first), &[])
                .unwrap()
        );
        assert!(
            settings
                .edit_plugin_paths(&[second.clone(), PathBuf::from("relative")], &[])
                .is_err()
        );
        assert_eq!(
            settings.plugin_paths.as_slice(),
            std::slice::from_ref(&first)
        );
        assert!(
            settings
                .edit_plugin_paths(std::slice::from_ref(&second), std::slice::from_ref(&first))
                .unwrap()
        );
        assert_eq!(settings.plugin_paths, [second]);
        assert_eq!(settings.agent, preferences);
    }

    #[test]
    fn controlled_settings_updates_migrate_retired_agent_permission_rules() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        std::fs::write(
            &path,
            serde_json::json!({"agent":{
                "backend":"codex", "model":"existing",
                "policy":{
                    "allow":["edit_project.remove_notes", "edit_project.listen"],
                    "deny":["edit_project.set_tempo"]
                }
            }})
            .to_string(),
        )
        .unwrap();
        let settings = Settings::read_for_update(&path).unwrap();
        assert_eq!(settings.agent.policy.allow, ["edit_project.listen"]);
        assert_eq!(settings.agent.policy.deny, ["edit_project.edit_timeline"]);
        assert_eq!(settings.agent.backend, "codex");
        assert_eq!(settings.agent.model, "existing");
    }

    #[test]
    fn settings_updates_refuse_malformed_files_instead_of_replacing_preferences() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        assert!(Settings::read_for_update(&path).is_ok());
        std::fs::write(&path, b"{broken preferences").unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(
            Settings::read_for_update(&path)
                .unwrap_err()
                .contains("malformed")
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn claude_preferences_round_trip_and_older_cli_preferences_keep_their_defaults() {
        let old: AgentPreferences = serde_json::from_str(
            r#"{"backend":"codex","codex_path":"C:/Tools/codex.exe","model":"existing"}"#,
        )
        .unwrap();
        assert!(old.claude_path.is_empty());
        assert!(old.opencode_path.is_empty());
        assert!(old.antigravity_path.is_empty());
        assert_eq!(old.codex_path, "C:/Tools/codex.exe");
        let claude = AgentPreferences {
            backend: "claude".into(),
            claude_path: "C:/Tools/claude.exe".into(),
            model: "sonnet".into(),
            ..old
        };
        assert_eq!(
            serde_json::from_str::<AgentPreferences>(&serde_json::to_string(&claude).unwrap())
                .unwrap(),
            claude
        );
        let antigravity = AgentPreferences {
            backend: "antigravity".into(),
            antigravity_path: "C:/Tools/agy.exe".into(),
            ..claude
        };
        assert_eq!(
            serde_json::from_str::<AgentPreferences>(&serde_json::to_string(&antigravity).unwrap())
                .unwrap(),
            antigravity
        );
    }

    #[test]
    fn opencode_preferences_round_trip() {
        let prefs = AgentPreferences {
            backend: "opencode".into(),
            opencode_path: "C:/Tools/opencode.exe".into(),
            model: "provider/model".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::from_str::<AgentPreferences>(&serde_json::to_string(&prefs).unwrap())
                .unwrap(),
            prefs
        );
    }

    #[test]
    fn legacy_fixed_cli_paths_migrate_into_external_cli_paths_and_round_trip() {
        let mut settings: Settings = serde_json::from_str(
            r#"{
                "agent": {
                    "codex_path": "C:/Legacy/codex.exe",
                    "claude_path": "C:/Legacy/claude.exe",
                    "opencode_path": "C:/Legacy/opencode.exe",
                    "antigravity_path": "C:/Legacy/agy.exe"
                }
            }"#,
        )
        .unwrap();

        // Even before explicit migration, `cli_paths()` backfills from legacy fields.
        let before = settings.agent.cli_paths();
        assert_eq!(before.get("codex"), "C:/Legacy/codex.exe");
        assert_eq!(before.get("claude"), "C:/Legacy/claude.exe");
        assert_eq!(before.get("opencode"), "C:/Legacy/opencode.exe");
        assert_eq!(before.get("antigravity"), "C:/Legacy/agy.exe");

        // After migration, `external_cli_paths` carries all legacy entries and also retains
        // future data-driven CLI keys (such as `t3` or any new Atelier CLI agent).
        settings.agent.migrate_legacy_cli_paths();
        settings.agent.set_cli_path("t3", "C:/Tools/t3.cmd");
        settings
            .agent
            .set_cli_path("future_agent", "/opt/future-cli");

        let json = serde_json::to_string(&settings).unwrap();
        let mut reloaded: Settings = serde_json::from_str(&json).unwrap();
        reloaded.agent.migrate_legacy_cli_paths();
        assert_eq!(
            reloaded.agent.cli_paths().get("codex"),
            "C:/Legacy/codex.exe"
        );
        assert_eq!(
            reloaded.agent.cli_paths().get("claude"),
            "C:/Legacy/claude.exe"
        );
        assert_eq!(
            reloaded.agent.cli_paths().get("opencode"),
            "C:/Legacy/opencode.exe"
        );
        assert_eq!(
            reloaded.agent.cli_paths().get("antigravity"),
            "C:/Legacy/agy.exe"
        );
        assert_eq!(reloaded.agent.cli_paths().get("t3"), "C:/Tools/t3.cmd");
        assert_eq!(
            reloaded.agent.cli_paths().get("future_agent"),
            "/opt/future-cli"
        );
        assert_eq!(reloaded.agent.codex_path, "C:/Legacy/codex.exe");
    }

    #[test]
    fn defaults_round_trip_through_json() {
        let settings = Settings::default();
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn fast_mode_defaults_off_and_is_available_only_for_native_connections() {
        let old: AgentPreferences = serde_json::from_str(r#"{"model":"test"}"#).unwrap();
        assert!(!old.fast_mode);
        for (backend, provider, url, supported) in [
            ("codex", "", "", true),
            ("claude", "", "", true),
            ("rig", "openai", "", true),
            ("", "openai", "https://api.openai.com/v1", true),
            ("rig", "openai", "https://example.com/v1", false),
            ("rig", "ollama", "", false),
            ("opencode", "", "", false),
            ("antigravity", "", "", false),
        ] {
            let prefs = AgentPreferences {
                backend: backend.into(),
                provider: provider.into(),
                url: url.into(),
                fast_mode: true,
                ..Default::default()
            };
            assert_eq!(prefs.supports_fast_mode(), supported);
            let saved: AgentPreferences =
                serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
            assert_eq!(saved, prefs);
        }
    }

    #[test]
    fn configuration_reads_refuse_files_over_the_startup_budget() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(CONFIG_TEXT_MAX_BYTES + 1).unwrap();
        let error = read_config_text(file.path()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("8 MiB"));
    }

    #[test]
    fn configuration_writes_replace_whole_files_without_predictable_scratch_names() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        std::fs::write(&path, b"old settings").unwrap();

        write_config_bytes(&path, b"new settings").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new settings");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn concurrent_configuration_reads_do_not_block_atomic_publication() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("appearance.json");
        write_config_bytes(&path, br#"{"writer":0,"round":0}"#).unwrap();
        let barrier = std::sync::Barrier::new(4);

        std::thread::scope(|scope| {
            for writer in 0..2 {
                let path = &path;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for round in 0..16 {
                        let text = format!(r#"{{"writer":{writer},"round":{round}}}"#);
                        write_config_bytes(path, text.as_bytes()).unwrap();
                    }
                });
            }
            for _ in 0..2 {
                let path = &path;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for _ in 0..64 {
                        let text = read_config_text(path).unwrap();
                        serde_json::from_str::<serde_json::Value>(&text)
                            .expect("a reader sees one complete publication");
                    }
                });
            }
        });
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_what_it_omits() {
        // A hand-written settings file can specify only the preferences it overrides.
        let settings: Settings = serde_json::from_str(r#"{"audio":{"block_frames":128}}"#).unwrap();
        assert_eq!(settings.audio.block_frames, 128);
        assert_eq!(settings.audio.device, None);
        assert_eq!(settings.audio.host, None);
        assert_eq!(settings.audio.sample_rate, None);
        assert!(settings.snap_note_lengths);
        assert!(settings.auto_update);
        assert!(settings.desktop_notifications);
        assert_eq!(settings.piano_roll_grid, PianoRollGrid::Smart);
        assert!(!settings.relative_note_snap);

        let empty: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Settings::default());
    }

    #[test]
    fn piano_roll_snapping_preferences_survive_a_settings_round_trip() {
        let settings: Settings = serde_json::from_str(
            r#"{"piano_roll_grid":"sixteenth_triplet","relative_note_snap":true,"snap_note_lengths":false}"#,
        ).unwrap();
        assert_eq!(settings.piano_roll_grid, PianoRollGrid::SixteenthTriplet);
        assert!(settings.relative_note_snap);
        assert!(!settings.snap_note_lengths);
        let saved = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap(), settings);
    }

    #[test]
    fn block_latency_is_reported_in_milliseconds() {
        let prefs = AudioPreferences {
            block_frames: 512,
            ..AudioPreferences::default()
        };
        assert!((prefs.block_latency_ms(48_000.0) - 10.666_667).abs() < 1e-4);
        // A nonsense rate must not produce a nonsense number.
        assert_eq!(prefs.block_latency_ms(0.0), 0.0);
    }

    #[test]
    fn an_explicit_host_survives_a_settings_round_trip() {
        let settings: Settings = serde_json::from_str(
            r#"{"audio":{"host":"ASIO","device":"Interface","block_frames":128}}"#,
        )
        .unwrap();
        assert!(settings.audio.uses_asio());
        let saved = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap(), settings);
    }

    #[test]
    fn the_config_path_is_the_same_dotfile_path_on_every_platform() {
        // The point of the whole arrangement: a dotfiles repository checked out over `~/.config`
        // finds the file at the same place on a Mac and on Windows.
        let path = Settings::path();
        assert!(path.ends_with("settings.json"));
        assert!(path.parent().is_some_and(|parent| {
            parent.ends_with(Path::new(".config").join(APP_FOLDER))
                || std::env::var_os(CONFIG_DIR_VAR).is_some()
                || std::env::var_os("XDG_CONFIG_HOME").is_some()
        }));
    }

    #[test]
    fn the_environment_can_move_the_configuration_and_an_empty_variable_cannot() {
        let home = Path::new("/home/somebody");

        assert_eq!(
            resolve_config_dir(None, None, home),
            home.join(".config").join(APP_FOLDER)
        );
        // The override names the directory itself rather than its parent — the point is to say
        // "read exactly this", which a symlinked dotfiles checkout wants to be able to do.
        assert_eq!(
            resolve_config_dir(Some(PathBuf::from("/dotfiles/auris")), None, home),
            PathBuf::from("/dotfiles/auris")
        );
        assert_eq!(
            resolve_config_dir(None, Some(PathBuf::from("/elsewhere")), home),
            Path::new("/elsewhere").join(APP_FOLDER)
        );
        // `export XDG_CONFIG_HOME=` is a shell being unhelpful, not a request to write to the
        // root of the filesystem.
        assert_eq!(
            resolve_config_dir(Some(PathBuf::new()), Some(PathBuf::new()), home),
            home.join(".config").join(APP_FOLDER)
        );
    }

    #[test]
    fn dither_is_dropped_at_a_depth_that_cannot_use_it() {
        // Asked for and impossible: a float file stores what the render produced, so there is
        // nothing to dither *to*. The preference is kept as it was — moving to float and back
        // must not silently turn the switch off — and simply not applied.
        let float = ExportPreferences {
            bit_depth: WavBitDepth::Float32,
            dither: true,
            sample_rate: None,
            ..ExportPreferences::default()
        };
        assert!(!float.dither_applies());
        assert!(!float.wav_settings(48_000.0).dither);
        assert!(float.dither, "the preference itself is not rewritten");

        let sixteen = ExportPreferences {
            bit_depth: WavBitDepth::Int16,
            ..float
        };
        assert!(sixteen.wav_settings(48_000.0).dither);
    }

    #[test]
    fn the_file_is_labelled_with_the_rate_it_was_rendered_at() {
        // Not with the one that was asked for. A render that could not run at 44.1 must not
        // produce a file claiming it did — the samples would play back at the wrong speed.
        let asked = ExportPreferences {
            bit_depth: WavBitDepth::Int24,
            dither: false,
            sample_rate: Some(44_100),
            ..ExportPreferences::default()
        };
        assert_eq!(asked.wav_settings(48_000.0).sample_rate, 48_000);
    }

    #[test]
    fn changing_format_normalizes_only_incompatible_choices() {
        let mut flac = ExportPreferences {
            format: AudioExportFormat::Flac,
            bit_depth: WavBitDepth::Float32,
            ..ExportPreferences::default()
        };
        flac.normalize_for_project_rate(96_000.0);
        assert_eq!(flac.bit_depth, WavBitDepth::Int24);
        assert_eq!(flac.sample_rate, None);

        let mut mp3 = ExportPreferences {
            format: AudioExportFormat::Mp3,
            sample_rate: None,
            dither: true,
            ..ExportPreferences::default()
        };
        mp3.normalize_for_project_rate(96_000.0);
        assert_eq!(mp3.sample_rate, Some(44_100));
        assert!(!mp3.audio_settings(44_100.0).dither);
    }

    #[test]
    fn the_recent_list_holds_each_project_once_and_the_newest_first() {
        let mut settings = Settings::default();
        settings.remember_recent(Path::new("/songs/One.auris"));
        settings.remember_recent(Path::new("/songs/Two.auris"));
        // Opening the first one again moves it back to the top rather than listing it twice.
        settings.remember_recent(Path::new("/songs/One.auris"));
        assert_eq!(
            settings.recent,
            vec![
                PathBuf::from("/songs/One.auris"),
                PathBuf::from("/songs/Two.auris")
            ]
        );
    }

    #[test]
    fn the_recent_list_stops_at_a_length_an_eye_can_take_in() {
        let mut settings = Settings::default();
        for n in 0..Settings::RECENT + 5 {
            settings.remember_recent(&PathBuf::from(format!("/songs/{n}.auris")));
        }
        assert_eq!(settings.recent.len(), Settings::RECENT);
        // And it is the oldest that fell off, not the newest.
        assert_eq!(
            settings.recent.first(),
            Some(&PathBuf::from(format!(
                "/songs/{}.auris",
                Settings::RECENT + 4
            )))
        );
    }
}
