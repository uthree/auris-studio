//! Layer controls, units and labels shared by both GPUI inspectors.
use super::param_widget::SliderFill;
use auris_i18n::Key;
use auris_session::prelude::*;

pub(crate) const VOICES: [LayerVoice; 3] = [LayerVoice::All, LayerVoice::Top, LayerVoice::Bottom];

/// Widest transpose the slider reaches, in semitones either way.
pub const TRANSPOSE_RANGE: i32 = 24;

/// Grid the timing slider lands on, in ticks: a sixty-fourth note.
pub(crate) const OFFSET_STEP: i64 = TICKS_PER_QUARTER / 16;

/// One slider of the layer section.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LayerDial {
    /// Lowest source pitch kept.
    Lowest,
    /// Highest source pitch kept.
    Highest,
    /// Semitones moved.
    Transpose,
    /// Velocity multiplier.
    Velocity,
    /// Length multiplier.
    Length,
    /// Ticks early or late.
    Offset,
}

/// The sliders in the order the shape applies them.
pub const LAYER_DIALS: &[LayerDial] = &[
    LayerDial::Lowest,
    LayerDial::Highest,
    LayerDial::Transpose,
    LayerDial::Velocity,
    LayerDial::Length,
    LayerDial::Offset,
];

impl LayerDial {
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Lowest => Key::LayerLowest,
            Self::Highest => Key::LayerHighest,
            Self::Transpose => Key::LayerTranspose,
            Self::Velocity => Key::LayerVelocity,
            Self::Length => Key::LayerLength,
            Self::Offset => Key::LayerOffset,
        }
    }

    pub(crate) fn element_key(self) -> usize {
        self as usize
    }

    pub(crate) fn fill(self) -> SliderFill {
        match self {
            Self::Transpose | Self::Offset => SliderFill::FromCentre,
            _ => SliderFill::FromStart,
        }
    }
}

/// Where the slider for `dial` sits for `shape`, from 0 to 1.
pub fn layer_fraction(shape: &LayerShape, dial: LayerDial) -> f32 {
    let fraction = match dial {
        LayerDial::Lowest => f32::from(shape.lowest) / 127.0,
        LayerDial::Highest => f32::from(shape.highest) / 127.0,
        LayerDial::Transpose => {
            (shape.transpose.clamp(-TRANSPOSE_RANGE, TRANSPOSE_RANGE) + TRANSPOSE_RANGE) as f32
                / (2 * TRANSPOSE_RANGE) as f32
        }
        LayerDial::Velocity => shape.velocity / 2.0,
        // A doubling is the same distance at every length, so the slider is logarithmic: a
        // quarter of the length at the left, four times it at the right, as written in the middle.
        LayerDial::Length => (shape.length.max(0.25).log2() + 2.0) / 4.0,
        LayerDial::Offset => {
            let range = MAX_LAYER_OFFSET.raw();
            (shape.offset.raw() + range) as f32 / (2 * range) as f32
        }
    };
    fraction.clamp(0.0, 1.0)
}

/// `shape` with the field `dial` drives moved to `fraction` of its slider.
///
/// The two ends of the key range push each other rather than crossing, so dragging the lowest
/// note past the highest carries the highest along — a range is never left empty by accident.
pub fn with_layer_dial(shape: &LayerShape, dial: LayerDial, fraction: f32) -> LayerShape {
    let fraction = fraction.clamp(0.0, 1.0);
    let mut next = shape.clone();
    match dial {
        LayerDial::Lowest => {
            next.lowest = (fraction * 127.0).round() as u8;
            next.highest = next.highest.max(next.lowest);
        }
        LayerDial::Highest => {
            next.highest = (fraction * 127.0).round() as u8;
            next.lowest = next.lowest.min(next.highest);
        }
        LayerDial::Transpose => {
            next.transpose =
                (fraction * (2 * TRANSPOSE_RANGE) as f32).round() as i32 - TRANSPOSE_RANGE;
        }
        // Whole percents, so a value the slider shows is the value stored.
        LayerDial::Velocity => next.velocity = (fraction * 200.0).round() / 100.0,
        LayerDial::Length => {
            let length = 2f32.powf(fraction * 4.0 - 2.0);
            next.length = (length * 100.0).round() / 100.0;
        }
        LayerDial::Offset => {
            let range = MAX_LAYER_OFFSET.raw();
            let ticks = (fraction as f64 * (2 * range) as f64).round() as i64 - range;
            next.offset = Ticks((ticks as f64 / OFFSET_STEP as f64).round() as i64 * OFFSET_STEP);
        }
    }
    next
}

/// What the slider for `dial` reads.
pub fn layer_text(shape: &LayerShape, dial: LayerDial) -> String {
    match dial {
        LayerDial::Lowest => format!("{} ({})", midi_name(i32::from(shape.lowest)), shape.lowest),
        LayerDial::Highest => format!(
            "{} ({})",
            midi_name(i32::from(shape.highest)),
            shape.highest
        ),
        LayerDial::Transpose => signed(shape.transpose),
        LayerDial::Velocity => format!("{:.0}%", shape.velocity * 100.0),
        LayerDial::Length => format!("{:.0}%", shape.length * 100.0),
        // In quarter notes, which is what the grid it snaps to is counted in.
        LayerDial::Offset => {
            let beats = shape.offset.raw() as f64 / TICKS_PER_QUARTER as f64;
            if shape.offset == Ticks::ZERO {
                "0♩".to_string()
            } else {
                let digits = format!("{beats:+.3}");
                format!("{}♩", digits.trim_end_matches('0').trim_end_matches('.'))
            }
        }
    }
}

pub(crate) fn signed(value: i32) -> String {
    match value {
        0 => "0".to_string(),
        v => format!("{v:+}"),
    }
}

pub(crate) fn voice_key(voice: LayerVoice) -> Key {
    match voice {
        LayerVoice::All => Key::LayerVoiceAll,
        LayerVoice::Top => Key::LayerVoiceTop,
        LayerVoice::Bottom => Key::LayerVoiceBottom,
    }
}
