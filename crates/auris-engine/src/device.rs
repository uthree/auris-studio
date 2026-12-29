//! Opening the audio hardware and driving the renderer from its callback.
//!
//! The callback thread owns exactly one [`RenderGraph`] and one [`Transport`]. It talks to the
//! UI through two bounded queues and shared atomics: commands come down one queue, retired graphs
//! go back up the other so that plugin instances and sample buffers are freed on the UI thread,
//! while playhead, count-in, play state, latency status and meters are published atomically.
//! Inside the callback there is no allocation, no lock, no logging and no I/O.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use auris_core::AudioBuffer;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, FromSample, I24, Sample, SampleFormat, StreamConfig, SupportedBufferSize, U24,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};

use crate::command::EngineCommand;
use crate::error::EngineError;
use crate::graph::{RETIRED_GRAPH_SLOTS, RenderGraph};
use crate::handle::{
    EngineHandle, FATAL_STREAM_NOTICE, OutputPreviewRequest, RECOVERABLE_STREAM_NOTICE, Retired,
};
use crate::meter::MeterBank;
use crate::renderer::render_block;
use crate::transport::Transport;

/// Block size used when the backend will not say what it prefers.
const DEFAULT_MAX_BLOCK: usize = 2_048;

/// Smallest command queue that still absorbs one UI frame's worth of fader moves.
const MIN_COMMAND_CAPACITY: usize = 16;

/// Conventional rates worth offering when a backend reports one continuous range.
const STANDARD_SAMPLE_RATES: [u32; 8] = [
    8_000, 22_050, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
];

pub(crate) fn add_sample_rate_range(rates: &mut Vec<u32>, min: u32, max: u32) {
    for rate in [min, max].into_iter().chain(
        STANDARD_SAMPLE_RATES
            .into_iter()
            .filter(|rate| (min..=max).contains(rate)),
    ) {
        if !rates.contains(&rate) {
            rates.push(rate);
        }
    }
}

/// What to ask the audio backend for.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSettings {
    /// Backend name, such as `ASIO` or `WASAPI`. `None` uses the platform default.
    pub host: Option<String>,
    /// Name of the output device to open. `None` uses the system default.
    ///
    /// Matched by name because that is the only stable handle cpal offers across runs — a
    /// device index changes when anything is plugged in or removed.
    pub device: Option<String>,
    /// Preferred sample rate in Hz. Ignored when the device cannot do it.
    pub sample_rate: Option<u32>,
    /// Preferred callback size in frames. Ignored when the device cannot do it.
    pub block_frames: Option<u32>,
    /// How many commands may be queued before [`EngineHandle::send`] starts refusing.
    pub command_capacity: usize,
    /// How many track meters to allocate. Tracks past this many are simply not metered.
    pub meter_tracks: usize,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            host: None,
            device: None,
            sample_rate: None,
            block_frames: None,
            command_capacity: 64,
            meter_tracks: 128,
        }
    }
}

/// An output device the host could open, and what it can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// Name, which is also how [`AudioSettings::device`] refers to it.
    pub name: String,
    /// Whether this is the system's default output.
    pub is_default: bool,
    /// Sample rates the device advertises, ascending and deduplicated.
    pub sample_rates: Vec<u32>,
    /// Highest channel count the device advertises.
    pub max_channels: u16,
}

/// Every output device the default host can see.
///
/// Enumerating devices talks to the OS audio server and can block for tens of milliseconds, so
/// call it when a settings panel opens rather than on every frame. A device that errors while
/// being queried is skipped rather than failing the whole list — one broken aggregate device
/// should not hide the working ones.
pub fn output_devices() -> Vec<AudioDeviceInfo> {
    output_devices_for_host(None)
}

/// Names of the audio backends available on this platform.
pub fn audio_hosts() -> Vec<String> {
    cpal::available_hosts()
        .into_iter()
        .map(|id| id.name().to_owned())
        .collect()
}

/// Resolves a backend without silently selecting a different one.
pub(crate) fn audio_host(name: Option<&str>) -> Result<cpal::Host, EngineError> {
    let Some(name) = name else {
        return Ok(cpal::default_host());
    };
    let id = cpal::available_hosts()
        .into_iter()
        .find(|id| id.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| EngineError::HostUnavailable(name.to_owned()))?;
    Ok(cpal::host_from_id(id)?)
}

/// Reads the same name as CPAL's `Display`, without panicking when the device disappears.
///
/// `Device::fmt` turns a failed description query into `fmt::Error`, which makes
/// `to_string` panic. Device discovery and opening must keep that failure fallible.
pub(crate) fn device_name(device: &cpal::Device) -> Result<String, cpal::Error> {
    Ok(device.description()?.name().to_owned())
}

/// Every output device visible to the selected backend.
pub fn output_devices_for_host(name: Option<&str>) -> Vec<AudioDeviceInfo> {
    let Ok(host) = audio_host(name) else {
        return Vec::new();
    };
    // Discovery and stream setup use the same fallible name query.
    let default_name = host
        .default_output_device()
        .and_then(|device| device_name(&device).ok());

    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };

    devices
        .filter_map(|device| {
            let name = device_name(&device).ok()?;
            let mut sample_rates = Vec::new();
            let mut max_channels = 0;
            if let Ok(configs) = device.supported_output_configs() {
                for config in configs {
                    max_channels = max_channels.max(config.channels());
                    add_sample_rate_range(
                        &mut sample_rates,
                        config.min_sample_rate(),
                        config.max_sample_rate(),
                    );
                }
            }
            sample_rates.sort_unstable();
            Some(AudioDeviceInfo {
                is_default: default_name.as_deref() == Some(name.as_str()),
                name,
                sample_rates,
                max_channels,
            })
        })
        .collect()
}

/// A running (or silently idle) output stream.
pub struct AudioDevice {
    stream: Option<cpal::Stream>,
    // ASIO input must clone this device: re-enumeration creates separate stream state.
    pub(crate) hardware: Option<cpal::Device>,
    host: Option<String>,
    outputs: Vec<AudioDeviceInfo>,
    /// A second reading end of the command queue, so that a queue nothing is consuming — no
    /// device at all, or a stream that died — can still be drained from the UI thread.
    pub(crate) idle_commands: Option<Receiver<EngineCommand>>,
    /// Shared with [`EngineHandle`] and with the stream's error callback, which clears it when
    /// the device disappears out from under the stream.
    running: Arc<AtomicBool>,
    name: String,
    sample_rate: f64,
    channel_count: usize,
    max_block: usize,
    sample_format: Option<SampleFormat>,
}

impl AudioDevice {
    /// Backend actually opened, or `None` in silent mode.
    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// Hardware buffer size reported by the stream, never the renderer's chunk size.
    pub fn buffer_frames(&self) -> Option<u32> {
        if !self.is_running() {
            return None;
        }
        self.stream
            .as_ref()?
            .buffer_size()
            .ok()
            .filter(|frames| *frames > 0)
    }

    /// ASIO devices captured before opening the driver, which then prevents enumeration.
    pub fn cached_outputs(&self) -> &[AudioDeviceInfo] {
        &self.outputs
    }

    /// `true` when a real output stream is open and still alive.
    ///
    /// A stream whose device was unplugged still *exists* — cpal only reports the error — so
    /// existence alone would answer `true` for a callback that will never run again.
    pub fn is_running(&self) -> bool {
        self.stream.is_some() && self.running.load(Ordering::Relaxed)
    }

    /// Name of the device, or a placeholder in silent mode.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Rate the stream runs at.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Channel count of the stream.
    pub fn channel_count(&self) -> usize {
        self.channel_count
    }

    /// Largest block the engine renders at once.
    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// Sample format the device consumes, or `None` in silent mode.
    pub fn sample_format(&self) -> Option<SampleFormat> {
        self.sample_format
    }

    /// Starts the stream.
    pub fn play(&self) -> Result<(), EngineError> {
        match &self.stream {
            Some(stream) => stream.play().map_err(EngineError::from),
            None => Ok(()),
        }
    }

    /// Pauses the stream.
    pub fn pause(&self) -> Result<(), EngineError> {
        match &self.stream {
            Some(stream) => stream.pause().map_err(EngineError::from),
            None => Ok(()),
        }
    }

    /// Throws away commands that piled up with nothing consuming them.
    ///
    /// Without an audio thread — none was ever opened, or the device disappeared and the stream
    /// died — nothing drains the queue, so after `command_capacity` sends every later command
    /// would be refused. A frontend's per-frame housekeeping should call this occasionally.
    /// Returns how many commands were discarded, and refuses to touch the queue while a live
    /// audio thread is the consumer. When the backend has reported a fatal stream error, the
    /// stream is dropped first so its callback has fully stopped before this thread drains the
    /// callback's receiving end.
    pub fn discard_pending(&mut self) -> usize {
        if self.is_running() {
            return 0;
        }
        let commands = &self.idle_commands;
        after_stream_stopped(&mut self.stream, || {
            commands
                .as_ref()
                .map_or(0, |commands| commands.try_iter().count())
        })
    }
}

/// Runs UI-thread cleanup only after the possibly-live audio callback has been joined by Drop.
fn after_stream_stopped<T, R>(stream: &mut Option<T>, cleanup: impl FnOnce() -> R) -> R {
    drop(stream.take());
    cleanup()
}

impl std::fmt::Debug for AudioDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioDevice")
            .field("name", &self.name)
            .field("running", &self.is_running())
            .field("sample_rate", &self.sample_rate)
            .field("channel_count", &self.channel_count)
            .field("max_block", &self.max_block)
            .finish()
    }
}

impl Drop for AudioDevice {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Opens the default output device and starts rendering.
///
/// Falls back to a silent engine when there is no usable output: the returned handle still
/// accepts commands and reports `is_running() == false`, so the application opens and stays
/// editable on a machine with no audio hardware.
pub fn start_audio(settings: &AudioSettings) -> Result<(AudioDevice, EngineHandle), EngineError> {
    match try_start_audio(settings) {
        Ok(started) => Ok(started),
        Err(error) => {
            log::warn!("no audio output available ({error}); running silently");
            Ok(start_silent(settings))
        }
    }
}

/// [`start_audio`] without the silent fallback: the reason no device opened, instead.
///
/// For a caller that will try again and wants to decide for itself what is worth saying about
/// each failure.
pub fn try_start_audio(
    settings: &AudioSettings,
) -> Result<(AudioDevice, EngineHandle), EngineError> {
    // An ASIO driver is an apartment-threaded object that the stream's start, stop and drop all
    // talk to from the caller's thread afterwards, so it is opened there too.
    if settings
        .host
        .as_deref()
        .is_some_and(|host| host.eq_ignore_ascii_case("ASIO"))
    {
        return start_with_device(settings, open_output(settings)?);
    }
    let settings = settings.clone();
    on_opener_thread(move || start_with_device(&settings, open_output(&settings)?))
}

/// How long a caller waits for the backend to open an output before giving up on it.
const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

type OpenJob = Box<dyn FnOnce() + Send>;

/// The thread every output is opened on, for as long as the process runs.
///
/// Not the caller's, because a window thread's COM state is not the engine's to rely on. On
/// Windows, opening the default output from the window thread began failing after the machine
/// woke from sleep — `RPC_E_CHANGED_MODE`, on every attempt, for as long as the window stayed
/// open — while a thread whose only work is opening devices never has its apartment changed
/// under it. It lives as long as the process, because the objects it creates belong to the
/// apartment it joined, and that must outlive them.
///
/// Also why a caller waits with a deadline: cpal blocks until the system answers an activation,
/// and a system that never answers would otherwise freeze the window that asked.
static OPENER: std::sync::Mutex<Option<crossbeam_channel::Sender<OpenJob>>> =
    std::sync::Mutex::new(None);

/// Runs `job` on the opener thread and waits up to [`OPEN_TIMEOUT`] for it.
fn on_opener_thread<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, EngineError> + Send + 'static,
) -> Result<T, EngineError> {
    let (reply, answer) = crossbeam_channel::bounded(1);
    let job: OpenJob = Box::new(move || {
        // A caller that gave up has dropped `answer`; what was opened is dropped here instead.
        let _ = reply.send(job());
    });
    let sent = {
        let mut opener = OPENER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sender = opener.get_or_insert_with(spawn_opener);
        if sender.send(job).is_ok() {
            true
        } else {
            // A failed spawn must not leave its disconnected sender cached for every retry.
            *opener = None;
            false
        }
    };
    if !sent {
        return Err(EngineError::NoOutputDevice);
    }
    match answer.recv_timeout(OPEN_TIMEOUT) {
        Ok(result) => result,
        Err(_) => {
            // The thread is stuck inside the backend. Leave it there and give the next open a
            // thread of its own, rather than queueing every later attempt behind this one.
            log::warn!("the audio backend did not answer; abandoning that open");
            *OPENER
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            Err(EngineError::OpenTimedOut {
                seconds: OPEN_TIMEOUT.as_secs(),
            })
        }
    }
}

