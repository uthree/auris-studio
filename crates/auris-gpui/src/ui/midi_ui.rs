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
