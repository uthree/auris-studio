//! Recording labels and input choices shared by both GPUI frontends.

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{AudioDeviceInfo, AudioPreferences};
use auris_session::prelude::{InputChannels, RecordingReport, RecordingStatus, Seconds};
use auris_session::prelude::{MeterBank, Session, TrackId, input_level_of};
use auris_session::session::MonitorStatus;
use std::time::Duration;

/// A peak meter's reading after `elapsed`, given the loudest sample heard in that time.
///
/// A rise is instant and a fall is not. `Session::input_peak` hands over the peak of one tick and
/// then forgets it, so a bar drawn straight from it would drop to nothing in any tick that caught
/// no audio block — a held note flickering at thirty hertz. Falling at the rate the engine's own
/// meters fall is what makes the input read like the meters beside it rather than like a
/// different instrument.
pub(crate) fn fallen_peak(held: f32, peak: f32, elapsed: Duration) -> f32 {
    let db = MeterBank::FALL_DB_PER_SECOND * elapsed.as_secs_f32();
    peak.max(held * 10f32.powf(-db / 20.0))
}

/// One reader for the reset-on-read device peak and each independent channel peak.
#[derive(Default)]
pub(crate) struct InputMeters {
    /// Device-wide falling peak.
    pub(crate) level: f32,
    /// Full scale has been reached since the last manual reset.
    pub(crate) clipped: bool,
    peaks: Vec<f32>,
    levels: Vec<f32>,
    clips: Vec<bool>,
}

impl InputMeters {
    /// Poll once on the UI thread, even when recording and monitoring together.
    pub(crate) fn sample(&mut self, session: &Session, elapsed: Duration) {
        let peak = session.input_peak();
        session.take_input_peaks(&mut self.peaks);
        self.update(peak, elapsed);
    }

    fn update(&mut self, peak: f32, elapsed: Duration) {
        self.clipped |= peak >= 1.;
        self.level = fallen_peak(self.level, peak, elapsed);
        self.levels.resize(self.peaks.len(), 0.);
        self.clips.resize(self.peaks.len(), false);
        for (channel, &value) in self.peaks.iter().enumerate() {
            self.clips[channel] |= value >= 1.;
            self.levels[channel] = fallen_peak(self.levels[channel], value, elapsed);
        }
    }

    /// An implicit record target has no dedicated input meter.
    pub(crate) fn for_track(&self, session: &Session, track: TrackId) -> Option<(f32, bool)> {
        if !session.input_is_open() {
            return None;
        }
        Some(self.reading(session.track_arm(track)?))
    }

    fn reading(&self, input: InputChannels) -> (f32, bool) {
        let clipped = self
            .clips
            .iter()
            .skip(input.first)
            .take(input.count)
            .any(|&clip| clip);
        (input_level_of(&self.levels, input), clipped)
    }

    /// Clear latches without disturbing the falling readings.
    pub(crate) fn clear_clipping(&mut self) {
        self.clipped = false;
        self.clips.fill(false);
    }
}

#[test]
fn armed_meters_isolate_channels_and_hold_clips_until_cleared() {
    let mut meters = InputMeters::default();
    let tick = Duration::from_millis(33);
    meters.peaks = vec![0.25, 0.5, 1., 0.];
    meters.update(1., tick);
    assert_eq!(meters.reading(InputChannels::mono(0)), (0.25, false));
    assert_eq!(meters.reading(InputChannels::stereo(0)), (0.5, false));
    assert_eq!(meters.reading(InputChannels::stereo(2)), (1., true));
    meters.peaks.fill(0.);
    meters.update(0., tick);
    let (level, clipped) = meters.reading(InputChannels::mono(2));
    assert!(clipped && meters.clipped && level > 0. && level < 1.);
    meters.clear_clipping();
    assert_eq!(meters.reading(InputChannels::mono(2)), (level, false));
    assert!(!meters.clipped);
    meters.peaks.truncate(2);
    meters.update(0., tick);
    assert_eq!(meters.reading(InputChannels::stereo(2)), (0., false));
}

/// Distinguish a deferred stream from an output that could not be opened.
pub(crate) fn output_line(
    status: &auris_session::AudioStatus,
    suspended: bool,
    language: Language,
) -> String {
    if status.running {
        messages::audio_status(
            language,
            &status.device,
            status.sample_rate,
            status.channels,
        )
    } else if suspended {
        Key::AudioWaitsForPlay.get(language).to_string()
    } else {
        Key::NoAudioOutput.get(language).to_string()
    }
}

