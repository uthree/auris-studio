//! MIDI settings labels and port rows for both GPUI frontends.

use auris_i18n::Key;
use auris_session::{NoteRecordMode, VelocityCurve};

/// Keyboards switched off stay listed while unplugged so the choice can be reversed.
pub(crate) fn input_rows(available: &[String], ignored: &[String]) -> Vec<String> {
    let mut rows = available.to_vec();
    for name in ignored {
        if !rows.contains(name) {
            rows.push(name.clone());
        }
    }
    rows
}

/// The status label for an input in the picker.
pub(crate) fn input_status(ignored: bool, connected: bool) -> Key {
    match (ignored, connected) {
        (true, _) => Key::MidiInputIgnored,
        (false, true) => Key::MidiInputConnected,
        (false, false) => Key::MidiInputAbsent,
    }
}

/// The label of a supported quantise division, in notes per whole note.
pub(crate) fn division_label(division: u32) -> Option<&'static str> {
    Some(match division {
        4 => "1/4",
        8 => "1/8",
        12 => "1/8T",
        16 => "1/16",
        24 => "1/16T",
        32 => "1/32",
        _ => return None,
    })
}

/// The label of a MIDI velocity curve.
pub(crate) fn velocity_label(curve: VelocityCurve) -> Key {
    match curve {
        VelocityCurve::Linear => Key::VelocityLinear,
        VelocityCurve::Soft => Key::VelocitySoft,
        VelocityCurve::Hard => Key::VelocityHard,
        VelocityCurve::Fixed => Key::VelocityFixed,
    }
}

/// The available ways to keep the passes of a note take.
pub(crate) const RECORD_MODES: [(NoteRecordMode, Key); 3] = [
    (NoteRecordMode::Takes, Key::RecordModeTakes),
    (NoteRecordMode::Merge, Key::RecordModeMerge),
    (NoteRecordMode::Replace, Key::RecordModeReplace),
];

/// Report the current tap-along or its measured correction on either frontend.
pub(crate) fn latency_note(
    audio: &auris_session::AudioPreferences,
    tapping: bool,
    lang: auris_i18n::Language,
) -> String {
    if tapping {
        return Key::MidiTappingAlong.get(lang).to_owned();
    }
    audio.midi_calibration.map_or_else(
        || Key::MidiLatencyUncalibrated.get(lang).to_owned(),
        |found| {
            auris_i18n::messages::typing_latency_measured(lang, found.offset_ms, found.spread_ms)
        },
    )
}

#[test]
fn midi_latency_note_shows_the_active_run_before_the_previous_result() {
    let mut audio = auris_session::AudioPreferences::default();
    for lang in [
        auris_i18n::Language::English,
        auris_i18n::Language::Japanese,
    ] {
        assert_eq!(
            latency_note(&audio, false, lang),
            Key::MidiLatencyUncalibrated.get(lang)
        );
        audio.midi_calibration = Some(auris_session::TypingCalibration {
            offset_ms: -12.0,
            spread_ms: 3.0,
        });
        assert_eq!(
            latency_note(&audio, true, lang),
            Key::MidiTappingAlong.get(lang)
        );
        assert_eq!(
            latency_note(&audio, false, lang),
            auris_i18n::messages::typing_latency_measured(lang, -12.0, 3.0)
        );
        audio.midi_calibration = None;
    }
}

/// Report the musical typing tap-along or its measured correction on either frontend.
pub(crate) fn typing_latency_note(
    audio: &auris_session::AudioPreferences,
    tapping: bool,
    lang: auris_i18n::Language,
) -> String {
    if tapping {
        return Key::TappingAlong.get(lang).to_owned();
    }
    audio.typing_calibration.map_or_else(
        || Key::TypingLatencyUncalibrated.get(lang).to_owned(),
        |found| {
            auris_i18n::messages::typing_latency_measured(lang, found.offset_ms, found.spread_ms)
        },
    )
}

#[test]
fn typing_latency_note_shows_the_active_run_before_the_previous_result() {
    let mut audio = auris_session::AudioPreferences::default();
    for lang in [
        auris_i18n::Language::English,
        auris_i18n::Language::Japanese,
    ] {
        assert_eq!(
            typing_latency_note(&audio, false, lang),
            Key::TypingLatencyUncalibrated.get(lang)
        );
        audio.typing_calibration = Some(auris_session::TypingCalibration {
            offset_ms: -12.0,
            spread_ms: 3.0,
        });
        assert_eq!(
            typing_latency_note(&audio, true, lang),
            Key::TappingAlong.get(lang)
        );
        assert_eq!(
            typing_latency_note(&audio, false, lang),
            auris_i18n::messages::typing_latency_measured(lang, -12.0, 3.0)
        );
        audio.typing_calibration = None;
    }
}
