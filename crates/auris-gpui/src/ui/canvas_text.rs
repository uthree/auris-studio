//! Single-line canvas labels shared by desktop and mobile GPUI.
#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{App, Hsla, Pixels, Point, Window, px};

/// How tall a line of text is, as a multiple of its font size.
///
/// Public because a caller placing a label against the *bottom* of something has to know how far
/// the text will reach down from the origin it passes in. Guessing that is how a number ends up
/// half off the edge of a lane.
pub const LINE_HEIGHT: f32 = 1.35;

/// Flattens line separators for single-line controls without changing document text.
pub(crate) fn single_line_text(text: gpui::SharedString) -> gpui::SharedString {
    if text.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        text.replace("\r\n", " ")
            .replace(['\r', '\n', '\u{2028}', '\u{2029}'], " ")
            .into()
    } else {
        text
    }
}

/// Paints a single line of text at `origin`, returning its width.
///
/// The caller gets the width back so labels can be laid out left to right without a second
/// shaping pass.
pub fn label(
    window: &mut Window,
    cx: &mut App,
    origin: Point<Pixels>,
    text: impl Into<gpui::SharedString>,
    font_size: Pixels,
    color: Hsla,
) -> Pixels {
    let text = single_line_text(text.into());
    if text.is_empty() {
        return px(0.0);
    }
    let mut run = window.text_style().to_run(text.len());
    run.color = color;
    let line = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let width = line.width;
    // Ignore paint failures: a missing glyph must not take down the frame.
    #[cfg(target_os = "android")]
    let _ = line.paint(
        origin,
        font_size * LINE_HEIGHT,
        gpui::TextAlign::Left,
        None,
        window,
        cx,
    );
    #[cfg(not(target_os = "android"))]
    let _ = line.paint(origin, font_size * LINE_HEIGHT, window, cx);
    width
}

/// How wide a line of text would be, without painting it.
///
/// What a badge needs: the pill behind the text has to be sized before either is drawn, and a
/// width guessed from the character count is a pill that fits the digits in one language and clips
/// them in the next.
pub fn measure_label(
    window: &Window,
    text: impl Into<gpui::SharedString>,
    font_size: Pixels,
) -> Pixels {
    let text = single_line_text(text.into());
    if text.is_empty() {
        return px(0.0);
    }
    let run = window.text_style().to_run(text.len());
    window
        .text_system()
        .shape_line(text, font_size, &[run], None)
        .width
}