fn spawn_opener() -> crossbeam_channel::Sender<OpenJob> {
    let (sender, jobs) = crossbeam_channel::unbounded::<OpenJob>();
    let spawned = std::thread::Builder::new()
        .name("auris-audio-open".into())
        .spawn(move || {
            for job in jobs {
                job();
            }
        });
    if let Err(error) = spawned {
        log::error!("could not start the audio opener thread: {error}");
    }
    sender
}

fn start_with_device(
    settings: &AudioSettings,
    mut setup: DeviceSetup,
) -> Result<(AudioDevice, EngineHandle), EngineError> {
    let capacity = settings.command_capacity.max(MIN_COMMAND_CAPACITY);
    let (command_tx, command_rx) = crossbeam_channel::bounded(capacity);
    let (graph_tx, graph_rx) = crossbeam_channel::bounded(capacity);
    let playhead = Arc::new(AtomicU64::new(0));
    let count_in = Arc::new(AtomicU64::new(0));
    let meters = Arc::new(MeterBank::new(settings.meter_tracks));
    let running = Arc::new(AtomicBool::new(false));
    let playing = Arc::new(AtomicBool::new(false));
    let latency_stale = Arc::new(AtomicBool::new(false));
    let stream_notices = Arc::new(AtomicU32::new(0));
    let clock = Arc::new(crate::clock::OutputClock::default());
    let callbacks = Arc::new(AtomicU64::new(0));

    let sample_rate = f64::from(setup.config.sample_rate);
    let channel_count = usize::from(setup.config.channels).max(1);
    let max_block = setup.max_block;
    // cpal takes the callback by value and drops it when the build fails, so the retry below
    // needs a second engine. Building one is cheap and happens off the audio thread; the queues
    // and shared state are the same objects either way.
    let new_engine = || {
        AudioEngine::new(
            command_rx.clone(),
            graph_tx.clone(),
            Arc::clone(&playhead),
            Arc::clone(&count_in),
            Arc::clone(&meters),
            Arc::clone(&playing),
            Arc::clone(&latency_stale),
            sample_rate,
            channel_count,
            max_block,
        )
        .with_clock(Arc::clone(&clock))
        .with_callbacks(Arc::clone(&callbacks))
    };

    let stream = match build_stream(
        &setup.device,
        setup.config,
        setup.sample_format,
        new_engine(),
        Arc::clone(&running),
        Arc::clone(&stream_notices),
    ) {
        Ok(stream) => stream,
        // Several backends (WASAPI in particular) refuse an explicit buffer size outright.
        // Losing all audio over a *preference* would be much worse than ignoring it, so retry
        // with whatever the device wants; `fill` chunks the callback to `max_block` regardless.
        Err(error) if matches!(setup.config.buffer_size, BufferSize::Fixed(_)) => {
            log::warn!(
                "the device refused a fixed buffer size ({error}); using its own buffer size"
            );
            setup.config.buffer_size = BufferSize::Default;
            build_stream(
                &setup.device,
                setup.config,
                setup.sample_format,
                new_engine(),
                Arc::clone(&running),
                Arc::clone(&stream_notices),
            )?
        }
        Err(error) => return Err(error),
    };
    stream.play()?;
    running.store(true, Ordering::Relaxed);

    let handle = EngineHandle {
        commands: command_tx,
        returned_graphs: graph_rx,
        playhead,
        count_in,
        meters,
        running,
        playing,
        latency_stale,
        stream_notices,
        clock,
        callbacks,
        sample_rate,
        channel_count,
        max_block: setup.max_block,
    };
    let device = AudioDevice {
        stream: Some(stream),
        hardware: Some(setup.device),
        host: Some(setup.host),
        outputs: setup.outputs,
        // The clone matters: while the stream is alive its engine is the queue's consumer and
        // `discard_pending` refuses to compete with it, but the moment the error callback
        // declares the stream dead, this is what lets the queue be drained at all.
        idle_commands: Some(command_rx),
        running: Arc::clone(&handle.running),
        name: setup.name,
        sample_rate,
        channel_count,
        max_block: setup.max_block,
        sample_format: Some(setup.sample_format),
    };
    Ok((device, handle))
}

/// Builds a handle backed by no hardware at all.
/// Opens an engine with no output device.
///
/// [`start_audio`] falls back to this when the hardware is unusable, but a headless host —
/// a command line tool, a test, an automation server — should call it directly rather than
/// opening the default device only to ignore it. The returned handle accepts every command and
/// reports `is_running() == false`; nothing drains its queue, so such a host should call
/// [`AudioDevice::discard_pending`] periodically.
pub fn start_silent(settings: &AudioSettings) -> (AudioDevice, EngineHandle) {
    let capacity = settings.command_capacity.max(MIN_COMMAND_CAPACITY);
    let (command_tx, command_rx) = crossbeam_channel::bounded(capacity);
    let (_graph_tx, graph_rx) = crossbeam_channel::bounded(capacity);
    let sample_rate = f64::from(settings.sample_rate.unwrap_or(48_000));
    let max_block = settings.block_frames.unwrap_or(512) as usize;

    let handle = EngineHandle {
        commands: command_tx,
        returned_graphs: graph_rx,
        playhead: Arc::new(AtomicU64::new(0)),
        count_in: Arc::new(AtomicU64::new(0)),
        meters: Arc::new(MeterBank::new(settings.meter_tracks)),
        running: Arc::new(AtomicBool::new(false)),
        // A silent engine never renders, so nothing ever sets these; the transport reads as
        // stopped, which is exactly what the UI should show with no output device, and no graph
        // is ever installed for its compensation to go stale.
        playing: Arc::new(AtomicBool::new(false)),
        latency_stale: Arc::new(AtomicBool::new(false)),
        stream_notices: Arc::new(AtomicU32::new(0)),
        clock: Arc::default(),
        callbacks: Arc::default(),
        sample_rate,
        channel_count: 2,
        max_block,
    };
    let device = AudioDevice {
        stream: None,
        hardware: None,
        host: None,
        outputs: Vec::new(),
        idle_commands: Some(command_rx),
        running: Arc::clone(&handle.running),
        name: "silent".to_string(),
        sample_rate,
        channel_count: 2,
        max_block,
        sample_format: None,
    };
    (device, handle)
}

/// Everything resolved about the chosen output before a stream exists.
struct DeviceSetup {
    host: String,
    outputs: Vec<AudioDeviceInfo>,
    device: cpal::Device,
    config: StreamConfig,
    sample_format: SampleFormat,
    max_block: usize,
    name: String,
}

fn open_output(settings: &AudioSettings) -> Result<DeviceSetup, EngineError> {
    let host = audio_host(settings.host.as_deref())?;
    let outputs = if host.id().name() == "ASIO" {
        output_devices_for_host(settings.host.as_deref())
    } else {
        Vec::new()
    };
    // A named device that has since been unplugged falls back to the default rather than
    // refusing to start: losing the interface should not also lose the session.
    let named = settings.device.as_deref().and_then(|wanted| {
        let found = host
            .output_devices()
            .ok()?
            .find(|device| device_name(device).is_ok_and(|name| name == wanted));
        if found.is_none() {
            log::warn!("output device `{wanted}` is not available; using the default");
        }
        found
    });
    let is_default = named.is_none();
    let device = named
        .or_else(|| host.default_output_device())
        .ok_or(EngineError::NoOutputDevice)?;
    let (device, supported) = match device.default_output_config() {
        Ok(supported) => (device, supported),
        Err(error) if is_default => {
            let Some(endpoint) = concrete_default(&host, &device) else {
                return Err(error.into());
            };
            log::warn!("the default output would not open ({error}); opening the device it is");
            let supported = endpoint.default_output_config()?;
            (endpoint, supported)
        }
        Err(error) => return Err(error.into()),
    };
    let sample_format = supported.sample_format();
    let mut config = supported.config();

    // Honour the device's own channel count and rate; only override the rate when the caller
    // asked for one the device actually advertises.
    if let Some(rate) = settings.sample_rate
        && rate != config.sample_rate
        && supports_rate(&device, config.channels, sample_format, rate)
    {
        config.sample_rate = rate;
    }

    let (min_buffer, max_buffer) = match supported.buffer_size() {
        SupportedBufferSize::Range { min, max } => (*min, *max),
        SupportedBufferSize::Unknown => (0, 0),
    };
    let max_block = match settings.block_frames {
        Some(frames) => {
            let frames = preferred_block_size(frames, min_buffer, max_buffer);
            config.buffer_size = BufferSize::Fixed(frames);
            frames as usize
        }
        // The callback may still deliver more than this; the renderer splits what it gets.
        None if max_buffer > 0 => (max_buffer as usize).min(DEFAULT_MAX_BLOCK),
        None => DEFAULT_MAX_BLOCK,
    };

    Ok(DeviceSetup {
        host: host.id().name().to_owned(),
        outputs,
        name: device_name(&device)?,
        device,
        config,
        sample_format,
        max_block: max_block.max(1),
    })
}

/// The endpoint `default` currently points at, as a device of its own rather than "the default".
///
/// On Windows cpal opens "the default" through `ActivateAudioInterfaceAsync`, which completes on
/// the system's thread pool, and its device-change notifications run on that pool too — where
/// cpal joins whichever thread they land on to a single-threaded apartment for the rest of the
/// thread's life. After a device change or a wake from sleep, an activation that reaches such a
/// thread fails with `RPC_E_CHANGED_MODE`, whatever the thread that asked had joined, which is
/// why opening on the opener thread did not cure it. A concrete endpoint is activated
/// synchronously on the thread that asks. What it gives up is following a later change of
/// default, until the next time the output is reopened.
fn concrete_default(host: &cpal::Host, default: &cpal::Device) -> Option<cpal::Device> {
    let id = default.id().ok()?;
    host.output_devices()
        .ok()?
        .find(|device| device.id().is_ok_and(|candidate| candidate == id))
}

fn preferred_block_size(frames: u32, min_buffer: u32, max_buffer: u32) -> u32 {
    if max_buffer > 0 {
        // `clamp` panics when its bounds cross, which a backend advertising a degenerate range
        // would otherwise make happen inside what is supposed to be a fallible open.
        let lowest = min_buffer.max(1).min(max_buffer);
        frames.clamp(lowest, max_buffer)
    } else {
        frames.max(1).min(DEFAULT_MAX_BLOCK as u32)
    }
}

fn supports_rate(
    device: &cpal::Device,
    channels: cpal::ChannelCount,
    format: SampleFormat,
    rate: cpal::SampleRate,
) -> bool {
    match device.supported_output_configs() {
        Ok(configs) => configs.into_iter().any(|range| {
            range.channels() == channels
                && range.sample_format() == format
                && range.min_sample_rate() <= rate
                && rate <= range.max_sample_rate()
        }),
        Err(_) => false,
    }
}

/// Whether the stream is still running after reporting this error.
///
/// cpal's error callback carries more than deaths. `DeviceChanged` is the default device being
/// rerouted under a still-running stream — its own documentation says no rebuild is required —
/// `RealtimeDenied` is a refused scheduling promotion, and `Xrun` reports a missed buffer.
/// Treating those as fatal would clear `running` while the audio thread is still consuming the
/// command queue, and [`AudioDevice::discard_pending`] would then start draining commands out
/// from under it: two consumers on one queue, every later command landing on either at random.
pub(crate) fn stream_survives(kind: cpal::ErrorKind) -> bool {
    matches!(
        kind,
        cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::Xrun
    )
}

/// Publishes one backend error without formatting, allocating, locking or blocking.
pub(crate) fn note_stream_error(kind: cpal::ErrorKind, running: &AtomicBool, notices: &AtomicU32) {
    if stream_survives(kind) {
        notices.fetch_or(RECOVERABLE_STREAM_NOTICE, Ordering::Release);
    } else {
        running.store(false, Ordering::Release);
        notices.fetch_or(FATAL_STREAM_NOTICE, Ordering::Release);
    }
}

