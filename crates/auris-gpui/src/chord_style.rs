//! Chord lane colours shared across the two GPUI versions.

pub(super) fn index(degree: u8) -> usize {
    (degree.clamp(1, 7) - 1) as usize
}

/// Blend one RGB channel in the caller's native scale.
pub(super) fn tint(surface: f32, color: f32, held: bool) -> f32 {
    let amount = if held { 0.42 } else { 0.22 };
    surface + (color - surface) * amount
}
