//! Plugin-control classification and slider presentation shared across GPUI backends.

use auris_session::prelude::{ParamDescriptor, ParamUnit};

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Hsla, Pixels, SharedString, div, prelude::*, px, relative};

/// Which control shape suits a parameter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParamControl {
    /// A drag-to-edit bar; the common case.
    Slider,
    /// An on/off button.
    Toggle,
    /// A selection field naming the position in force, which opens a menu of the rest.
    Choice,
}

/// Chooses the control shape for a parameter.
pub fn control_for(descriptor: &ParamDescriptor) -> ParamControl {
    match descriptor.unit {
        ParamUnit::Toggle => ParamControl::Toggle,
        ParamUnit::Choice => ParamControl::Choice,
        _ => ParamControl::Slider,
    }
}

/// Where a slider's fill grows from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SliderFill {
    /// Fill grows from the left edge, for a value with a natural floor such as a level.
    FromStart,
    /// Fill grows outward from the centre, for a value centred on zero such as pan or detune.
    ///
    /// A left-anchored bar shows a centred pan as half full, which reads as "half of
    /// something" rather than "no offset"; growing from the middle shows nothing at all,
    /// which is what centred means.
    FromCentre,
}

/// Which way a parameter's bar should fill.
///
/// A range *symmetric* about zero is an offset from a neutral centre — pan, detune, an EQ
/// band's gain — so its bar grows outward from the middle. Merely straddling zero is not
/// enough: a fader runs -60 to +6 dB and is still a fader, and drawing it from the middle
/// would put unity gain two thirds along a bar that reads as half empty.
pub fn slider_fill_for(descriptor: &ParamDescriptor) -> SliderFill {
    let span = descriptor.max - descriptor.min;
    let symmetric = (descriptor.min + descriptor.max).abs() <= span * 0.2;
    if descriptor.min < 0.0 && descriptor.max > 0.0 && symmetric {
        SliderFill::FromCentre
    } else {
        SliderFill::FromStart
    }
}

/// Supplies theme colors for the slider face.
pub(super) struct SliderLook {
    pub(super) radius: Pixels,
    pub(super) background: Hsla,
    pub(super) border: Hsla,
    pub(super) edge: Hsla,
    pub(super) accent: Hsla,
    pub(super) ink: Hsla,
}

/// Draws the filled range, thumb marks and readout inside a labelled slider.
pub(super) fn slider_face(
    fraction: f32,
    origin: SliderFill,
    value_text: SharedString,
    look: SliderLook,
) -> Div {
    let fraction = fraction.clamp(0.0, 1.0);
    let (fill_start, fill_width) = match origin {
        SliderFill::FromStart => (0.0, fraction),
        SliderFill::FromCentre => (fraction.min(0.5), (fraction - 0.5).abs()),
    };

    div()
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h_full()
        .rounded(look.radius)
        .overflow_hidden()
        .bg(look.background)
        .border_1()
        .border_color(look.border)
        .hover(|this| this.border_color(look.edge))
        .child(
            div()
                .absolute()
                .left(relative(fill_start))
                .top_0()
                .bottom_0()
                .w(relative(fill_width))
                .bg(Hsla {
                    a: 0.28,
                    ..look.accent
                }),
        )
        // A hairline at the centre, so "how far from zero" is readable at a glance.
        .when(origin == SliderFill::FromCentre, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(0.5))
                    .w(px(1.0))
                    .bg(look.edge),
            )
        })
        // Two ticks rather than a full-height line: the value sits in the middle of
        // this bar, and a line through it turned "-6.0 dB" into "-6.0|dB". Marking
        // only the top and bottom edges reads just as precisely and never crosses text.
        .when(fraction > 0.004, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .h(px(5.0))
                    .left(relative(fraction))
                    .w(px(2.0))
                    .bg(look.accent),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .h(px(5.0))
                    .left(relative(fraction))
                    .w(px(2.0))
                    .bg(look.accent),
            )
        })
        .child(
            div()
                .relative()
                .flex()
                .justify_end()
                .w_full()
                .px_1p5()
                .text_xs()
                .text_color(look.ink)
                .child(value_text),
        )
}
