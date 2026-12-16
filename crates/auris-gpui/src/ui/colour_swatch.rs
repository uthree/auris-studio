//! Colour samples for palette choices in GPUI.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Hsla, div, prelude::*, px};

/// The colour sample at the end of a palette choice.
pub(crate) fn colour_swatch(colour: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .ml_2()
        .w(px(22.0))
        .h(px(10.0))
        .rounded(px(2.5))
        .bg(colour)
}
