//! A multi-line editable text element: the caret, the selection, the IME's pre-edit, and the
//! registration that makes the platform type into it.
//!
//! [`crate::ui::prompt::editable_text`]'s taller sibling, for scrolling prose fields such as the
//! issue report and settings prompt editors.

use std::ops::Range;

use gpui::{
    Bounds, ElementInputHandler, IntoElement, Pixels, Point, SharedString, TextAlign, Window,
    WrappedLine, canvas, point, prelude::*, px, size,
};

use crate::theme::Theme;
use crate::ui::paint;
use crate::ui::prompt::{FIELD_PADDING, TEXT_SIZE};

/// Height of one row of the area.
///
/// A little more air than the one-line field's box gives its single row, because rows stacked
/// tight read as a block rather than as lines.
pub(crate) const AREA_LINE_HEIGHT: Pixels = px(20.0);

/// Vertical inset between the area's border and its first row.
const AREA_PADDING_Y: Pixels = px(5.0);

/// The height the area needs for `text`, clamped between `min_rows` and `max_rows`.
///
/// Counted from the content's newlines, because that is exactly what the paint will draw: this
/// element does not wrap. The minimum keeps an empty verse from being a one-row slit nobody
/// recognises as a place for several; the maximum keeps a long one from pushing everything
/// under it off the sheet.
pub(crate) fn area_height(text: &str, min_rows: usize, max_rows: usize) -> Pixels {
    let rows = (text.split('\n').count()).clamp(min_rows, max_rows);
    // The caller draws a one-pixel border on each side. Reserve it outside the
    // content height, otherwise two requested rows fit only one complete row.
    AREA_LINE_HEIGHT * rows as f32 + AREA_PADDING_Y * 2.0 + px(2.0)
}

/// One logical line of `text`: its byte range, excluding the newline that ends it.
fn lines(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for segment in text.split('\n') {
        ranges.push(start..start + segment.len());
        start += segment.len() + 1;
    }
    ranges
}

fn wrapped_offset_at(
    window: &mut Window,
    text: &str,
    position: Point<Pixels>,
    bounds: Bounds<Pixels>,
    scroll_y: Pixels,
) -> Option<usize> {
    let width = (bounds.size.width - FIELD_PADDING * 2.0).max(px(1.0));
    let shared: SharedString = text.to_string().into();
    let run = window.text_style().to_run(shared.len());
    let shaped = window
        .text_system()
        .shape_text(shared, TEXT_SIZE, &[run], Some(width), None)
        .ok()?;
    let ranges = lines(text);
    let x = (position.x - bounds.origin.x - FIELD_PADDING)
        .max(px(0.0))
        .min(width);
    let y = (position.y - bounds.origin.y - AREA_PADDING_Y + scroll_y).max(px(0.0));
    let mut row_top = px(0.0);
    for (line, range) in shaped.iter().zip(ranges) {
        let height = line.size(AREA_LINE_HEIGHT).height;
        if y < row_top + height {
            let within = point(x, y - row_top);
            let local = line
                .closest_index_for_position(within, AREA_LINE_HEIGHT)
                .unwrap_or_else(|index| index)
                .min(range.len());
            return Some(range.start + local);
        }
        row_top += height;
    }
    Some(text.len())
}

/// Per-editor scrolling and hit-test geometry for long prose, independent of other windows.
#[derive(Default)]
pub(crate) struct ProseViewport {
    bounds: Option<Bounds<Pixels>>,
    scroll: Pixels,
    maximum: Pixels,
    watched: Option<usize>,
}

impl ProseViewport {
    /// Scroll without moving the text selection.
    pub(crate) fn scroll_by(&mut self, delta: Pixels) {
        self.scroll = (self.scroll - delta).clamp(px(0.0), self.maximum);
    }

    /// Follow the caret again after typing, navigation or resetting the editor.
    pub(crate) fn follow_caret(&mut self) {
        self.watched = None;
    }

    /// Resolve a click against this editor's own last painted viewport.
    pub(crate) fn offset_at(
        &self,
        window: &mut Window,
        text: &str,
        position: Point<Pixels>,
    ) -> Option<usize> {
        wrapped_offset_at(window, text, position, self.bounds?, self.scroll)
    }
}

/// A wrapped editor with wheel scrolling and an independently owned viewport.
#[expect(
    clippy::too_many_arguments,
    reason = "text input state and its viewport"
)]
pub(crate) fn editable_scrolling_area<V: gpui::EntityInputHandler>(
    text: SharedString,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    focused: bool,
    focus: gpui::FocusHandle,
    view: gpui::Entity<V>,
    theme: Theme,
    viewport: std::rc::Rc<std::cell::RefCell<ProseViewport>>,
) -> impl IntoElement + use<V> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            if focused {
                window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
            }
            paint_wrapped_area(
                window,
                cx,
                bounds,
                &text,
                &selection,
                marked.clone(),
                focused,
                &theme,
                &viewport,
            );
        },
    )
    .size_full()
}