#[test]
fn output_line_uses_the_open_stream_and_distinguishes_idle_from_missing() {
    let mut status = auris_session::AudioStatus {
        host: None,
        buffer_frames: None,
        device: "USB".into(),
        running: false,
        sample_rate: 44100.0,
        channels: 2,
        gpu: None,
    };
    for lang in [Language::Japanese, Language::English] {
        status.running = false;
        assert_eq!(
            output_line(&status, true, lang),
            Key::AudioWaitsForPlay.get(lang)
        );
        assert_eq!(
            output_line(&status, false, lang),
            Key::NoAudioOutput.get(lang)
        );
        status.running = true;
        assert_eq!(
            output_line(&status, false, lang),
            messages::audio_status(lang, "USB", 44100.0, 2)
        );
    }
}

/// Requested buffer sizes and the time each represents at the current rate.
pub(crate) fn buffer_choices(
    current: u32,
    live: Option<&auris_session::AudioStatus>,
    lang: Language,
) -> Vec<(u32, String)> {
    let mut sizes = auris_session::AudioPreferences::BLOCK_CHOICES.to_vec();
    if !sizes.contains(&current) {
        sizes.push(current);
    }
    let rate = live.map_or(48_000.0, |status| status.sample_rate).max(1.0);
    sizes
        .into_iter()
        .map(|frames| {
            (
                frames,
                messages::buffer_choice(lang, frames, f64::from(frames) / rate * 1000.0),
            )
        })
        .collect()
}

/// Only report a buffer size actually observed on the device.
pub(crate) fn actual_buffer_note(
    live: Option<&auris_session::AudioStatus>,
    lang: Language,
) -> String {
    live.and_then(|status| {
        let frames = status.buffer_frames?;
        Some(messages::actual_buffer(
            lang,
            status.host.as_deref().unwrap_or(""),
            frames,
            f64::from(frames) / status.sample_rate.max(1.0) * 1000.0,
        ))
    })
    .unwrap_or_else(|| auris_i18n::Key::ActualBufferUnknown.get(lang).to_owned())
}

#[test]
fn buffer_labels_keep_custom_requests_separate_from_device_reports() {
    for lang in [Language::Japanese, Language::English] {
        let choices = buffer_choices(480, None, lang);
        assert_eq!(
            choices.last(),
            Some(&(480, messages::buffer_choice(lang, 480, 10.0)))
        );
        assert_eq!(
            buffer_choices(512, None, lang).len(),
            auris_session::AudioPreferences::BLOCK_CHOICES.len()
        );
        assert_eq!(
            actual_buffer_note(None, lang),
            auris_i18n::Key::ActualBufferUnknown.get(lang)
        );
    }
}

/// Describes which device and tracks are going through software monitoring.
pub(super) fn monitoring_summary(status: Option<&MonitorStatus>, language: Language) -> String {
    match status {
        Some(status) => match status.tracks.len() {
            1 => messages::monitoring_on(language, &status.device),
            count => messages::monitoring_tracks(language, count, &status.device),
        },
        None => auris_i18n::Key::MonitoringOff.get(language).to_owned(),
    }
}

/// Describes the finished take, including any gaps or an empty punch.
pub(super) fn recording_summary(report: &RecordingReport, language: Language) -> String {
    let duration = Seconds(report.seconds()).format_clock();
    match (report.clips(), report.dropped_frames) {
        (0, _) if report.outside_punch() => messages::recorded_outside_punch(language),
        (0, _) => messages::recorded_nothing(language),
        (1, 0) => messages::recorded_take(language, &duration),
        (1, dropped) => messages::recorded_with_gaps(language, &duration, dropped),
        (tracks, 0) => messages::recorded_takes(language, tracks, &duration),
        (tracks, dropped) => {
            messages::recorded_takes_with_gaps(language, tracks, &duration, dropped)
        }
    }
}

/// Formats the input numbers as printed on the interface.
pub(super) fn input_label(input: InputChannels) -> String {
    match input.count {
        1 => format!("{}", input.first + 1),
        _ => format!("{}-{}", input.first + 1, input.end()),
    }
}

/// Lists every individual input and each adjacent stereo pair starting on an odd channel.
pub(super) fn input_choices(
    channels: usize,
) -> (
    impl Iterator<Item = InputChannels>,
    impl Iterator<Item = InputChannels>,
) {
    (
        (0..channels).map(InputChannels::mono),
        (0..channels.saturating_sub(1))
            .step_by(2)
            .map(InputChannels::stereo),
    )
}

/// Display only the correction for the current device and buffer combination.
pub(crate) fn input_latency_note(
    audio: &auris_session::AudioPreferences,
    measuring: bool,
    language: Language,
) -> String {
    if measuring {
        return Key::MeasuringInputLatency.get(language).to_owned();
    }
    audio.input_calibration().map_or_else(
        || Key::InputLatencyUncalibrated.get(language).to_owned(),
        |found| messages::input_latency_measured(language, found.offset_ms, found.spread_ms),
    )
}