fn build_stream(
    device: &cpal::Device,
    config: StreamConfig,
    format: SampleFormat,
    engine: AudioEngine,
    running: Arc<AtomicBool>,
    notices: Arc<AtomicU32>,
) -> Result<cpal::Stream, EngineError> {
    // Some backends invoke this under the same realtime constraints as the data callback. Publish
    // flags only; Session polls and reports them from its ordinary thread. A fatal notice also
    // clears `running`, which makes the otherwise-live stream object visibly dead and prevents a
    // command queue nobody consumes from filling forever.
    let on_error = move |error: cpal::Error| {
        note_stream_error(error.kind(), &running, &notices);
    };
    let mut engine = engine;
    let stream = match format {
        SampleFormat::I8 => device.build_output_stream(
            config,
            move |data: &mut [i8], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::I24 => device.build_output_stream(
            config,
            move |data: &mut [I24], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::I32 => device.build_output_stream(
            config,
            move |data: &mut [i32], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::I64 => device.build_output_stream(
            config,
            move |data: &mut [i64], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::U8 => device.build_output_stream(
            config,
            move |data: &mut [u8], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::U24 => device.build_output_stream(
            config,
            move |data: &mut [U24], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::U32 => device.build_output_stream(
            config,
            move |data: &mut [u32], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::U64 => device.build_output_stream(
            config,
            move |data: &mut [u64], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        SampleFormat::F64 => device.build_output_stream(
            config,
            move |data: &mut [f64], info: &cpal::OutputCallbackInfo| {
                engine.fill_at(data, info.timestamp())
            },
            on_error,
            None,
        )?,
        other => return Err(EngineError::UnsupportedSampleFormat(other.to_string())),
    };
    Ok(stream)
}

/// An immutable selection schedule and its independent audio clock.
struct NotePreview {
    track: usize,
    events: Arc<[crate::ScheduledEvent]>,
    position: u64,
    next: usize,
    active: [u32; 128],
}

/// The audio-thread half of the engine.
pub(crate) struct AudioEngine {
    graph: Option<Box<RenderGraph>>,
    preview: Option<(Arc<AudioBuffer>, usize)>,
    output_preview: Option<OutputPreview>,
    note_preview: Option<NotePreview>,
    transport: Transport,
    commands: Receiver<EngineCommand>,
    returned_graphs: Sender<Retired>,
    /// Retired data waiting for room in the return queue. Fixed capacity: pushing never
    /// allocates.
    ///
    /// The `Box` inside [`Retired::Graph`] is what travels down the return channel, and
    /// unwrapping it here would mean copying a large struct out of the heap and boxing it
    /// again to send it — an allocation on the audio thread, which is exactly what this whole
    /// mechanism exists to avoid.
    retired: Vec<Retired>,
    /// One ownership-carrying command deferred while the return path is full.
    deferred_retiring: Option<EngineCommand>,
    playhead: Arc<AtomicU64>,
    /// Frames of count-in left, published beside the playhead and read by the same stranger.
    ///
    /// A take started with a count-in in front of it begins writing at once, so its file opens
    /// with however much of the count the input stream happened to catch. The two streams run on
    /// their own clocks and neither can say where the other began — but the pair of numbers a
    /// capture stamps together, at the first block that reaches it, can. This is the other half
    /// of that pair.
    count_in: Arc<AtomicU64>,
    /// Whether the last callback had a count-in running, so the end of one is published once.
    ///
    /// The cell above is written from both threads and this is what keeps them out of each
    /// other's way: the audio thread only writes it while it is counting, and for the one
    /// callback that finishes a count.
    counting_in: bool,
    meters: Arc<MeterBank>,
    /// Mirrors `transport.playing` for the UI, published once per callback.
    playing: Arc<AtomicBool>,
    /// Set when the graph's delay compensation no longer matches what its chains need.
    ///
    /// Published only when a command could have changed it, rather than every callback: the
    /// answer costs a virtual call per effect, and nothing but writing an effect parameter can
    /// move it — every other way of changing a chain arrives as a whole new graph.
    latency_stale: Arc<AtomicBool>,
    /// Where this engine says it is audible, for a capture to line a take up against.
    clock: Arc<crate::clock::OutputClock>,
    /// Counts device callbacks, so the other side can tell a stream that runs from one that
    /// merely exists.
    callbacks: Arc<AtomicU64>,
    output_gain: f32,
    scratch: AudioBuffer,
    sample_rate: f64,
    channels: usize,
    max_block: usize,
}

/// Finished PCM stays owned until a later command retires it off the callback thread.
struct OutputPreview {
    request: OutputPreviewRequest,
    position: usize,
}

impl OutputPreview {
    fn fill(&mut self, out: &mut AudioBuffer) {
        out.clear();
        let buffer = &self.request.buffer;
        let controls = &self.request.status.controls;
        let seek = controls.seek.swap(u64::MAX, Ordering::Relaxed);
        if seek != u64::MAX {
            self.position = (seek as usize).min(buffer.frame_count());
            controls
                .position
                .store(self.position as u64, Ordering::Relaxed);
        }
        if controls.paused.load(Ordering::Relaxed) {
            return;
        }
        let volume = f32::from_bits(controls.volume.load(Ordering::Relaxed));
        let frames = buffer.frame_count();
        let loop_start = usize::try_from(controls.loop_start.load(Ordering::Relaxed))
            .ok()
            .filter(|start| *start < frames);
        let total = out.frame_count();
        let mut written = 0;
        while written < total {
            if self.position >= frames {
                // A loop wraps here, inside the block, so a seamless cycle stays seamless.
                match loop_start {
                    Some(start) => self.position = start,
                    None => break,
                }
            }
            let count = (total - written).min(frames - self.position);
            for channel in 0..out.channel_count().min(2) {
                let source = if buffer.channel_count() == 1 {
                    0
                } else {
                    channel
                };
                for frame in 0..count {
                    let at = self.position + frame;
                    let value = if out.channel_count() == 1 && buffer.channel_count() == 2 {
                        (buffer.sample(0, at) + buffer.sample(1, at)) * 0.5
                    } else {
                        buffer.sample(source, at)
                    };
                    out.channel_mut(channel)[written + frame] = if value.is_finite() {
                        value * volume
                    } else {
                        0.0
                    };
                }
            }
            self.position += count;
            written += count;
        }
        controls
            .position
            .store(self.position as u64, Ordering::Relaxed);
        if self.position == frames && loop_start.is_none() {
            self.request.status.finish();
        }
    }
}

impl AudioEngine {
    // Ten arguments, all of them shared state the callback needs; grouping them into a struct
    // would only move the same list one level down.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        commands: Receiver<EngineCommand>,
        returned_graphs: Sender<Retired>,
        playhead: Arc<AtomicU64>,
        count_in: Arc<AtomicU64>,
        meters: Arc<MeterBank>,
        playing: Arc<AtomicBool>,
        latency_stale: Arc<AtomicBool>,
        sample_rate: f64,
        channels: usize,
        max_block: usize,
    ) -> Self {
        let max_block = max_block.max(1);
        let mut scratch = AudioBuffer::new(channels.max(1), max_block, sample_rate);
        scratch.reserve_frames(max_block);
        Self {
            graph: None,
            preview: None,
            output_preview: None,
            note_preview: None,
            transport: Transport::new(),
            commands,
            returned_graphs,
            retired: Vec::with_capacity(RETIRED_GRAPH_SLOTS),
            deferred_retiring: None,
            playhead,
            count_in,
            counting_in: false,
            meters,
            playing,
            latency_stale,
            clock: Arc::default(),
            callbacks: Arc::default(),
            output_gain: 1.0,
            scratch,
            sample_rate,
            channels: channels.max(1),
            max_block,
        }
    }

    /// Publishes into `clock` rather than a clock of the engine's own.
    pub(crate) fn with_clock(mut self, clock: Arc<crate::clock::OutputClock>) -> Self {
        self.clock = clock;
        self
    }

    /// Counts callbacks into `callbacks` rather than a counter of the engine's own.
    pub(crate) fn with_callbacks(mut self, callbacks: Arc<AtomicU64>) -> Self {
        self.callbacks = callbacks;
        self
    }

    /// Fills one device buffer that the device will start playing at `playback`.
    ///
    /// [`Self::fill`], and then the one thing only the callback knows: which virtual frame
    /// will be heard when. The next block starts where the transport now stands, it plays
    /// right after this one, and everything in it was held back by the graph's delay
    /// compensation. See [`crate::clock`].
    pub(crate) fn fill_at<T>(&mut self, data: &mut [T], timestamp: cpal::OutputStreamTimestamp)
    where
        T: Sample + FromSample<f32>,
    {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
        self.fill(data);
        let frames = data.len() / self.channels;
        let called = timestamp.callback.as_nanos();
        let playback = timestamp.playback.as_nanos();
        if !self.transport.playing || playback == 0 {
            self.clock.stop();
            return;
        }
        let count = self.transport.frames_to_count_in_end().unwrap_or(0);
        let compensation = self
            .graph
            .as_ref()
            .map_or(0, |graph| graph.latency_frames());
        let frame = i64::try_from(self.transport.position_frames)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(count).unwrap_or(i64::MAX))
            .saturating_sub(i64::try_from(compensation).unwrap_or(i64::MAX));
        let after = (frames as f64 / self.sample_rate * 1e9).round() as u128;
        let nanos = u64::try_from(playback.saturating_add(after)).unwrap_or(0);
        let ahead =
            u64::try_from(playback.saturating_add(after).saturating_sub(called)).unwrap_or(0);
        self.clock
            .publish_ahead(frame, nanos, self.sample_rate, ahead);
    }

    /// Republishes whether the graph's compensation still matches its chains.
    fn publish_latency(&self) {
        let stale = self
            .graph
            .as_ref()
            .is_some_and(|graph| graph.latency_is_stale());
        self.latency_stale.store(stale, Ordering::Relaxed);
    }

    /// Fills one interleaved device buffer. This is the realtime path.
    pub(crate) fn fill<T>(&mut self, data: &mut [T])
    where
        T: Sample + FromSample<f32>,
    {
        self.poll_commands();

        let frames = data.len() / self.channels;
        let mut written = 0;
        while written < frames {
            let limit = (frames - written).min(self.max_block);
            let count = self.note_preview_segment(limit);
            self.scratch.set_frame_count(count);
            let previewing = self
                .output_preview
                .as_ref()
                .is_some_and(|preview| preview.request.status.is_pending_or_playing());
            if previewing {
                self.output_preview
                    .as_mut()
                    .expect("an active preview exists")
                    .fill(&mut self.scratch);
            } else {
                match &mut self.graph {
                    Some(graph) => {
                        render_block(graph, &mut self.transport, &mut self.scratch, false);
                    }
                    None => self.scratch.clear(),
                }
            }
            if let Some((buffer, cursor)) = &mut self.preview
                && *cursor < buffer.frame_count()
            {
                // Preview bypasses even a muted master and works with an empty document.
                self.scratch.clear();
                let available = count.min(buffer.frame_count() - *cursor);
                for channel in 0..self.channels {
                    let source = if buffer.channel_count() == 1 {
                        0
                    } else {
                        channel
                    };
                    for frame in 0..available {
                        self.scratch.channel_mut(channel)[frame] =
                            buffer.sample(source, *cursor + frame);
                    }
                }
                *cursor += available;
            }
            let start = written * self.channels;
            let end = start + count * self.channels;
            let output = &mut data[start..end];
            let ducked = cfg!(target_os = "android") && OUTPUT_DUCKED.load(Ordering::Relaxed);
            if cfg!(target_os = "android") && (ducked || self.output_gain != 1.0) {
                interleave_ducked(
                    &self.scratch,
                    output,
                    self.channels,
                    &mut self.output_gain,
                    ducked,
                    self.sample_rate,
                );
            } else {
                interleave(&self.scratch, output, self.channels);
            }
            if previewing {
                self.meters.clear_tracks_from(0);
                if let Some(graph) = &self.graph {
                    graph.signal_meters.reset();
                }
                for channel in 0..2 {
                    let peak = if channel < self.scratch.channel_count() {
                        self.scratch
                            .channel(channel)
                            .iter()
                            .map(|value| value.abs())
                            .fold(0.0, f32::max)
                    } else {
                        0.0
                    };
                    self.meters
                        .report_master(channel, peak, count, self.sample_rate);
                }
            } else {
                self.publish_meters(count);
            }
            written += count;
            if let Some(preview) = &mut self.note_preview {
                preview.position = preview.position.saturating_add(count as u64);
            }
        }
        // Automation writes effect parameters while rendering, and those parameters may change
        // a plugin's declared latency. Re-check once per callback after every such write.
        self.publish_latency();
        // A trailing partial frame the device asked for is silence rather than stale samples.
        for sample in &mut data[frames * self.channels..] {
            *sample = T::from_sample(0.0f32);
        }

        self.playhead
            .store(self.transport.position_frames, Ordering::Relaxed);
        // Only while there is a count to report, and once more when it ends. Publishing a zero
        // every callback would look harmless and is the one thing this cell must not do: the UI
        // thread writes the count it is *about* to ask for before sending the command, because an
        // input stream can hand over its first block before the audio thread has picked the
        // command up — and a callback in that gap would overwrite the figure with a zero, which
        // reads as "the count is over" and leaves a whole count-in at the head of the take.
        match self.transport.frames_to_count_in_end() {
            Some(left) => {
                self.count_in.store(left, Ordering::Relaxed);
                self.counting_in = true;
            }
            None if self.counting_in => {
                self.count_in.store(0, Ordering::Relaxed);
                self.counting_in = false;
            }
            None => {}
        }
        self.playing
            .store(self.transport.playing, Ordering::Relaxed);
    }

    fn publish_meters(&self, frames: usize) {
        let Some(graph) = &self.graph else {
            for channel in 0..2 {
                self.meters
                    .report_master(channel, 0.0, frames, self.sample_rate);
            }
            return;
        };
        let metered = graph.track_count().min(self.meters.track_capacity());
        for index in 0..metered {
            self.meters.report_track(
                index,
                graph.track_channel_peaks(index),
                graph.track_sides_differ(index),
                frames,
                self.sample_rate,
            );
        }
        for channel in 0..2 {
            self.meters.report_master(
                channel,
                graph.master_channel_peak(channel),
                frames,
                self.sample_rate,
            );
        }
        self.meters
            .report_master_width(graph.master_sides_differ(), frames, self.sample_rate);
    }

    fn poll_commands(&mut self) {
        self.flush_retired();
        if self.retired.len() < RETIRED_GRAPH_SLOTS
            && let Some(command) = self.deferred_retiring.take()
        {
            self.apply(command);
        }
        while self.deferred_retiring.is_none() {
            let Ok(command) = self.commands.try_recv() else {
                break;
            };
            if self.retired.len() == RETIRED_GRAPH_SLOTS && command_may_retire(&command) {
                self.deferred_retiring = Some(command);
                break;
            }
            self.apply(command);
        }
    }

    /// Hands stashed retirements back to the UI thread as soon as the queue has room.
    fn flush_retired(&mut self) {
        while let Some(load) = self.retired.pop() {
            match self.returned_graphs.try_send(load) {
                Ok(()) => {}
                Err(TrySendError::Full(load)) => {
                    self.retired.push(load);
                    break;
                }
                // The owner disappeared while the stream is still alive. Keep ownership in the
                // same bounded stash and stop accepting further retiring commands once it fills;
                // dropping `load` here would run plugin and buffer destructors on the callback.
                Err(TrySendError::Disconnected(load)) => {
                    self.retired.push(load);
                    break;
                }
            }
        }
    }

    fn retire(&mut self, load: Retired) {
        match self.returned_graphs.try_send(load) {
            Ok(()) => {}
            Err(TrySendError::Full(load)) => self.retired.push(load),
            Err(TrySendError::Disconnected(load)) => {
                // `poll_commands` admits an ownership-carrying command only while this bounded
                // stash has room. Retain it until the stream and AudioEngine are destroyed by
                // their owner; receiver disconnect is not permission to destroy it here.
                debug_assert!(self.retired.len() < RETIRED_GRAPH_SLOTS);
                self.retired.push(load);
            }
        }
    }

    fn apply(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::PlayNotePreview { track, events } => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                let next = NotePreview {
                    track,
                    events,
                    position: 0,
                    next: 0,
                    active: [0; 128],
                };
                if let Some(previous) = self.note_preview.replace(next) {
                    self.retire(Retired::NotePreview(previous.events));
                }
            }
            EngineCommand::StopNotePreview => self.stop_note_preview(),
            EngineCommand::SetGraph(graph) => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                // Meters past the new track count would otherwise sit at the level a deleted
                // track last reached, with nothing left to report them down.
                self.meters.clear_tracks_from(graph.track_count());
                if let Some(previous) = self.graph.replace(graph) {
                    self.retire(Retired::Graph(previous));
                }
                // A freshly built graph is compensated for its own chains, so this clears any
                // staleness the graph it replaced had reported.
                self.publish_latency();
            }
            EngineCommand::Play => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                self.transport.playing = true;
            }
            EngineCommand::CountIn(count) => self.transport.set_count_in(count),
            EngineCommand::Stop => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                self.transport.playing = false;
                // A count nobody is going to play to is over. Left running, it would hold the
                // next press of Play at the position this one was stopped at, counting out the
                // rest of a bar somebody has already walked away from.
                self.transport.count_in = None;
                if let Some(graph) = &mut self.graph {
                    graph.reset_voices();
                }
            }
            EngineCommand::Seek { frames } => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                self.transport.seek(frames);
                // Counted in to a position the transport is no longer at.
                self.transport.count_in = None;
                // Jumping the playhead must not leave notes hanging.
                if let Some(graph) = &mut self.graph {
                    graph.reset_voices();
                }
            }
            EngineCommand::SetLoop {
                enabled,
                start,
                end,
            } => self.transport.set_loop(enabled, start, end),
            EngineCommand::SetTrackGain { index, gain_db } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_track_gain_db(index, gain_db);
                }
            }
            EngineCommand::SetTrackPan { index, pan } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_track_pan(index, pan);
                }
            }
            EngineCommand::SetTrackMute { index, mute } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_track_mute(index, mute);
                }
            }
            EngineCommand::SetSoloResolution(audible) => {
                if let Some(graph) = &mut self.graph {
                    graph.set_live_audible(&audible);
                }
                self.retire(Retired::SoloResolution(audible));
            }
            EngineCommand::SetOutputGain {
                track,
                output,
                gain_db,
            } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_output_gain_db(track, output, gain_db);
                }
            }
            EngineCommand::SetMasterGain(gain_db) => {
                if let Some(graph) = &mut self.graph {
                    graph.set_master_gain_db(gain_db);
                }
            }
            EngineCommand::SetMasterPan(pan) => {
                if let Some(graph) = &mut self.graph {
                    graph.set_master_pan(pan);
                }
            }
            EngineCommand::SetEffectParam {
                track,
                slot,
                param,
                value,
            } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_effect_param(track, slot, param, value);
                }
                // A look-ahead length is a parameter like any other, so this is the one command
                // that can leave the delay lines compensating for the wrong number of frames.
                self.publish_latency();
            }
            EngineCommand::SetInstrumentParam {
                track,
                param,
                value,
            } => {
                if let Some(graph) = &mut self.graph {
                    graph.set_instrument_param(track, param, value);
                }
            }
            EngineCommand::UpdateInstrumentPatch { track, patch } => match &mut self.graph {
                Some(graph) => {
                    if let Some(previous) = graph.apply_instrument_patch(track, patch) {
                        self.retire(Retired::InstrumentPatch(previous));
                    }
                }
                None => self.retire(Retired::InstrumentPatch(patch)),
            },
            EngineCommand::NoteOn {
                track,
                pitch,
                velocity,
            } => {
                if let Some(graph) = &mut self.graph {
                    graph.note_on(track, pitch, velocity);
                }
            }
            EngineCommand::NoteOff { track, pitch } => {
                if let Some(graph) = &mut self.graph {
                    graph.note_off(track, pitch);
                }
            }
            EngineCommand::PitchBend { track, semitones } => {
                if let Some(graph) = &mut self.graph {
                    graph.pitch_bend(track, semitones);
                }
            }
            EngineCommand::Controller {
                track,
                number,
                value,
            } => {
                if let Some(graph) = &mut self.graph {
                    graph.controller(track, number, value);
                }
            }
            EngineCommand::PlayOneShot { track, buffer } => match &mut self.graph {
                Some(graph) => {
                    if let Some(previous) = graph.play_one_shot(track, buffer) {
                        self.retire(Retired::Buffer(previous));
                    }
                }
                // No graph, nowhere to play it — and nowhere to free it either.
                None => self.retire(Retired::Buffer(buffer)),
            },
            EngineCommand::StopOneShot { track } => {
                if let Some(graph) = &mut self.graph {
                    graph.stop_one_shot(track);
                }
            }
            EngineCommand::PlayOutputPreview(request) => {
                self.stop_note_preview();
                let buffer = &request.buffer;
                if !request.status.is_pending_or_playing()
                    || buffer.sample_rate() != self.sample_rate
                    || buffer.frame_count() == 0
                {
                    request.status.finish();
                    self.retire(Retired::OutputPreview(request));
                    return;
                }
                self.stop_preview();
                self.transport.playing = false;
                self.transport.count_in = None;
                if let Some(graph) = &mut self.graph {
                    graph.panic();
                }
                self.meters.reset();
                let next = OutputPreview {
                    request,
                    position: 0,
                };
                if let Some(previous) = self.output_preview.replace(next) {
                    previous.request.status.finish();
                    self.retire(Retired::OutputPreview(previous.request));
                }
            }
            EngineCommand::StopOutputPreview => self.stop_output_preview(),
            EngineCommand::SetMetronome(enabled) => {
                if let Some(graph) = &mut self.graph {
                    graph.set_metronome(enabled);
                }
            }
            EngineCommand::PlayPreview(buffer) => {
                self.stop_note_preview();
                if !buffer.sample_rate().is_finite()
                    || (buffer.sample_rate() - self.sample_rate).abs() > 0.1
                {
                    self.retire(Retired::Buffer(buffer));
                } else {
                    self.stop_output_preview();
                    self.transport.playing = false;
                    self.transport.count_in = None;
                    if let Some(graph) = &mut self.graph {
                        graph.panic();
                    }
                    if let Some((previous, _)) = self.preview.replace((buffer, 0)) {
                        self.retire(Retired::Buffer(previous));
                    }
                }
            }
            EngineCommand::StopPreview => self.stop_preview(),
            EngineCommand::Panic => {
                self.stop_note_preview();
                self.stop_preview();
                self.stop_output_preview();
                if let Some(graph) = &mut self.graph {
                    graph.panic();
                }
                self.meters.reset();
            }
        }
    }

    fn stop_preview(&mut self) {
        if let Some((buffer, cursor)) = &mut self.preview {
            *cursor = buffer.frame_count();
        }
    }

    /// Splits rendering at the next preview event, so the stopped transport has an audio clock.
    fn note_preview_segment(&mut self, limit: usize) -> usize {
        let Some(preview) = &mut self.note_preview else {
            return limit;
        };
        while let Some(scheduled) = preview.events.get(preview.next) {
            if scheduled.frame > preview.position {
                break;
            }
            if let Some(graph) = &mut self.graph {
                match scheduled.event {
                    auris_core::NoteEvent::NoteOn {
                        key: pitch,
                        velocity,
                        ..
                    } => {
                        graph.note_on(preview.track, pitch, velocity);
                        let active = &mut preview.active[pitch.min(127) as usize];
                        *active = active.saturating_add(1);
                    }
                    auris_core::NoteEvent::NoteOff { key: pitch, .. } => {
                        graph.note_off(preview.track, pitch);
                        let active = &mut preview.active[pitch.min(127) as usize];
                        *active = active.saturating_sub(1);
                    }
                    _ => {}
                }
            }
            preview.next += 1;
        }
        preview.events.get(preview.next).map_or(limit, |event| {
            limit
                .min(
                    event
                        .frame
                        .saturating_sub(preview.position)
                        .min(usize::MAX as u64) as usize,
                )
                .max(1)
        })
    }

    fn stop_note_preview(&mut self) {
        let Some(preview) = &mut self.note_preview else {
            return;
        };
        if let Some(graph) = &mut self.graph {
            for (pitch, active) in preview.active.iter().enumerate() {
                for _ in 0..*active {
                    graph.note_off(preview.track, pitch as u8);
                }
            }
        }
        preview.active.fill(0);
        preview.next = preview.events.len();
    }

    fn stop_output_preview(&mut self) {
        if let Some(preview) = &mut self.output_preview {
            preview.request.status.finish();
        }
    }
}