/// The offset the area has to keep on screen: the end of the IME's pre-edit while one is
/// composing — that is where the candidate is being chosen — and the caret otherwise.
fn watched_offset(selection: &Range<usize>, marked: Option<&Range<usize>>) -> usize {
    marked.map_or(selection.end, |marked| marked.end)
}

/// First row drawn when `watched` must remain inside a window of `visible` rows.
fn first_visible_row(watched: usize, visible: usize) -> usize {
    watched.saturating_add(1).saturating_sub(visible.max(1))
}

/// The wrapped row and x coordinate of a byte offset within one logical line.
fn wrapped_position(line: &WrappedLine, offset: usize) -> Point<Pixels> {
    line.position_for_index(offset.min(line.len()), AREA_LINE_HEIGHT)
        .unwrap_or_default()
}

/// Paints a selected or marked range across however many visual rows wrapping produced.
fn paint_wrapped_decoration(
    window: &mut Window,
    line: &WrappedLine,
    range: Range<usize>,
    origin: Point<Pixels>,
    width: Pixels,
    colour: gpui::Hsla,
    underline: bool,
) {
    if range.is_empty() {
        return;
    }
    let start = wrapped_position(line, range.start);
    let end = wrapped_position(line, range.end);
    let first = (start.y / AREA_LINE_HEIGHT).floor().max(0.0) as usize;
    let last = (end.y / AREA_LINE_HEIGHT).floor().max(0.0) as usize;
    for row in first..=last {
        let from = if row == first { start.x } else { px(0.0) };
        let to = if row == last { end.x } else { width };
        let (top, height) = if underline {
            (
                origin.y + AREA_LINE_HEIGHT * (row + 1) as f32 - px(3.0),
                px(1.5),
            )
        } else {
            (
                origin.y + AREA_LINE_HEIGHT * row as f32 + px(1.0),
                AREA_LINE_HEIGHT - px(2.0),
            )
        };
        paint::rect(
            window,
            Bounds {
                origin: point(origin.x + from, top),
                size: size((to - from).max(px(1.0)), height),
            },
            colour,
        );
    }
}

