//! Text layout for compact selection fields shared across GPUI backends.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Pixels, SharedString, Window, canvas, div, point, prelude::*, px};

/// A single-line picker value, ellipsized at its final layout width without measuring the row.
pub(crate) fn bounded_picker_label(value: impl Into<SharedString>) -> Div {
    bounded_row_label(value, false)
}

/// Optionally fit text to the final row height, e.g. a resizable piano keyboard.
pub(crate) fn bounded_row_label(value: impl Into<SharedString>, fit_height: bool) -> Div {
    let value = value.into();
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .relative()
        .overflow_hidden()
        .child(
            canvas(
                move |bounds, window, _| {
                    if fit_height {
                        shape_row_label(
                            value.clone(),
                            bounds.size.width,
                            Some(bounds.size.height),
                            window,
                        )
                    } else {
                        shape_picker_label(value.clone(), bounds.size.width, window)
                    }
                },
                |bounds, (line, line_height), window, cx| {
                    if bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
                        return;
                    }
                    let origin = point(
                        bounds.left(),
                        bounds.top() + (bounds.size.height - line_height) / 2.0,
                    );
                    #[cfg(not(target_os = "android"))]
                    let _ = line.paint(origin, line_height, window, cx);
                    #[cfg(target_os = "android")]
                    let _ =
                        line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx);
                },
            )
            .absolute()
            .inset_0(),
        )
}

pub(super) fn shape_picker_label(
    value: SharedString,
    width: Pixels,
    window: &Window,
) -> (gpui::ShapedLine, Pixels) {
    shape_row_label(value, width, None, window)
}

fn shape_row_label(
    value: SharedString,
    width: Pixels,
    height: Option<Pixels>,
    window: &Window,
) -> (gpui::ShapedLine, Pixels) {
    let value = if value.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        value
            .replace("\r\n", " ")
            .replace(['\r', '\n', '\u{2028}', '\u{2029}'], " ")
            .into()
    } else {
        value
    };
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line_height = style
        .line_height
        .to_pixels(font_size.into(), window.rem_size());
    let (font_size, line_height) = match height {
        Some(height) if height < line_height => {
            let scale = (height / line_height).clamp(0., 1.);
            ((font_size * scale).max(px(1.)), height.max(px(1.)))
        }
        _ => (font_size, line_height),
    };
    // GPUI's measured text reuses runs after truncating them. Measuring a Japanese value
    // first narrowly and then widely can leave a run ending inside a UTF-8 character. Each
    // canvas layout starts from the complete value and fresh runs instead.
    let run = style.to_run(value.len());
    let mut wrapper = window.text_system().line_wrapper(style.font(), font_size);
    let width = width.max(px(0.0));
    #[cfg(not(target_os = "android"))]
    let shown = wrapper.truncate_line(value, width, "…", &mut vec![run]);
    #[cfg(target_os = "android")]
    let (shown, _) = wrapper.truncate_line(value, width, "…", &[run], gpui::TruncateFrom::End);
    let run = style.to_run(shown.len());
    let line = window
        .text_system()
        .shape_line(shown, font_size, &[run], None);
    (line, line_height)
}
