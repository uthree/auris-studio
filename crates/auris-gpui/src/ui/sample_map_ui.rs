//! Shared choices and labels for the sampler map.
use auris_i18n::Key;
use auris_session::prelude::{KeyRange, VelocityRange, midi_name};
/// The velocity layers the window offers, as fractions of the full scale.
///
/// Halves and thirds are what nearly every recorded instrument comes in; anything finer is a map
/// somebody is building with a tool, and the agent's `edit_sample_map` takes any range.
pub(crate) const VELOCITY_LAYERS: [(Key, f32, f32); 6] = [
    (Key::SamplerVelocityAll, 0.0, 1.0),
    (Key::SamplerVelocitySoftHalf, 0.0, 0.5),
    (Key::SamplerVelocityHardHalf, 0.5, 1.0),
    (Key::SamplerVelocitySoftThird, 0.0, 1.0 / 3.0),
    (Key::SamplerVelocityMediumThird, 1.0 / 3.0, 2.0 / 3.0),
    (Key::SamplerVelocityHardThird, 2.0 / 3.0, 1.0),
];

/// A velocity range as the row prints it, in MIDI's 0–127 because that is how a player counts.
pub(crate) fn velocity_label(range: VelocityRange) -> String {
    let midi = |v: f32| (v * 127.0).round() as u8;
    format!("{}–{}", midi(range.low), midi(range.high))
}

/// A root as the row prints it: the key, and the tune in cents when there is any.
///
/// The cents are what the pitch detector wrote, so a sung note between two keys reads as the key
/// it was put on and how far it was pulled to get there.
pub(crate) fn root_label(root: u8, tune: f32) -> String {
    let cents = (tune * 100.0).round() as i32;
    match cents {
        0 => midi_name(i32::from(root)),
        _ => format!("{} {cents:+}¢", midi_name(i32::from(root))),
    }
}

/// A root moved by `delta` semitones, kept on the keyboard.
pub(crate) fn nudged_root(root: u8, delta: i32) -> u8 {
    (i32::from(root) + delta).clamp(0, 127) as u8
}

/// The keyboard span actually served by this recording.
pub(crate) fn plays_label(plays: Option<KeyRange>) -> String {
    plays.map_or_else(
        || "—".to_string(),
        |keys| {
            format!(
                "{}–{}",
                midi_name(i32::from(keys.low)),
                midi_name(i32::from(keys.high))
            )
        },
    )
}
