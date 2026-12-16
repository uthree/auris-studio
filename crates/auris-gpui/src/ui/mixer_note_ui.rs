//! Notes attached to a mixer node in either GPUI frontend.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Hsla, div, prelude::*, px};

use auris_session::prelude::{CommentHost, CommentId};

/// Comment IDs are local to their host. Keep controls distinct across tracks and clips.
pub(crate) fn tag_selector(host: CommentHost, id: CommentId) -> String {
    match host {
        CommentHost::Track(track) => format!("comment-track-{}-{}", track.0, id.0),
        CommentHost::Clip(clip) => format!("comment-clip-{}-{}", clip.0, id.0),
        CommentHost::Mixer(node) => format!("comment-mixer-{}-{}", node.key(), id.0),
    }
}

/// How many characters of the first line a tag shows.
pub(crate) const TAG_CHARS: usize = 28;

/// What a tag says: the first line, cut where it would run long.
pub(crate) fn tag_text(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut shown: String = line.chars().take(TAG_CHARS).collect();
    if shown.len() < text.len() {
        shown.push('…');
    }
    shown
}

/// The left stripe marks the exact position even when the label is clipped.
pub(crate) fn pin_tag(text: &str, accent: Hsla, background: Hsla, foreground: Hsla) -> Div {
    div()
        .absolute()
        .flex()
        .items_center()
        .gap_1()
        .pr_1()
        .overflow_hidden()
        .whitespace_nowrap()
        .border_1()
        .border_color(accent)
        .bg(background)
        .text_xs()
        .text_color(foreground)
        .child(div().w(px(3.)).flex_none().h_full().bg(accent))
        .child(tag_text(text))
}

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