fn command_may_retire(command: &EngineCommand) -> bool {
    matches!(
        command,
        EngineCommand::SetGraph(_)
            | EngineCommand::SetSoloResolution(_)
            | EngineCommand::UpdateInstrumentPatch { .. }
            | EngineCommand::PlayOneShot { .. }
            | EngineCommand::PlayNotePreview { .. }
            | EngineCommand::PlayPreview(_)
            | EngineCommand::PlayOutputPreview(_)
    )
}

/// Writes the planar mix bus into an interleaved device buffer.
fn interleave<T>(source: &AudioBuffer, data: &mut [T], channels: usize)
where
    T: Sample + FromSample<f32>,
{
    for (frame, slot) in data.chunks_mut(channels).enumerate() {
        for (channel, sample) in slot.iter_mut().enumerate() {
            *sample = T::from_sample(source.sample(channel, frame));
        }
    }
}

// Audio focus belongs to the Android application, including previews and replacement streams.
static OUTPUT_DUCKED: AtomicBool = AtomicBool::new(false);

/// Attenuate Android device playback only, leaving the mix, meters and exports unchanged.
#[cfg(target_os = "android")]
pub fn set_android_output_ducked(ducked: bool) {
    OUTPUT_DUCKED.store(ducked, Ordering::Relaxed);
}

