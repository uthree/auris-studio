//! Shared contrast calculation for desktop and mobile canvas labels.

/// WCAG relative luminance of normalised sRGB components.
pub(crate) fn luminance(r: f32, g: f32, b: f32) -> f32 {
    let linear = |value: f32| {
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