/// Paints prose with soft wrapping and keeps the caret inside the fixed-height viewport.
#[expect(
    clippy::too_many_arguments,
    reason = "one canvas, one bundle of what it draws"
)]
fn paint_wrapped_area(
    window: &mut Window,
    cx: &mut gpui::App,
    bounds: Bounds<Pixels>,
    text: &SharedString,
    selection: &Range<usize>,
    marked: Option<Range<usize>>,
    focused: bool,
    theme: &Theme,
    viewport: &std::cell::RefCell<ProseViewport>,
) {
    let width = (bounds.size.width - FIELD_PADDING * 2.0).max(px(1.0));
    let mut run = window.text_style().to_run(text.len());
    run.color = theme.text;
    let Ok(shaped) =
        window
            .text_system()
            .shape_text(text.clone(), TEXT_SIZE, &[run], Some(width), None)
    else {
        return;
    };
    let ranges = lines(text);
    let watched = watched_offset(selection, marked.as_ref()).min(text.len());
    let watched_line = ranges
        .iter()
        .position(|range| watched >= range.start && watched <= range.end)
        .unwrap_or(ranges.len() - 1);
    let rows_before = shaped
        .iter()
        .take(watched_line)
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum::<usize>();
    let watched_local = watched.saturating_sub(ranges[watched_line].start);
    let watched_position = wrapped_position(&shaped[watched_line], watched_local);
    let watched_row =
        rows_before + (watched_position.y / AREA_LINE_HEIGHT).floor().max(0.0) as usize;
    let visible_rows = ((bounds.size.height - AREA_PADDING_Y * 2.0) / AREA_LINE_HEIGHT)
        .floor()
        .max(1.0) as usize;
    let scroll_y = AREA_LINE_HEIGHT * first_visible_row(watched_row, visible_rows) as f32;
    let total_rows: usize = shaped
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum();
    let scroll_y = {
        let mut viewport = viewport.borrow_mut();
        let resized = viewport
            .bounds
            .is_none_or(|previous| previous.size != bounds.size);
        viewport.bounds = Some(bounds);
        viewport.maximum = AREA_LINE_HEIGHT * total_rows.saturating_sub(visible_rows) as f32;
        if resized || viewport.watched != Some(watched) {
            let caret_top = AREA_LINE_HEIGHT * watched_row as f32;
            viewport.scroll = viewport.scroll.min(caret_top).max(scroll_y);
        }
        viewport.watched = Some(watched);
        viewport.scroll = viewport.scroll.clamp(px(0.0), viewport.maximum);
        viewport.scroll
    };

    paint::clipped(window, bounds, |window| {
        let left = bounds.origin.x + FIELD_PADDING;
        let top = bounds.origin.y + AREA_PADDING_Y - scroll_y;
        let mut visual_row = 0usize;
        for (line, logical) in shaped.iter().zip(&ranges) {
            let origin = point(left, top + AREA_LINE_HEIGHT * visual_row as f32);
            let local_selection = Range {
                start: selection.start.clamp(logical.start, logical.end) - logical.start,
                end: selection.end.clamp(logical.start, logical.end) - logical.start,
            };
            if focused
                && !selection.is_empty()
                && selection.start <= logical.end
                && selection.end >= logical.start
            {
                paint_wrapped_decoration(
                    window,
                    line,
                    local_selection,
                    origin,
                    width,
                    theme.atelier.colors.selection,
                    false,
                );
            }
            let _ = line.paint(
                origin,
                AREA_LINE_HEIGHT,
                TextAlign::Left,
                Some(Bounds {
                    origin,
                    size: size(width, line.size(AREA_LINE_HEIGHT).height),
                }),
                window,
                cx,
            );
            if focused
                && let Some(marked) = &marked
                && marked.start <= logical.end
                && marked.end >= logical.start
            {
                let local = Range {
                    start: marked.start.clamp(logical.start, logical.end) - logical.start,
                    end: marked.end.clamp(logical.start, logical.end) - logical.start,
                };
                paint_wrapped_decoration(window, line, local, origin, width, theme.accent, true);
            }
            visual_row += line.wrap_boundaries().len() + 1;
        }

        let caret = point(
            left + watched_position.x,
            top + AREA_LINE_HEIGHT * watched_row as f32,
        );
        if focused {
            crate::ui::text_field::set_caret_bounds(Bounds {
                origin: caret,
                size: size(px(1.0), AREA_LINE_HEIGHT),
            });
        }
        if focused && selection.is_empty() {
            paint::rect(
                window,
                Bounds {
                    origin: point(caret.x, caret.y + px(2.0)),
                    size: size(px(1.5), AREA_LINE_HEIGHT - px(4.0)),
                },
                theme.accent,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_carry_their_byte_ranges_and_an_empty_tail_is_a_line() {
        assert_eq!(lines("ab\ncd"), vec![0..2, 3..5]);
        // A trailing newline means the caret can sit on a line with nothing in it yet.
        assert_eq!(lines("ab\n"), vec![0..2, 3..3]);
        assert_eq!(lines(""), vec![0..0]);
        // Multi-byte: さ is three bytes, and the ranges stay on character boundaries.
        assert_eq!(lines("さ\nくら"), vec![0..3, 4..10]);
    }

    #[test]
    fn the_area_grows_with_its_lines_between_the_clamps() {
        assert_eq!(area_height("", 3, 10), area_height("a\nb\nc", 3, 10));
        assert!(area_height("a\nb\nc\nd", 3, 10) > area_height("", 3, 10));
        assert_eq!(
            area_height(&"x\n".repeat(40), 3, 10),
            area_height(&"x\n".repeat(9), 3, 10),
            "past the clamp the sheet scrolls instead"
        );
    }

    #[test]
    fn vertical_scroll_keeps_the_watched_row_visible() {
        assert_eq!(first_visible_row(0, 12), 0);
        assert_eq!(first_visible_row(11, 12), 0);
        assert_eq!(first_visible_row(12, 12), 1);
        assert_eq!(first_visible_row(39, 12), 28);
    }

    #[test]
    fn a_bordered_two_line_editor_keeps_the_first_line_visible_after_return() {
        let content_height = area_height("first\n", 2, 12) - px(2.0);
        let visible = ((content_height - AREA_PADDING_Y * 2.0) / AREA_LINE_HEIGHT).floor() as usize;
        assert_eq!(visible, 2);
        assert_eq!(first_visible_row(1, visible), 0);
        for count in 2..=12 {
            let height = area_height(&"line\n".repeat(count - 1), 2, 12) - px(2.0);
            let visible = ((height - AREA_PADDING_Y * 2.0) / AREA_LINE_HEIGHT).floor() as usize;
            assert_eq!(first_visible_row(count - 1, visible), 0);
        }
    }
}
