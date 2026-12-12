//! Notes attached to a mixer node in either GPUI frontend.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Hsla, div, prelude::*, px};

/// What fits on the node. The comment editor also shows the remaining lines.
pub(super) fn note_text(text: &str) -> String {
    let mut lines = text.lines();
    let mut shown = lines.by_ref().take(4).collect::<Vec<_>>().join("\n");
    if lines.next().is_some() {
        shown.push('…');
    }
    shown
}

/// A note under a strip. The caller adds its platform's press and context menu.
pub(super) fn mixer_note(
    text: &str,
    zoom: f32,
    accent: Hsla,
    background: Hsla,
    foreground: Hsla,
) -> Div {
    div()
        .w_full()
        .flex()
        .gap_1()
        .p(px(3.0 * zoom))
        .rounded(px(2.5))
        .border_1()
        .border_color(accent)
        .bg(background)
        .text_color(foreground)
        .child(div().w(px(3.0)).flex_none().bg(accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .line_clamp(4)
                .child(note_text(text)),
        )
}