// Ramp over 20 ms, advancing once per frame even across short callbacks.
fn interleave_ducked<T: Sample + FromSample<f32>>(
    source: &AudioBuffer,
    data: &mut [T],
    channels: usize,
    gain: &mut f32,
    ducked: bool,
    rate: f64,
) {
    const LOW: f32 = 0.2;
    let step = (1.0 - LOW) / (rate as f32 * 0.020).max(1.0);
    for (frame, slot) in data.chunks_mut(channels).enumerate() {
        *gain = if ducked {
            (*gain - step).max(LOW)
        } else {
            (*gain + step).min(1.0)
        };
        for (channel, sample) in slot.iter_mut().enumerate() {
            *sample = T::from_sample(source.sample(channel, frame) * *gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_duck_ramps_across_blocks_without_changing_the_mix() {
        let source =
            AudioBuffer::from_planar(vec![vec![1.; 600], vec![-0.5; 600]], 48000.).unwrap();
        let mut out = [0.0_f32; 1200];
        let mut gain = 1.0;
        for (ducked, expected) in [(true, 0.5), (true, 0.2), (false, 0.7), (false, 1.0)] {
            let previous = gain;
            interleave_ducked(&source, &mut out, 2, &mut gain, ducked, 48000.);
            assert!((out[0] - previous).abs() < 0.001);
            assert!((gain - expected).abs() < 0.0001);
            assert!(
                out.as_chunks::<2>()
                    .0
                    .iter()
                    .all(|frame| frame[1] == -0.5 * frame[0])
            );
        }
        assert_eq!(gain, 1.0);
        assert_eq!(source.sample(0, 0), 1.0);
    }

    #[test]
    fn the_default_output_is_found_among_the_devices() {
        // A machine with no output (CI) has nothing to find; one with an output must find the
        // same endpoint, and as a device that is not itself the default handle.
        let host = cpal::default_host();
        let Some(default) = host.default_output_device() else {
            return;
        };
        // ALSA's default is a PCM plugin route rather than one of the cards it enumerates, so on
        // Linux there may be nothing to find; the endpoint this exists for is WASAPI's.
        let endpoint = concrete_default(&host, &default);
        if cfg!(target_os = "linux") && endpoint.is_none() {
            return;
        }
        let endpoint = endpoint.expect("the default is listed");
        assert_eq!(endpoint.id().unwrap(), default.id().unwrap());
        assert!(endpoint.default_output_config().is_ok());
    }

    #[test]
    fn continuous_device_ranges_include_standard_sample_rates() {
        let mut rates = Vec::new();
        add_sample_rate_range(&mut rates, 8_000, 192_000);
        rates.sort_unstable();
        for expected in [44_100, 48_000, 88_200, 96_000] {
            assert!(rates.contains(&expected), "missing {expected} Hz");
        }
    }
    use crate::testkit::{self, TONE_AMPLITUDE};
    use crate::transport::CountIn;
    use auris_core::ParamId;
    use auris_core::automation::AutomationCurve;
    use auris_core::param::ParamTarget;
    use auris_core::project::{AudioSourceBank, Note, Project};
    use auris_core::time::Ticks;

    const SAMPLE_RATE: f64 = 48_000.0;

    fn preview_request(buffer: Arc<AudioBuffer>) -> OutputPreviewRequest {
        OutputPreviewRequest::new(buffer, Arc::new(AtomicBool::new(true)))
    }

    #[test]
    fn compiled_asio_backend_requires_the_windows_feature() {
        // Check compiled backends without enumerating or opening installed drivers.
        let has_asio = cpal::ALL_HOSTS.iter().any(|host| host.name() == "ASIO");
        assert_eq!(has_asio, cfg!(all(target_os = "windows", feature = "asio")));
    }

    #[test]
    fn windows_builds_always_include_wasapi() {
        if cfg!(target_os = "windows") {
            assert!(cpal::ALL_HOSTS.iter().any(|host| host.name() == "WASAPI"));
        }
    }

    #[test]
    fn failed_stream_is_dropped_before_its_command_queue_is_drained() {
        struct DropSignal(Arc<AtomicBool>);

        impl Drop for DropSignal {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        let stopped = Arc::new(AtomicBool::new(false));
        let mut stream = Some(DropSignal(Arc::clone(&stopped)));
        let drained = after_stream_stopped(&mut stream, || {
            assert!(stopped.load(Ordering::Relaxed));
            2
        });

        assert!(stream.is_none());
        assert_eq!(drained, 2);
    }

    #[test]
    fn a_rerouted_default_device_is_not_a_dead_stream() {
        // cpal documents both of these as errors the stream survives; treating them as deaths
        // hands the command queue to `discard_pending` while the callback is still consuming it.
        assert!(stream_survives(cpal::ErrorKind::DeviceChanged));
        assert!(stream_survives(cpal::ErrorKind::RealtimeDenied));
    }

    #[test]
    fn a_missed_buffer_keeps_the_stream_running() {
        let running = AtomicBool::new(true);
        let notices = AtomicU32::new(0);

        note_stream_error(cpal::ErrorKind::Xrun, &running, &notices);

        assert!(running.load(Ordering::Acquire));
        assert_eq!(
            crate::handle::take_stream_notices(&notices),
            crate::StreamNotices {
                recoverable: true,
                fatal: false,
            }
        );
    }

    #[test]
    fn a_lost_device_still_kills_the_stream() {
        assert!(!stream_survives(cpal::ErrorKind::DeviceNotAvailable));
        assert!(!stream_survives(cpal::ErrorKind::StreamInvalidated));
        assert!(!stream_survives(cpal::ErrorKind::HostUnavailable));
    }

    #[test]
    fn stream_callbacks_publish_atomic_notices_for_later_reporting() {
        let running = AtomicBool::new(true);
        let notices = AtomicU32::new(0);

        note_stream_error(cpal::ErrorKind::DeviceChanged, &running, &notices);
        assert!(running.load(Ordering::Acquire));
        assert_eq!(
            crate::handle::take_stream_notices(&notices),
            crate::StreamNotices {
                recoverable: true,
                fatal: false,
            }
        );

        note_stream_error(cpal::ErrorKind::DeviceNotAvailable, &running, &notices);
        assert!(!running.load(Ordering::Acquire));
        assert_eq!(
            crate::handle::take_stream_notices(&notices),
            crate::StreamNotices {
                recoverable: false,
                fatal: true,
            }
        );
        assert_eq!(
            crate::handle::take_stream_notices(&notices),
            crate::StreamNotices::default()
        );
    }

    fn held_note_project() -> Project {
        let mut project = Project::new("Device", SAMPLE_RATE);
        let track = project.add_instrument_track("Lead", testkit::TONE_ID);
        let clip = project
            .add_midi_clip(track, "Clip", Ticks::ZERO, Ticks::from_beats(8.0))
            .unwrap();
        project.midi_clip_mut(clip).unwrap().notes.push(Note::new(
            60,
            Ticks::ZERO,
            Ticks::from_beats(8.0),
        ));
        project
    }

    fn graph() -> Box<RenderGraph> {
        Box::new(RenderGraph::build(
            &held_note_project(),
            &AudioSourceBank::new(),
            &testkit::registry(),
            256,
        ))
    }

    fn phrase_events() -> Arc<[crate::ScheduledEvent]> {
        use auris_core::NoteEvent;
        [
            (0, NoteEvent::note_on(0, 60, 0.8)),
            (31, NoteEvent::NoteOff { frame: 0, key: 60 }),
            (57, NoteEvent::note_on(0, 64, 0.5)),
            (101, NoteEvent::NoteOff { frame: 0, key: 64 }),
        ]
        .into_iter()
        .map(|(frame, event)| crate::ScheduledEvent { frame, event })
        .collect::<Vec<_>>()
        .into()
    }

    #[test]
    fn note_phrase_preserves_sample_timed_rests_without_advancing_transport_or_allocating() {
        let (mut engine, commands, _, _, playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands
            .send(EngineCommand::PlayNotePreview {
                track: 0,
                events: phrase_events(),
            })
            .unwrap();
        let mut data = [0.0f32; 256];
        assert_eq!(
            testkit::count_heap_operations(|| engine.fill(&mut data)),
            (0, 0)
        );
        for (frame, pair) in data.as_chunks::<2>().0.iter().enumerate() {
            let expected = if frame < 31 || (57..101).contains(&frame) {
                TONE_AMPLITUDE
            } else {
                0.0
            };
            assert!(
                (pair[0] - expected).abs() < 1e-6,
                "frame {frame}: {} != {expected}",
                pair[0]
            );
        }
        assert_eq!(playhead.load(Ordering::Relaxed), 0);
        engine.fill(&mut data);
        assert!(
            data.iter().all(|sample| *sample == 0.0),
            "a phrase plays once"
        );
    }

    #[test]
    fn stopping_a_phrase_releases_notes_and_replacement_retires_the_schedule() {
        let (mut engine, commands, retired, _, _) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands
            .send(EngineCommand::PlayNotePreview {
                track: 0,
                events: phrase_events(),
            })
            .unwrap();
        let mut data = [0.0f32; 32];
        engine.fill(&mut data);
        commands.send(EngineCommand::StopNotePreview).unwrap();
        assert_eq!(
            testkit::count_heap_operations(|| engine.fill(&mut data)),
            (0, 0)
        );
        assert!(data.iter().all(|sample| *sample == 0.0));
        assert!(retired.is_empty(), "stopping retains the allocation");
        commands
            .send(EngineCommand::PlayNotePreview {
                track: 0,
                events: phrase_events(),
            })
            .unwrap();
        assert_eq!(
            testkit::count_heap_operations(|| engine.fill(&mut data)),
            (0, 0)
        );
        assert!(matches!(retired.try_recv(), Ok(Retired::NotePreview(_))));
        commands.send(EngineCommand::Seek { frames: 0 }).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn cancelling_overlapping_notes_of_the_same_pitch_releases_every_attack() {
        use auris_core::NoteEvent;
        let (mut engine, commands, _, _, _) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let events = [
            crate::ScheduledEvent {
                frame: 0,
                event: NoteEvent::note_on(0, 60, 0.8),
            },
            crate::ScheduledEvent {
                frame: 5,
                event: NoteEvent::note_on(0, 60, 0.8),
            },
            crate::ScheduledEvent {
                frame: 100,
                event: NoteEvent::NoteOff { frame: 0, key: 60 },
            },
            crate::ScheduledEvent {
                frame: 200,
                event: NoteEvent::NoteOff { frame: 0, key: 60 },
            },
        ]
        .into();
        commands
            .send(EngineCommand::PlayNotePreview { track: 0, events })
            .unwrap();
        let mut data = [0.0f32; 32];
        engine.fill(&mut data);
        commands.send(EngineCommand::StopNotePreview).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| *sample == 0.0));
    }

    #[allow(clippy::type_complexity)]
    fn engine() -> (
        AudioEngine,
        Sender<EngineCommand>,
        Receiver<Retired>,
        Arc<MeterBank>,
        Arc<AtomicU64>,
    ) {
        let (command_tx, command_rx) = crossbeam_channel::bounded(16);
        let (graph_tx, graph_rx) = crossbeam_channel::bounded(16);
        let meters = Arc::new(MeterBank::new(8));
        let playhead = Arc::new(AtomicU64::new(0));
        let engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::clone(&playhead),
            Arc::new(AtomicU64::new(0)),
            Arc::clone(&meters),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            2,
            256,
        );
        (engine, command_tx, graph_rx, meters, playhead)
    }

    /// The same, with the count-in cell handed back as well.
    ///
    /// The return queue comes back too, and only because it must outlive the engine: a receiver
    /// dropped early turns every retired graph into a stash entry, which is another test's
    /// subject and noise in this one.
    #[allow(clippy::type_complexity)]
    fn counting_engine() -> (
        AudioEngine,
        Sender<EngineCommand>,
        Arc<AtomicU64>,
        Receiver<Retired>,
    ) {
        let (command_tx, command_rx) = crossbeam_channel::bounded(16);
        let (graph_tx, graph_rx) = crossbeam_channel::bounded(16);
        let count_in = Arc::new(AtomicU64::new(0));
        let engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::clone(&count_in),
            Arc::new(MeterBank::new(8)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            2,
            256,
        );
        (engine, command_tx, count_in, graph_rx)
    }

    #[test]
    fn a_count_in_that_has_been_asked_for_is_not_published_away_before_it_arrives() {
        // The bug this exists for: a take opens the moment Record is pressed, and its first block
        // of audio can reach the capture before the audio thread has picked the command up. The
        // count is therefore written down by the thread that asked for it — and a callback in
        // that gap must not put a zero back over it, which reads as "the count is over" and
        // leaves a whole count-in at the head of the take.
        let (mut engine, commands, count_in, _graphs) = counting_engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let mut data = [0.0f32; 512];

        count_in.store(1_000, Ordering::Relaxed);
        engine.fill(&mut data);
        assert_eq!(
            count_in.load(Ordering::Relaxed),
            1_000,
            "the callback published a zero over a count that had been asked for"
        );

        // Once the command lands, the audio thread owns the figure and counts it down. 512
        // samples of interleaved stereo is 256 frames.
        commands
            .send(EngineCommand::CountIn(CountIn::new(1, 1_000, 1)))
            .unwrap();
        commands.send(EngineCommand::Play).unwrap();
        engine.fill(&mut data);
        assert_eq!(count_in.load(Ordering::Relaxed), 744);

        // And the end of the count is published, once, so the take after this one is not trimmed
        // by a count nobody played.
        for _ in 0..4 {
            engine.fill(&mut data);
        }
        assert_eq!(count_in.load(Ordering::Relaxed), 0);
        count_in.store(2_000, Ordering::Relaxed);
        engine.fill(&mut data);
        assert_eq!(
            count_in.load(Ordering::Relaxed),
            2_000,
            "the cell was not left alone"
        );
    }

    #[test]
    fn a_cancelled_count_in_is_published_as_over() {
        let (mut engine, commands, count_in, _graphs) = counting_engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let mut data = [0.0f32; 512];
        commands
            .send(EngineCommand::CountIn(CountIn::new(8, 24_000, 4)))
            .unwrap();
        commands.send(EngineCommand::Play).unwrap();
        engine.fill(&mut data);
        assert!(count_in.load(Ordering::Relaxed) > 0);

        commands.send(EngineCommand::Stop).unwrap();
        engine.fill(&mut data);
        assert_eq!(count_in.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn an_engine_without_a_graph_writes_silence() {
        let (mut engine, _commands, _graphs, _meters, playhead) = engine();
        let mut data = [1.0f32; 512];
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| *sample == 0.0));
        assert_eq!(playhead.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn chord_and_output_auditions_replace_each_other_without_resuming_old_audio() {
        for chord_first in [true, false] {
            let (mut engine, commands, _retired, _meters, _playhead) = engine();
            for chord in [chord_first, !chord_first] {
                let value = if chord { 0.25 } else { 0.5 };
                let buffer = Arc::new(
                    AudioBuffer::from_planar(vec![vec![value; 128]], SAMPLE_RATE).unwrap(),
                );
                let (start, stop_other) = if chord {
                    (
                        EngineCommand::PlayPreview(buffer),
                        EngineCommand::StopOutputPreview,
                    )
                } else {
                    (
                        EngineCommand::PlayOutputPreview(preview_request(buffer)),
                        EngineCommand::StopPreview,
                    )
                };
                commands.send(start).unwrap();
                let mut data = [0.0_f32; 32];
                engine.fill(&mut data);
                assert!(data.iter().all(|sample| *sample == value));
                // A stale stop from the other UI must not stop the new audition.
                commands.send(stop_other).unwrap();
                engine.fill(&mut data);
                assert!(data.iter().all(|sample| *sample == value));
            }
            commands.send(EngineCommand::Stop).unwrap();
            let mut data = [1.0_f32; 32];
            engine.fill(&mut data);
            assert!(data.iter().all(|sample| *sample == 0.0));
        }
    }

    #[test]
    fn output_preview_initial_controls_are_applied_before_the_first_block() {
        let (device, handle) = start_silent(&AudioSettings::default());
        let rate = handle.sample_rate();
        let buffer = Arc::new(AudioBuffer::from_planar(vec![vec![0.5; 128]], rate).unwrap());
        let status = handle
            .play_output_preview_with(
                buffer,
                crate::OutputPreviewOptions {
                    position_seconds: 32.0 / rate,
                    volume: 0.0,
                    loop_start_seconds: None,
                },
            )
            .unwrap();
        let EngineCommand::PlayOutputPreview(request) =
            device.idle_commands.as_ref().unwrap().try_recv().unwrap()
        else {
            panic!("expected a prepared preview");
        };
        let mut preview = OutputPreview {
            request,
            position: 0,
        };
        let mut out = AudioBuffer::stereo(8, rate);
        preview.fill(&mut out);
        assert_eq!(
            out.peak(),
            0.0,
            "muted starts must not leak an initial block"
        );
        assert_eq!(status.position_seconds(), 40.0 / rate);
        status.set_volume(0.5);
        status.seek_seconds(-1.0);
        preview.fill(&mut out);
        assert_eq!(out.peak(), 0.25);
        assert_eq!(status.position_seconds(), 8.0 / rate);
        status.set_volume(f32::NAN);
        status.seek_seconds(f64::NAN);
        preview.fill(&mut out);
        assert_eq!(out.peak(), 0.25);
        assert_eq!(status.position_seconds(), 16.0 / rate);
    }

    #[test]
    fn a_looping_output_preview_wraps_inside_the_block_and_never_completes() {
        let (device, handle) = start_silent(&AudioSettings::default());
        let rate = handle.sample_rate();
        // A ramp makes every frame name its own position.
        let buffer = Arc::new(
            AudioBuffer::from_planar(vec![(0..10).map(|n| n as f32).collect()], rate).unwrap(),
        );
        let status = handle
            .play_output_preview_with(
                buffer,
                crate::OutputPreviewOptions {
                    position_seconds: 6.0 / rate,
                    loop_start_seconds: Some(4.0 / rate),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(status.is_looping());
        let EngineCommand::PlayOutputPreview(request) =
            device.idle_commands.as_ref().unwrap().try_recv().unwrap()
        else {
            panic!("expected a prepared preview");
        };
        let mut preview = OutputPreview {
            request,
            position: 0,
        };
        let mut out = AudioBuffer::new(1, 16, rate);
        preview.fill(&mut out);
        assert_eq!(
            out.channel(0),
            &[
                6.0, 7.0, 8.0, 9.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0
            ],
            "the lead-in plays once, then the cycle repeats without a gap"
        );
        assert_eq!(status.position_seconds(), 10.0 / rate);
        assert!(status.is_pending_or_playing(), "a loop never completes");
        preview.fill(&mut out);
        assert_eq!(out.channel(0)[0], 4.0);
        // A loop point past the end is no loop at all.
        let once = Arc::new(AudioBuffer::from_planar(vec![vec![1.0; 4]], rate).unwrap());
        let status = handle
            .play_output_preview_with(
                once,
                crate::OutputPreviewOptions {
                    loop_start_seconds: Some(4.0 / rate),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!status.is_looping());
    }

    #[test]
    fn output_preview_pause_seek_volume_and_completion_use_the_audio_clock() {
        let (mut engine, commands, _retired, _meters, playhead) = engine();
        let audio = Arc::new(
            AudioBuffer::from_planar(
                vec![(0..128).map(|n| n as f32 / 128.0).collect()],
                SAMPLE_RATE,
            )
            .unwrap(),
        );
        let request = preview_request(audio);
        let status = request.status.clone();
        commands
            .send(EngineCommand::PlayOutputPreview(request))
            .unwrap();
        let mut out = [0.0_f32; 16];
        engine.fill(&mut out);
        assert_eq!(status.position_seconds(), 8.0 / SAMPLE_RATE);
        status.set_paused(true);
        engine.fill(&mut out);
        assert_eq!(out, [0.0; 16]);
        assert_eq!(status.position_seconds(), 8.0 / SAMPLE_RATE);
        assert!(status.is_active());
        assert!(!status.is_playing());
        status.seek_seconds(32.0 / SAMPLE_RATE);
        engine.fill(&mut out);
        assert_eq!(status.position_seconds(), 32.0 / SAMPLE_RATE);
        status.set_volume(0.5);
        status.set_paused(false);
        engine.fill(&mut out);
        assert_eq!(out[0], 0.125);
        assert_eq!(status.position_seconds(), 40.0 / SAMPLE_RATE);
        status.set_volume(0.0);
        engine.fill(&mut out);
        assert_eq!(out, [0.0; 16]);
        assert_eq!(status.position_seconds(), 48.0 / SAMPLE_RATE);
        status.seek_seconds(200.0);
        engine.fill(&mut out);
        assert_eq!(status.position_seconds(), status.duration_seconds());
        assert!(!status.is_active());
        status.seek_seconds(0.0);
        status.set_paused(false);
        engine.fill(&mut out);
        assert!(
            !status.is_active(),
            "a finished or stopped request cannot restart itself"
        );
        assert_eq!(playhead.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn output_preview_bypasses_the_master_and_does_not_advance_the_song() {
        let (mut engine, commands, _retired, _meters, playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::SetMasterGain(-60.0)).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let audio = Arc::new(AudioBuffer::from_planar(vec![vec![0.25; 17]], SAMPLE_RATE).unwrap());
        commands
            .send(EngineCommand::PlayOutputPreview(preview_request(audio)))
            .unwrap();
        let mut data = [1.0f32; 64];
        engine.fill(&mut data);
        assert_eq!(&data[..34], &[0.25; 34]);
        assert!(data[34..].iter().all(|sample| *sample == 0.0));
        assert_eq!(playhead.load(Ordering::Relaxed), 0);
        assert!(!engine.transport.playing);
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn preview_status_tracks_completion_without_clearing_a_new_pending_audition() {
        let (mut engine, commands, _retired, _meters, _playhead) = engine();
        let first = preview_request(Arc::new(AudioBuffer::stereo(16, SAMPLE_RATE)));
        let first_status = first.status.clone();
        commands
            .send(EngineCommand::PlayOutputPreview(first))
            .unwrap();
        assert!(
            first_status.is_active(),
            "queued playback is already active"
        );

        let next = preview_request(Arc::new(AudioBuffer::stereo(256, SAMPLE_RATE)));
        let next_status = next.status.clone();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert!(
            !first_status.is_active(),
            "natural completion clears the ticket"
        );
        assert!(
            next_status.is_active(),
            "an older callback cannot clear a new request"
        );
        commands
            .send(EngineCommand::PlayOutputPreview(next))
            .unwrap();
        engine.fill(&mut data);
        assert!(next_status.is_active());
        commands.send(EngineCommand::StopOutputPreview).unwrap();
        engine.fill(&mut data);
        assert!(!next_status.is_active());
    }

    #[test]
    fn replacing_a_preview_and_transport_changes_complete_its_status() {
        for interrupt in [
            EngineCommand::StopOutputPreview,
            EngineCommand::Play,
            EngineCommand::Stop,
            EngineCommand::Seek { frames: 0 },
            EngineCommand::SetGraph(graph()),
            EngineCommand::Panic,
            EngineCommand::PlayOutputPreview(preview_request(Arc::new(AudioBuffer::stereo(
                256,
                SAMPLE_RATE,
            )))),
        ] {
            let (mut engine, commands, _retired, _meters, _playhead) = engine();
            let request = preview_request(Arc::new(AudioBuffer::stereo(256, SAMPLE_RATE)));
            let status = request.status.clone();
            commands
                .send(EngineCommand::PlayOutputPreview(request))
                .unwrap();
            let mut data = [0.0f32; 64];
            engine.fill(&mut data);
            assert!(status.is_active());
            commands.send(interrupt).unwrap();
            engine.fill(&mut data);
            assert!(!status.is_active());
        }
    }

    #[test]
    fn preview_status_is_inactive_without_a_live_output_device() {
        let (device, handle) = start_silent(&AudioSettings::default());
        let buffer = Arc::new(AudioBuffer::stereo(128, handle.sample_rate()));
        let headless = handle.play_output_preview(Arc::clone(&buffer)).unwrap();
        assert!(!headless.is_active());
        handle.running.store(true, Ordering::Relaxed);
        let status = handle.play_output_preview(buffer).unwrap();
        assert!(status.is_active());
        handle.running.store(false, Ordering::Relaxed);
        assert!(
            !status.is_active(),
            "device failure clears visible playback"
        );
        handle.running.store(true, Ordering::Relaxed);
        drop(device);
        assert!(
            !status.is_active(),
            "a retained handle cannot outlive its device"
        );
    }

    #[test]
    fn cancelled_queued_preview_leaves_transport_and_current_audition_untouched() {
        let (mut engine, commands, returned, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let buffer =
            Arc::new(AudioBuffer::from_planar(vec![vec![0.25; 256]], SAMPLE_RATE).unwrap());
        let cancelled = preview_request(Arc::clone(&buffer));
        cancelled.status.stop();
        commands
            .send(EngineCommand::PlayOutputPreview(cancelled))
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert!(engine.transport.playing);
        assert!(data.iter().any(|value| *value != 0.0));
        assert!(matches!(returned.try_recv(), Ok(Retired::OutputPreview(_))));

        let playing = preview_request(Arc::clone(&buffer));
        let playing_status = playing.status.clone();
        commands
            .send(EngineCommand::PlayOutputPreview(playing))
            .unwrap();
        engine.fill(&mut data);
        let cancelled = preview_request(buffer);
        cancelled.status.stop();
        commands
            .send(EngineCommand::PlayOutputPreview(cancelled))
            .unwrap();
        engine.fill(&mut data);
        assert!(playing_status.is_active());
        assert_eq!(data, [0.25; 64]);
        assert!(matches!(returned.try_recv(), Ok(Retired::OutputPreview(_))));
    }

    #[test]
    fn direct_preview_cancellation_bypasses_a_full_command_queue() {
        let (mut engine, commands, _returned, _meters, _playhead) = engine();
        let buffer =
            Arc::new(AudioBuffer::from_planar(vec![vec![0.25; 256]], SAMPLE_RATE).unwrap());
        let playing = preview_request(Arc::clone(&buffer));
        let status = playing.status.clone();
        commands
            .send(EngineCommand::PlayOutputPreview(playing))
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert_eq!(data, [0.25; 64]);
        for _ in 0..commands.capacity().unwrap() {
            commands
                .try_send(EngineCommand::SetMasterGain(0.0))
                .unwrap();
        }
        assert!(matches!(
            commands.try_send(EngineCommand::StopOutputPreview),
            Err(TrySendError::Full(_))
        ));
        let next = preview_request(buffer);
        let next_status = next.status.clone();
        status.stop();
        assert!(!status.is_active());
        assert!(
            next_status.is_active(),
            "cancellation is limited to its request"
        );
        engine.fill(&mut data);
        assert_eq!(data, [0.0; 64]);
        commands
            .send(EngineCommand::PlayOutputPreview(next))
            .unwrap();
        engine.fill(&mut data);
        assert_eq!(data, [0.25; 64]);
        assert!(next_status.is_active());
    }

    #[test]
    fn preview_completion_and_stop_keep_buffer_destruction_off_the_audio_thread() {
        let (mut engine, commands, returned, _meters, _playhead) = engine();
        let audio = Arc::new(AudioBuffer::from_planar(vec![vec![0.25; 16]], SAMPLE_RATE).unwrap());
        let weak = Arc::downgrade(&audio);
        commands
            .send(EngineCommand::PlayOutputPreview(preview_request(audio)))
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert!(
            weak.upgrade().is_some(),
            "completion retains the finished PCM"
        );
        commands.send(EngineCommand::StopOutputPreview).unwrap();
        engine.fill(&mut data);
        assert!(
            weak.upgrade().is_some(),
            "Stop never frees PCM on the callback"
        );
        let next = Arc::new(AudioBuffer::from_planar(vec![vec![0.4; 64]], SAMPLE_RATE).unwrap());
        assert!(command_may_retire(&EngineCommand::PlayOutputPreview(
            preview_request(Arc::clone(&next))
        )));
        commands
            .send(EngineCommand::PlayOutputPreview(preview_request(next)))
            .unwrap();
        engine.fill(&mut data);
        assert_eq!(data, [0.4; 64]);
        let retired = returned.try_recv().unwrap();
        assert!(matches!(retired, Retired::OutputPreview(_)));
        assert!(weak.upgrade().is_some());
        drop(retired);
        assert!(
            weak.upgrade().is_none(),
            "the owner thread releases retired PCM"
        );
    }

    #[test]
    fn update_instrument_patch_retires_payload_off_audio_thread() {
        let (mut engine, commands, returned, _meters, _playhead) = engine();
        let payload: auris_core::RuntimePatch = Arc::new(42_u64);
        let weak = Arc::downgrade(&payload);
        assert!(command_may_retire(&EngineCommand::UpdateInstrumentPatch {
            track: 0,
            patch: Arc::clone(&payload),
        }));
        commands
            .send(EngineCommand::UpdateInstrumentPatch {
                track: 0,
                patch: payload,
            })
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        let retired = returned.try_recv().unwrap();
        assert!(matches!(retired, Retired::InstrumentPatch(_)));
        assert!(
            weak.upgrade().is_some(),
            "callback hands the patch back instead of dropping it"
        );
        drop(retired);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn output_preview_downmixes_stereo_and_meters_decay_without_a_graph() {
        let audio = Arc::new(
            AudioBuffer::from_planar(vec![vec![0.0; 16], vec![0.6; 16]], SAMPLE_RATE).unwrap(),
        );
        let mut preview = OutputPreview {
            request: preview_request(audio),
            position: 0,
        };
        let mut mono = AudioBuffer::from_planar(vec![vec![0.0; 16]], SAMPLE_RATE).unwrap();
        preview.fill(&mut mono);
        assert_eq!(mono.channel(0), &[0.3; 16]);
        let (mut engine, commands, _retired, meters, _playhead) = engine();
        commands
            .send(EngineCommand::PlayOutputPreview(preview_request(Arc::new(
                mono,
            ))))
            .unwrap();
        let mut data = [0.0; 32];
        engine.fill(&mut data);
        let peak = meters.master_peak();
        assert!(peak > 0.0);
        engine.fill(&mut data);
        assert!(meters.master_peak() < peak);
    }

    #[test]
    fn transport_commands_stop_output_preview_and_wrong_rate_is_rejected() {
        let (mut engine, commands, returned, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let audio =
            Arc::new(AudioBuffer::from_planar(vec![vec![0.25; 1024]], SAMPLE_RATE).unwrap());
        commands
            .send(EngineCommand::PlayOutputPreview(preview_request(audio)))
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        commands.send(EngineCommand::Stop).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| *sample == 0.0));
        commands.send(EngineCommand::Play).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().any(|sample| *sample != 0.0));
        let invalid =
            Arc::new(AudioBuffer::from_planar(vec![vec![0.9; 64]], SAMPLE_RATE * 2.0).unwrap());
        let request = preview_request(invalid);
        let status = request.status.clone();
        commands
            .send(EngineCommand::PlayOutputPreview(request))
            .unwrap();
        engine.fill(&mut data);
        assert!(
            !status.is_active(),
            "rejected playback clears its pending status"
        );
        assert!(
            engine.transport.playing,
            "a rejected buffer leaves current transport alone"
        );
        assert!(matches!(returned.try_recv(), Ok(Retired::OutputPreview(_))));
    }

    #[test]
    fn installing_a_graph_and_playing_produces_audio() {
        let (mut engine, commands, _graphs, _meters, playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();

        let mut data = [0.0f32; 1_024];
        engine.fill(&mut data);
        // 1024 samples of interleaved stereo is 512 frames.
        assert_eq!(playhead.load(Ordering::Relaxed), 512);
        for sample in data {
            assert!((sample - TONE_AMPLITUDE).abs() < 1e-5, "got {sample}");
        }
    }

    #[test]
    fn outputs_reuse_a_live_opener_and_replace_a_disconnected_one() {
        let name = || std::thread::current().name().map(str::to_owned);
        let first = on_opener_thread(move || Ok(name())).unwrap();
        let second = on_opener_thread(move || Ok(name())).unwrap();
        assert_eq!(first.as_deref(), Some("auris-audio-open"));
        assert_eq!(first, second);
        assert!(matches!(
            on_opener_thread(|| Err::<(), _>(EngineError::NoOutputDevice)),
            Err(EngineError::NoOutputDevice)
        ));
        // A failed thread spawn leaves a sender with no receiver. A later open must be able to
        // replace it once resources become available again, rather than fail for the whole run.
        let (sender, receiver) = crossbeam_channel::unbounded::<OpenJob>();
        drop(receiver);
        *OPENER.lock().unwrap() = Some(sender);
        assert!(matches!(
            on_opener_thread(|| Ok(())),
            Err(EngineError::NoOutputDevice)
        ));
        assert_eq!(on_opener_thread(|| Ok(42)).unwrap(), 42);
    }

    /// A callback called at `nanos` whose block is played at once.
    fn at(nanos: u64) -> cpal::OutputStreamTimestamp {
        let instant = cpal::StreamInstant::from_nanos(nanos);
        cpal::OutputStreamTimestamp {
            callback: instant,
            playback: instant,
        }
    }

    #[test]
    fn the_output_clock_says_which_frame_is_heard_when() {
        let (engine, commands, _graphs, _meters, _playhead) = engine();
        let clock = Arc::new(crate::clock::OutputClock::default());
        let mut engine = engine.with_clock(Arc::clone(&clock));
        let mut data = [0.0f32; 1_024];

        // Stopped: nothing is moving, so there is nothing to line a take up against.
        engine.fill_at(&mut data, at(1_000_000_000));
        assert_eq!(clock.read(), None);

        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        engine.fill_at(&mut data, at(2_000_000_000));
        let heard = clock.read().unwrap();
        // The next block starts at frame 512 and plays as soon as this one, 512 frames long,
        // has finished playing.
        assert_eq!(heard.frame, 512);
        assert_eq!(
            heard.nanos,
            2_000_000_000 + (512.0 / SAMPLE_RATE * 1e9).round() as u64
        );
        assert_eq!(heard.rate, SAMPLE_RATE);

        // A backend that reports no instant leaves nothing to measure against either.
        engine.fill_at(&mut data, at(0));
        assert_eq!(clock.read(), None);
    }

    #[test]
    fn a_replaced_one_shot_travels_back_as_retired_data() {
        // The Arc must never lose its last reference on the audio thread, so the swap hands
        // the previous buffer up the same channel retired graphs use.
        let (mut engine, commands, graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let voice = || {
            let mut buffer = AudioBuffer::new(1, 64, SAMPLE_RATE);
            buffer.channel_mut(0)[..64].fill(0.5);
            Arc::new(buffer)
        };
        commands
            .send(EngineCommand::PlayOneShot {
                track: 0,
                buffer: voice(),
            })
            .unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert_eq!(
            graphs.try_iter().count(),
            0,
            "the first play replaces nothing"
        );

        commands
            .send(EngineCommand::PlayOneShot {
                track: 0,
                buffer: voice(),
            })
            .unwrap();
        engine.fill(&mut data);
        let retired: Vec<Retired> = graphs.try_iter().collect();
        assert_eq!(retired.len(), 1);
        assert!(
            matches!(retired[0], Retired::Buffer(_)),
            "the replaced buffer travels back to the UI thread"
        );
    }

    #[test]
    fn independent_preview_plays_without_tracks_stops_and_retires_off_thread() {
        let (mut engine, commands, retired, _meters, playhead) = engine();
        let mut buffer = AudioBuffer::new(1, 64, SAMPLE_RATE);
        buffer.channel_mut(0).fill(0.25);
        let buffer = Arc::new(buffer);
        commands
            .send(EngineCommand::PlayPreview(Arc::clone(&buffer)))
            .unwrap();
        let mut data = [0.0_f32; 32];
        engine.fill(&mut data);
        assert!(data.iter().all(|v| *v == 0.25));
        assert_eq!(playhead.load(Ordering::Relaxed), 0);
        commands.send(EngineCommand::StopPreview).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|v| *v == 0.0));
        assert!(retired.is_empty(), "stopping retains the allocation");
        commands
            .send(EngineCommand::PlayPreview(Arc::clone(&buffer)))
            .unwrap();
        engine.fill(&mut data);
        assert!(matches!(retired.try_recv(), Ok(Retired::Buffer(_))));
        for _ in 0..4 {
            engine.fill(&mut data);
        }
        assert!(data.iter().all(|v| *v == 0.0), "the buffer plays once");
        commands.send(EngineCommand::PlayPreview(buffer)).unwrap();
        commands.send(EngineCommand::Panic).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn replacing_a_graph_hands_the_old_one_back() {
        let (mut engine, commands, graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        let mut data = [0.0f32; 64];
        engine.fill(&mut data);
        assert_eq!(graphs.try_iter().count(), 0);

        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        engine.fill(&mut data);
        assert_eq!(
            graphs.try_iter().count(),
            1,
            "the retired graph must travel back to the UI thread"
        );
    }

    #[test]
    fn stop_and_seek_release_sounding_notes() {
        let (mut engine, commands, _graphs, _meters, playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let mut data = [0.0f32; 256];
        engine.fill(&mut data);

        commands.send(EngineCommand::Stop).unwrap();
        engine.fill(&mut data);
        assert!(data.iter().all(|sample| sample.abs() < 1e-6));
        assert_eq!(playhead.load(Ordering::Relaxed), 128);

        commands
            .send(EngineCommand::Seek { frames: 96_000 })
            .unwrap();
        engine.fill(&mut data);
        assert_eq!(playhead.load(Ordering::Relaxed), 96_000);
    }

    #[test]
    fn meters_follow_the_master_bus() {
        let (mut engine, commands, _graphs, meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let mut data = [0.0f32; 512];
        engine.fill(&mut data);
        assert!((meters.master_peak() - TONE_AMPLITUDE).abs() < 1e-5);
        assert!((meters.track_peak(0) - TONE_AMPLITUDE).abs() < 1e-5);

        commands.send(EngineCommand::Panic).unwrap();
        engine.fill(&mut data);
        assert!(meters.master_peak() < 1e-5);
    }

    #[test]
    fn a_master_fader_command_reaches_the_graph() {
        let (mut engine, commands, _graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        commands
            .send(EngineCommand::SetMasterGain(-6.020_6))
            .unwrap();
        let mut data = [0.0f32; 512];
        engine.fill(&mut data);
        engine.fill(&mut data);
        for sample in data {
            assert!((sample - TONE_AMPLITUDE * 0.5).abs() < 1e-4, "got {sample}");
        }
    }

    #[test]
    fn integer_output_formats_are_converted() {
        let (mut engine, commands, _graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();

        let mut signed = [0i16; 128];
        engine.fill(&mut signed);
        // 0.5 of full scale in i16 is around 16 384.
        assert!((signed[0] as i32 - 16_384).abs() < 64, "got {}", signed[0]);

        let mut unsigned = [0u16; 128];
        engine.fill(&mut unsigned);
        // The same level in u16, whose origin is 32 768.
        assert!(
            (unsigned[0] as i32 - 49_152).abs() < 64,
            "got {}",
            unsigned[0]
        );
    }

    fn assert_output_sample<T>(engine: &mut AudioEngine)
    where
        T: Sample + FromSample<f32> + Copy,
        f32: FromSample<T>,
    {
        let mut data = vec![T::from_sample(0.0); 128];
        engine.fill(&mut data);
        let sample = f32::from_sample(data[0]);
        assert!((sample - TONE_AMPLITUDE).abs() < 0.02, "got {sample}");
    }

    #[test]
    fn every_pcm_output_format_is_converted() {
        let (mut engine, commands, _graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();

        assert_output_sample::<i8>(&mut engine);
        assert_output_sample::<i16>(&mut engine);
        assert_output_sample::<I24>(&mut engine);
        assert_output_sample::<i32>(&mut engine);
        assert_output_sample::<i64>(&mut engine);
        assert_output_sample::<u8>(&mut engine);
        assert_output_sample::<u16>(&mut engine);
        assert_output_sample::<U24>(&mut engine);
        assert_output_sample::<u32>(&mut engine);
        assert_output_sample::<u64>(&mut engine);
        assert_output_sample::<f32>(&mut engine);
        assert_output_sample::<f64>(&mut engine);
    }

    #[test]
    fn an_unknown_device_buffer_range_bounds_the_preferred_block() {
        assert_eq!(preferred_block_size(0, 0, 0), 1);
        assert_eq!(
            preferred_block_size(u32::MAX, 0, 0),
            DEFAULT_MAX_BLOCK as u32
        );
        assert_eq!(preferred_block_size(512, 0, 0), 512);
    }

    #[test]
    fn a_live_solo_resolution_fades_instead_of_stepping() {
        let (mut engine, commands, retired, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();

        let mut before = [0.0f32; 256];
        engine.fill(&mut before);
        assert!((before[0] - TONE_AMPLITUDE).abs() < 1e-5);

        commands
            .send(EngineCommand::SetSoloResolution(
                vec![false].into_boxed_slice(),
            ))
            .unwrap();
        let mut after = [0.0f32; 512];
        engine.fill(&mut after);

        assert!(
            (after[0] - before[254]).abs() < 1e-5,
            "solo resolution stepped from {} to {}",
            before[254],
            after[0]
        );
        assert_eq!(after[510], 0.0, "the fade never reached silence");
        assert!(matches!(retired.try_recv(), Ok(Retired::SoloResolution(_))));
    }

    /// Builds an engine for a device with `channels` channels.
    #[allow(clippy::type_complexity)]
    fn engine_with_channels(
        channels: usize,
    ) -> (AudioEngine, Sender<EngineCommand>, Receiver<Retired>) {
        let (command_tx, command_rx) = crossbeam_channel::bounded(64);
        let (graph_tx, graph_rx) = crossbeam_channel::bounded(64);
        let engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(8)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            channels,
            256,
        );
        (engine, command_tx, graph_rx)
    }

    #[test]
    fn a_mono_device_gets_the_downmix() {
        let (mut engine, commands, _graphs) = engine_with_channels(1);
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        // 300 frames through a 256-frame engine also exercises the chunk split.
        let mut data = [0.0f32; 300];
        engine.fill(&mut data);
        for sample in data {
            assert!((sample - TONE_AMPLITUDE).abs() < 1e-5, "got {sample}");
        }
    }

    #[test]
    fn a_seven_channel_device_is_fed_without_touching_the_extra_channels() {
        let channels = 7;
        let (mut engine, commands, _graphs) = engine_with_channels(channels);
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        // Deliberately not a whole number of frames.
        let mut data = [1.0f32; 7 * 300 + 3];
        engine.fill(&mut data);
        for (index, sample) in data.iter().enumerate() {
            if index >= 7 * 300 {
                assert_eq!(*sample, 0.0, "the trailing partial frame must be silence");
            } else if index % channels < 2 {
                assert!((sample - TONE_AMPLITUDE).abs() < 1e-5, "index {index}");
            } else {
                assert_eq!(*sample, 0.0, "channel {} must be silent", index % channels);
            }
        }
    }

    #[test]
    fn a_parameter_that_moves_a_plugins_latency_reports_the_graph_as_stale() {
        // Every other way of changing a chain arrives as a whole new graph, so this is the only
        // path that can leave the delay lines compensating for a length no longer being used.
        // The audio thread cannot re-size them itself — that would allocate — so it raises a flag
        // and the session rebuilds.
        let (command_tx, command_rx) = crossbeam_channel::bounded(16);
        let (graph_tx, graph_rx) = crossbeam_channel::bounded(16);
        let latency_stale = Arc::new(AtomicBool::new(false));
        let mut engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(8)),
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&latency_stale),
            SAMPLE_RATE,
            2,
            256,
        );

        let mut project = held_note_project();
        let track = project.tracks[0].id;
        project.add_effect(Some(track), testkit::LOOKAHEAD_ID);
        project.add_instrument_track("Plain", testkit::TONE_ID);
        let built = Box::new(RenderGraph::build(
            &project,
            &AudioSourceBank::new(),
            &testkit::registry(),
            256,
        ));

        let mut data = [0.0f32; 512];
        command_tx.send(EngineCommand::SetGraph(built)).unwrap();
        engine.fill(&mut data);
        assert!(
            !latency_stale.load(Ordering::Relaxed),
            "a freshly built graph compensates for its own chains"
        );

        command_tx
            .send(EngineCommand::SetEffectParam {
                track: Some(0),
                slot: 0,
                param: ParamId(0),
                value: 0.0,
            })
            .unwrap();
        engine.fill(&mut data);
        assert!(
            latency_stale.load(Ordering::Relaxed),
            "shortening the look-ahead left the other track compensated for the old length"
        );

        // Installing a rebuilt graph clears it again.
        let rebuilt = Box::new(RenderGraph::build(
            &project,
            &AudioSourceBank::new(),
            &testkit::registry(),
            256,
        ));
        command_tx.send(EngineCommand::SetGraph(rebuilt)).unwrap();
        engine.fill(&mut data);
        assert!(!latency_stale.load(Ordering::Relaxed));
        drop(graph_rx);
    }

    #[test]
    fn automation_that_moves_a_plugins_latency_reports_the_graph_as_stale() {
        let (command_tx, command_rx) = crossbeam_channel::bounded(16);
        let (graph_tx, _graph_rx) = crossbeam_channel::bounded(16);
        let latency_stale = Arc::new(AtomicBool::new(false));
        let mut engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(8)),
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&latency_stale),
            SAMPLE_RATE,
            2,
            256,
        );

        let mut project = held_note_project();
        let track = project.tracks[0].id;
        let slot = project
            .add_effect(Some(track), testkit::LOOKAHEAD_ID)
            .expect("the track exists");
        project.automation.set_point(
            ParamTarget::Effect {
                track: Some(track),
                slot,
                param: ParamId(0),
            },
            None,
            AutomationCurve::Linear,
            Ticks::ZERO,
            0.0,
        );
        let graph = Box::new(RenderGraph::build(
            &project,
            &AudioSourceBank::new(),
            &testkit::registry(),
            256,
        ));

        command_tx.send(EngineCommand::SetGraph(graph)).unwrap();
        command_tx.send(EngineCommand::Play).unwrap();
        engine.fill(&mut [0.0f32; 512]);

        assert!(
            latency_stale.load(Ordering::Relaxed),
            "the automated write changed the plugin after compensation was built"
        );
    }

    #[test]
    fn retired_graphs_survive_a_full_return_queue() {
        let (command_tx, command_rx) = crossbeam_channel::bounded(64);
        // A return queue far too small for the traffic, so the stash is exercised.
        let (graph_tx, graph_rx) = crossbeam_channel::bounded(1);
        let mut engine = AudioEngine::new(
            command_rx,
            graph_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(8)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            2,
            128,
        );
        let mut data = [0.0f32; 256];
        let sent = 40;
        let mut returned = 0;
        for _ in 0..sent {
            let _ = command_tx.try_send(EngineCommand::SetGraph(graph()));
            engine.fill(&mut data);
            returned += graph_rx.try_iter().count();
        }
        for _ in 0..sent {
            engine.fill(&mut data);
            returned += graph_rx.try_iter().count();
        }
        // Every graph but the one still installed must have reached the UI thread to be dropped.
        assert_eq!(
            returned,
            sent - 1,
            "a retired graph was dropped or stranded"
        );
    }

    #[test]
    fn a_full_retirement_stash_does_not_block_transport_commands() {
        let (command_tx, command_rx) = crossbeam_channel::bounded(16);
        let (return_tx, return_rx) = crossbeam_channel::bounded(1);
        return_tx
            .send(Retired::SoloResolution(Vec::new().into_boxed_slice()))
            .unwrap();
        let mut engine = AudioEngine::new(
            command_rx,
            return_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(0)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            2,
            128,
        );
        for _ in 0..RETIRED_GRAPH_SLOTS {
            engine
                .retired
                .push(Retired::SoloResolution(Vec::new().into_boxed_slice()));
        }
        command_tx.send(EngineCommand::Play).unwrap();

        engine.poll_commands();

        assert!(engine.transport.playing);
        assert_eq!(engine.retired.len(), RETIRED_GRAPH_SLOTS);
        drop(return_rx);
    }

    #[test]
    fn a_disconnected_return_path_drops_retirements_only_after_the_callback_is_owned_again() {
        use crate::handle::RetirementDropProbe;

        let owner = std::thread::current().id();
        let (command_tx, command_rx) = crossbeam_channel::bounded(1);
        let (return_tx, return_rx) = crossbeam_channel::bounded(1);
        drop(return_rx);
        let engine = AudioEngine::new(
            command_rx,
            return_tx,
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(MeterBank::new(0)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            SAMPLE_RATE,
            2,
            128,
        );
        drop(command_tx);
        let (dropped_tx, dropped_rx) = std::sync::mpsc::channel();

        let mut engine = std::thread::spawn(move || {
            let mut engine = engine;
            engine.retire(Retired::DropProbe(RetirementDropProbe(dropped_tx)));
            engine
        })
        .join()
        .expect("simulated callback returned its engine");

        assert!(
            dropped_rx.try_recv().is_err(),
            "the callback destroyed the load"
        );
        assert_eq!(engine.retired.len(), 1);
        // In production cpal returns ownership by dropping the stream on this control thread.
        engine.retired.clear();
        assert_eq!(dropped_rx.recv().unwrap(), owner);
    }

    #[test]
    fn installing_a_smaller_graph_clears_the_meters_of_the_tracks_that_went_away() {
        let (mut engine, commands, _graphs, _meters, _playhead) = engine();
        let mut two_tracks = held_note_project();
        two_tracks.add_instrument_track("Second", testkit::TONE_ID);
        commands
            .send(EngineCommand::SetGraph(Box::new(RenderGraph::build(
                &two_tracks,
                &AudioSourceBank::new(),
                &testkit::registry(),
                256,
            ))))
            .unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let mut data = [0.0f32; 512];
        engine.fill(&mut data);
        assert!(engine.meters.track_peak(0) > 0.0);

        // The second track is deleted; its meter must not keep the level for ever.
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        engine.fill(&mut data);
        assert_eq!(engine.meters.track_peak(1), 0.0);
        assert!(engine.meters.track_peak(0) > 0.0);
    }

    #[test]
    fn the_audio_callback_never_allocates() {
        let (mut engine, commands, _graphs, _meters, _playhead) = engine();
        commands.send(EngineCommand::SetGraph(graph())).unwrap();
        commands.send(EngineCommand::Play).unwrap();
        let mut data = [0.0f32; 1_024];
        // Warm up outside the watched region.
        engine.fill(&mut data);

        let allocations = testkit::count_allocations(|| {
            for _ in 0..100 {
                engine.fill(&mut data);
            }
        });
        assert_eq!(allocations, 0, "the cpal callback allocated");
    }

    #[test]
    fn a_silent_engine_still_accepts_commands() {
        let (mut device, handle) = start_silent(&AudioSettings::default());
        assert!(!handle.is_running());
        assert!(!device.is_running());
        assert_eq!(device.name(), "silent");
        assert_eq!(device.host(), None);
        assert_eq!(device.buffer_frames(), None);
        assert_eq!(handle.sample_rate(), 48_000.0);
        handle.send(EngineCommand::Play).expect("queued");
        handle.set_graph(*graph()).expect("queued");
        assert_eq!(handle.collect_garbage(), 0);
        assert_eq!(handle.playhead_frames(), 0);
        assert_eq!(device.discard_pending(), 2);
    }

    #[test]
    fn an_unavailable_host_does_not_select_the_default_backend() {
        assert!(matches!(
            audio_host(Some("nonexistent-auris-test-host")),
            Err(EngineError::HostUnavailable(_))
        ));
    }

    #[test]
    fn a_full_command_queue_is_reported_rather_than_blocking() {
        let (_device, handle) = start_silent(&AudioSettings {
            command_capacity: 1,
            ..AudioSettings::default()
        });
        // The floor is MIN_COMMAND_CAPACITY, so fill past it.
        for _ in 0..MIN_COMMAND_CAPACITY {
            handle.send(EngineCommand::Play).expect("queued");
        }
        assert!(matches!(
            handle.send(EngineCommand::Play),
            Err(EngineError::CommandQueueFull)
        ));
    }
}