#[test]
fn input_latency_follows_the_device_and_measurement_state() {
    let mut audio = auris_session::AudioPreferences::default();
    audio.set_input_calibration(auris_session::InputCalibration {
        host: audio.host.clone(),
        input: audio.input_device.clone(),
        output: audio.device.clone(),
        block_frames: audio.block_frames,
        offset_ms: 17.0,
        spread_ms: 1.0,
    });
    let lang = Language::Japanese;
    assert_eq!(
        input_latency_note(&audio, false, lang),
        messages::input_latency_measured(lang, 17.0, 1.0)
    );
    assert_eq!(
        input_latency_note(&audio, true, lang),
        Key::MeasuringInputLatency.get(lang)
    );
    audio.input_device = Some("another microphone".into());
    assert_eq!(
        input_latency_note(&audio, false, lang),
        Key::InputLatencyUncalibrated.get(lang)
    );
}

/// What is going wrong with a take while it runs.
///
/// The session has counted both of these since recording was written and neither has ever been
/// on screen until the take was over. That is the wrong moment for both: a device that has
/// disappeared means the rest of the take is silence, and a disk that cannot keep up will keep
/// not keeping up. Told while it is happening, either one can be answered by stopping and
/// starting again; told afterwards, they are only an explanation.
///
/// A free function because the ordering is the decision. A lost device outranks a dropped frame
/// even when both are true — the frames stopped arriving *because* the device went, and reporting
/// the count would send somebody to look at their disk.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TakeTrouble {
    /// The take is going in cleanly.
    None,
    /// Frames the disk could not keep up with, so far.
    Dropping(u64),
    /// The device disappeared out from under the take.
    Lost,
}

/// What [`TakeTrouble`] the running take is in.
fn take_trouble(status: &RecordingStatus) -> TakeTrouble {
    match (status.running, status.dropped_frames) {
        (false, _) => TakeTrouble::Lost,
        (true, 0) => TakeTrouble::None,
        (true, dropped) => TakeTrouble::Dropping(dropped),
    }
}

/// Shows remaining beats during count-in, then elapsed time and any input trouble.
pub(super) fn take_display(
    status: Option<&RecordingStatus>,
    beats: u32,
    language: Language,
) -> Option<(String, Option<String>)> {
    if beats > 0 {
        return Some((beats.to_string(), None));
    }
    let status = status?;
    let trouble = match take_trouble(status) {
        TakeTrouble::None => None,
        TakeTrouble::Dropping(frames) => Some(messages::take_dropping(language, frames)),
        TakeTrouble::Lost => Some(auris_i18n::Key::TakeDeviceLost.get(language).to_owned()),
    };
    Some((Seconds(status.seconds).format_clock(), trouble))
}

/// Keep the explicit rate only when staying on the same output.
pub(crate) fn output_device_preferences(
    current: &AudioPreferences,
    device: Option<String>,
) -> AudioPreferences {
    AudioPreferences {
        // The old rate may not exist on a new device. Re-selecting the current device must keep
        // it, though, so an inert click cannot restart the audio stream at a different rate.
        sample_rate: (current.device == device)
            .then_some(current.sample_rate)
            .flatten(),
        device,
        ..current.clone()
    }
}

/// One line describing what a device can do.
fn describe(device: &AudioDeviceInfo, language: Language) -> String {
    let rates = match (device.sample_rates.first(), device.sample_rates.last()) {
        (Some(low), Some(high)) if low != high => {
            messages::rate_range(language, *low as f64 / 1000.0, *high as f64 / 1000.0)
        }
        (Some(rate), _) => messages::rate_single(language, *rate as f64 / 1000.0),
        _ => Key::RateUnknown.get(language).to_string(),
    };
    let detail = messages::device_detail(language, device.max_channels, &rates);
    if device.is_default {
        format!("{detail} · {}", Key::DeviceIsDefault.get(language))
    } else {
        detail
    }
}

/// Sample rates advertised by the chosen device, or a sensible list when unknown.
fn rate_choices(audio: &AudioPreferences, devices: &[AudioDeviceInfo]) -> Vec<u32> {
    let chosen = devices
        .iter()
        .find(|device| match audio.device.as_deref() {
            Some(name) => device.name == name,
            None => device.is_default,
        })
        .filter(|device| !device.sample_rates.is_empty());
    match chosen {
        Some(device) => device.sample_rates.clone(),
        None => AudioPreferences::RATE_CHOICES.to_vec(),
    }
}

