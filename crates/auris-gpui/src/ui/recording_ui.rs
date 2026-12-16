//! Recording labels and input choices shared by both GPUI frontends.

use auris_i18n::{Language, messages};
use auris_session::prelude::{InputChannels, RecordingReport, Seconds};
use auris_session::session::MonitorStatus;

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
    use auris_i18n::Key;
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
    use auris_i18n::Key;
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