/// Device choices include the selected device even after disconnection.
pub(crate) fn device_choices(
    current: Option<&str>,
    devices: &[AudioDeviceInfo],
    asio: bool,
    lang: Language,
) -> Vec<(Option<String>, String, String)> {
    let mut choices = vec![(
        None,
        (if asio {
            Key::FirstAsioDevice
        } else {
            Key::SystemDefaultDevice
        })
        .get(lang)
        .to_owned(),
        (if asio {
            Key::FirstAsioDeviceDetail
        } else {
            Key::SystemDefaultDeviceDetail
        })
        .get(lang)
        .to_owned(),
    )];
    choices.extend(devices.iter().map(|device| {
        (
            Some(device.name.clone()),
            device.name.clone(),
            describe(device, lang),
        )
    }));
    if let Some(name) = current
        && !devices.iter().any(|device| device.name == name)
    {
        choices.push((
            Some(name.to_owned()),
            name.to_owned(),
            Key::SettingUnavailable.get(lang).to_owned(),
        ));
    }
    choices
}

/// Offer the active device's rates, including a saved rate it no longer reports.
pub(crate) fn sample_rate_choices(
    audio: &AudioPreferences,
    devices: &[AudioDeviceInfo],
    lang: Language,
) -> Vec<(Option<u32>, String, String)> {
    let rates = rate_choices(audio, devices);
    let mut rate_choices = vec![(
        None,
        Key::DeviceDefaultRate.get(lang).to_owned(),
        String::new(),
    )];
    rate_choices.extend(rates.iter().map(|rate| {
        (
            Some(*rate),
            messages::rate_single(lang, f64::from(*rate) / 1000.0),
            String::new(),
        )
    }));
    if let Some(rate) = audio.sample_rate
        && !rates.contains(&rate)
    {
        rate_choices.push((
            Some(rate),
            messages::rate_single(lang, f64::from(rate) / 1000.0),
            Key::SettingUnavailable.get(lang).to_owned(),
        ));
    }
    rate_choices
}

#[test]
fn missing_devices_and_rates_remain_visible_until_the_user_switches() {
    let devices = [AudioDeviceInfo {
        name: "USB".into(),
        is_default: true,
        sample_rates: vec![44100, 48000],
        max_channels: 2,
    }];
    let lang = Language::Japanese;
    let mut audio = AudioPreferences::default();
    assert_eq!(rate_choices(&audio, &devices), vec![44100, 48000]);
    audio.sample_rate = Some(96000);
    let rates = sample_rate_choices(&audio, &devices, lang);
    assert_eq!(rates.len(), 4);
    assert_eq!(rates[3].0, Some(96000));
    assert_eq!(rates[3].2, Key::SettingUnavailable.get(lang));
    let choices = device_choices(Some("Disconnected"), &devices, false, lang);
    assert_eq!(choices[0].0, None);
    assert_eq!(choices[1].0.as_deref(), Some("USB"));
    assert_eq!(choices[2].2, Key::SettingUnavailable.get(lang));
    audio.device = Some("Disconnected".into());
    assert_eq!(
        rate_choices(&audio, &devices),
        AudioPreferences::RATE_CHOICES
    );
}

#[cfg(test)]
mod take_tests {
    use super::*;
    use auris_session::prelude::Ticks;

    #[test]
    fn count_in_precedes_the_clock_and_device_loss_precedes_drops() {
        let lang = Language::Japanese;
        assert_eq!(take_display(None, 0, lang), None);
        assert_eq!(take_display(None, 3, lang), Some(("3".into(), None)));
        let mut status = running_take();
        status.dropped_frames = 12;
        assert_eq!(
            take_display(Some(&status), 0, lang),
            Some((
                Seconds(12.5).format_clock(),
                Some(messages::take_dropping(lang, 12))
            ))
        );
        status.running = false;
        assert_eq!(
            take_display(Some(&status), 0, lang).unwrap().1.as_deref(),
            Some(auris_i18n::Key::TakeDeviceLost.get(lang))
        );
    }

    fn running_take() -> RecordingStatus {
        RecordingStatus {
            device: "Scarlett 2i2".to_string(),
            seconds: 12.5,
            start: Some(Ticks::ZERO),
            dropped_frames: 0,
            running: true,
        }
    }

    #[test]
    fn a_clean_take_reports_nothing_wrong_with_it() {
        assert_eq!(take_trouble(&running_take()), TakeTrouble::None);
    }

    #[test]
    fn a_take_losing_frames_says_so_while_it_is_still_losing_them() {
        let status = RecordingStatus {
            dropped_frames: 1_920,
            ..running_take()
        };
        assert_eq!(take_trouble(&status), TakeTrouble::Dropping(1_920));
    }

    #[test]
    fn a_device_that_has_gone_outranks_the_frames_it_stopped_delivering() {
        // Both are true and only one is the cause. Reporting the count would send somebody to
        // look at a disk that is keeping up perfectly well with the nothing it is being given.
        let status = RecordingStatus {
            dropped_frames: 44_100,
            running: false,
            ..running_take()
        };
        assert_eq!(take_trouble(&status), TakeTrouble::Lost);
    }
}
