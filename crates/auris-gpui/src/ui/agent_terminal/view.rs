//! GPUI view for rendering an `alacritty_terminal` grid with full Japanese/CJK IME support,
//! mouse selection, copy/paste, scrollback, and Auris theme integration.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as TermPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb};
use gpui::{
    Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    Focusable, Font, FontStyle, FontWeight, Hsla, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, ScrollDelta,
    ScrollWheelEvent, SharedString, StrikethroughStyle, TextRun, UTF16Selection, UnderlineStyle,
    Window, canvas, div, fill, point, prelude::*, px, rgb, size,
};

use super::input::{mouse_wheel_bytes, non_text_keystroke_to_bytes, paste_bytes};
use super::pty::{PtySession, TerminalPalette};
use crate::theme::Theme;

/// Padding inside the terminal viewport so cursor and box borders never clip against the frame.
const PADDING_X: Pixels = px(8.0);
const PADDING_Y: Pixels = px(6.0);
const FONT_SIZE: Pixels = px(13.0);
const LINE_HEIGHT_RATIO: f32 = 1.35;
const POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Theme colors projected into the terminal view.
#[derive(Clone, Copy, Debug)]
struct TerminalThemeColors {
    bg: Hsla,
    fg: Hsla,
    accent: Hsla,
    selection_bg: Hsla,
    is_dark: bool,
}

impl TerminalThemeColors {
    fn from_theme(theme: &Theme) -> Self {
        let is_dark = theme.background.l < 0.5;
        let bg = if is_dark {
            theme.surface_sunken
        } else {
            theme.surface
        };
        let mut selection_bg = theme.accent;
        selection_bg.a = 0.28;
        Self {
            bg,
            fg: theme.text,
            accent: theme.accent,
            selection_bg,
            is_dark,
        }
    }

    fn palette(self) -> TerminalPalette {
        TerminalPalette {
            fg: hsla_to_rgb(self.fg),
            bg: hsla_to_rgb(self.bg),
            cursor: hsla_to_rgb(self.accent),
        }
    }
}

/// Snapshot of one visible cell copied out of the locked `Term` before painting.
#[derive(Clone)]
struct PaintedCell {
    col: usize,
    c: char,
    fg: Hsla,
    bg: Hsla,
    flags: Flags,
    selected: bool,
}

/// Snapshot of one visible terminal row.
#[derive(Clone)]
struct PaintedRow {
    cells: Vec<PaintedCell>,
}

/// Snapshot of the full visible terminal viewport.
struct PaintedScreen {
    cols: usize,
    rows: usize,
    lines: Vec<PaintedRow>,
    cursor: Option<(usize, usize, CursorShape)>,
    default_bg: Hsla,
}

/// Self-contained GPUI view wrapping one [`PtySession`].
pub(crate) struct TerminalView {
    session: Arc<PtySession>,
    focus_handle: FocusHandle,
    colors: TerminalThemeColors,
    font: Font,
    last_generation: u64,
    marked_text: Option<String>,
    marked_selected: Option<Range<usize>>,
    cursor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    last_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cell_metrics: Rc<Cell<(Pixels, Pixels)>>,
    dragging_selection: bool,
    _poll_task: gpui::Task<()>,
}

impl TerminalView {
    /// Creates a new GPUI terminal view driven by `session` and starts its repaint watcher.
    pub(crate) fn new(session: Arc<PtySession>, theme: &Theme, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let colors = TerminalThemeColors::from_theme(theme);
        session.set_palette(colors.palette());
        let initial_gen = session.generation();
        let poll_session = Arc::clone(&session);
        let poll_task = cx.spawn(async move |this, cx| {
            let mut seen = initial_gen;
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let current = poll_session.generation();
                if current != seen {
                    seen = current;
                    let alive = this
                        .update(cx, |view, cx| {
                            view.last_generation = current;
                            cx.notify();
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                } else if this.upgrade().is_none() {
                    break;
                }
            }
        });
        Self {
            session,
            focus_handle,
            colors,
            font: theme.mono_font.clone(),
            last_generation: initial_gen,
            marked_text: None,
            marked_selected: None,
            cursor_bounds: Rc::new(Cell::new(None)),
            last_bounds: Rc::new(Cell::new(None)),
            cell_metrics: Rc::new(Cell::new((px(8.0), px(18.0)))),
            dragging_selection: false,
            _poll_task: poll_task,
        }
    }

    /// Synchronizes terminal colors and monospace font with the active Auris Studio theme.
    pub(crate) fn sync_theme(&mut self, theme: &Theme) {
        let colors = TerminalThemeColors::from_theme(theme);
        self.colors = colors;
        self.font = theme.mono_font.clone();
        self.session.set_palette(colors.palette());
    }

    /// Returns whether this terminal currently owns keyboard focus.
    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    /// Gives keyboard focus to this terminal view.
    pub(crate) fn focus(&self, window: &mut Window) {
        window.focus(&self.focus_handle);
    }

    /// Returns the underlying PTY session.
    pub(crate) fn session(&self) -> &Arc<PtySession> {
        &self.session
    }

    /// Pastes text into the running CLI session (honoring bracketed paste mode).
    pub(crate) fn paste_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mode = self
            .session
            .with_term(|term| *term.mode())
            .unwrap_or_else(TermMode::empty);
        let bytes = paste_bytes(text, mode);
        self.session.write_bytes(&bytes);
        self.scroll_to_bottom();
    }

    fn scroll_to_bottom(&self) {
        self.session.with_term_mut(|term| {
            term.scroll_display(Scroll::Bottom);
        });
    }

    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let selected = self
            .session
            .with_term(|term| term.selection_to_string())
            .flatten();
        if let Some(text) = selected
            && !text.is_empty()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return true;
        }
        false
    }

    fn clear_selection(&self) {
        self.session.with_term_mut(|term| {
            term.selection = None;
        });
    }

    fn point_to_cell(&self, position: Point<Pixels>) -> Option<(usize, usize, Side)> {
        let bounds = self.last_bounds.get()?;
        let (cell_w, cell_h) = self.cell_metrics.get();
        if cell_w <= px(0.0) || cell_h <= px(0.0) {
            return None;
        }
        let rel_x = (position.x - bounds.origin.x - PADDING_X).max(px(0.0));
        let rel_y = (position.y - bounds.origin.y - PADDING_Y).max(px(0.0));
        let col = (f32::from(rel_x) / f32::from(cell_w)).floor() as usize;
        let row = (f32::from(rel_y) / f32::from(cell_h)).floor() as usize;
        let frac_x = (f32::from(rel_x) / f32::from(cell_w)).fract();
        let side = if frac_x < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        Some((col, row, side))
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // While an IME composition is active, let the OS / EntityInputHandler handle key events.
        if self.marked_text.is_some() {
            return;
        }

        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let secondary = ks.modifiers.secondary();
        let shift = ks.modifiers.shift;
        let ctrl = ks.modifiers.control;
        let alt = ks.modifiers.alt;

        // Copy: Cmd+C on macOS, Ctrl+Shift+C on Windows/Linux, or Ctrl+C when a selection exists.
        let is_explicit_copy = key.eq_ignore_ascii_case("c")
            && ((cfg!(target_os = "macos") && secondary && !shift)
                || (!cfg!(target_os = "macos") && ctrl && shift && !alt));
        if is_explicit_copy {
            if self.copy_selection(cx) {
                self.clear_selection();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if !cfg!(target_os = "macos")
            && key.eq_ignore_ascii_case("c")
            && ctrl
            && !shift
            && !alt
            && self.copy_selection(cx)
        {
            self.clear_selection();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Paste: Cmd+V on macOS, Ctrl+Shift+V or Ctrl+V on Windows/Linux.
        let is_paste = key.eq_ignore_ascii_case("v")
            && ((cfg!(target_os = "macos") && secondary && !shift)
                || (!cfg!(target_os = "macos") && ctrl && !alt));
        if is_paste {
            if let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                self.paste_text(&text);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Scrollback shortcuts (Shift+PageUp / Shift+PageDown).
        if shift && !ctrl && !alt && matches!(key, "pageup" | "pagedown") {
            let delta = if key == "pageup" {
                Scroll::PageUp
            } else {
                Scroll::PageDown
            };
            self.session
                .with_term_mut(|term| term.scroll_display(delta));
            cx.stop_propagation();
            cx.notify();
            return;
        }

        let mode = self
            .session
            .with_term(|term| *term.mode())
            .unwrap_or_else(TermMode::empty);
        if let Some(bytes) = non_text_keystroke_to_bytes(ks, mode) {
            self.clear_selection();
            self.scroll_to_bottom();
            self.session.write_bytes(&bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        if event.button == MouseButton::Right {
            if self.copy_selection(cx) {
                self.clear_selection();
            } else if let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                self.paste_text(&text);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        if let Some((col, row, side)) = self.point_to_cell(event.position) {
            self.dragging_selection = true;
            self.session.with_term_mut(|term| {
                let display_offset = term.grid().display_offset() as i32;
                let max_col = term.columns().saturating_sub(1);
                let max_row = term.screen_lines().saturating_sub(1);
                let pt = TermPoint::new(
                    Line(row.min(max_row) as i32 - display_offset),
                    Column(col.min(max_col)),
                );
                let sel_type = match event.click_count {
                    2 => SelectionType::Semantic,
                    3 => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                term.selection = Some(Selection::new(sel_type, pt, side));
            });
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging_selection {
            return;
        }
        if let Some((col, row, side)) = self.point_to_cell(event.position) {
            self.session.with_term_mut(|term| {
                let display_offset = term.grid().display_offset() as i32;
                let max_col = term.columns().saturating_sub(1);
                let max_row = term.screen_lines().saturating_sub(1);
                let pt = TermPoint::new(
                    Line(row.min(max_row) as i32 - display_offset),
                    Column(col.min(max_col)),
                );
                if let Some(sel) = term.selection.as_mut() {
                    sel.update(pt, side);
                }
            });
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging_selection {
            self.dragging_selection = false;
            cx.notify();
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, cell_h) = self.cell_metrics.get();
        let line_delta = match event.delta {
            ScrollDelta::Lines(delta) => delta.y.round() as i32,
            ScrollDelta::Pixels(delta) => {
                let h = f32::from(cell_h).max(1.0);
                (f32::from(delta.y) / h).round() as i32
            }
        };
        if line_delta == 0 {
            return;
        }
        let mode = self
            .session
            .with_term(|term| *term.mode())
            .unwrap_or_else(TermMode::empty);
        if let Some((col, row, _)) = self.point_to_cell(event.position)
            && let Some(bytes) = mouse_wheel_bytes(col, row, line_delta > 0, mode)
        {
            for _ in 0..line_delta.unsigned_abs().min(5) {
                self.session.write_bytes(&bytes);
            }
            cx.stop_propagation();
            return;
        }
        self.session.with_term_mut(|term| {
            term.scroll_display(Scroll::Delta(line_delta));
        });
        cx.stop_propagation();
        cx.notify();
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let marked = self.marked_text.as_deref().unwrap_or("");
        let start = utf16_to_byte(marked, range_utf16.start);
        let end = utf16_to_byte(marked, range_utf16.end).max(start);
        *adjusted_range = Some(byte_to_utf16(marked, start)..byte_to_utf16(marked, end));
        Some(marked[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let marked = self.marked_text.as_deref().unwrap_or("");
        let range = match &self.marked_selected {
            Some(sel) => byte_to_utf16(marked, sel.start)..byte_to_utf16(marked, sel.end),
            None => {
                let len = marked.encode_utf16().count();
                len..len
            }
        };
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let marked = self.marked_text.as_deref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_text.take().is_some() {
            self.marked_selected = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        self.marked_selected = None;
        if !text.is_empty() {
            self.clear_selection();
            self.scroll_to_bottom();
            self.session.write_bytes(text.as_bytes());
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_text.is_empty() {
            self.marked_text = None;
            self.marked_selected = None;
        } else {
            self.marked_selected = new_selected_range_utf16.map(|range| {
                let start = utf16_to_byte(new_text, range.start);
                let end = utf16_to_byte(new_text, range.end).max(start);
                start..end
            });
            self.marked_text = Some(new_text.to_owned());
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let caret = self
            .cursor_bounds
            .get()
            .filter(|caret| element_bounds.contains(&caret.origin));
        Some(caret.unwrap_or(element_bounds))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = Arc::clone(&self.session);
        let focus = self.focus_handle.clone();
        let focused = focus.is_focused(window);
        let entity = cx.entity();
        let colors = self.colors;
        let font = self.font.clone();
        let marked_text = self.marked_text.clone();
        let cursor_bounds_slot = Rc::clone(&self.cursor_bounds);
        let last_bounds_slot = Rc::clone(&self.last_bounds);
        let cell_metrics_slot = Rc::clone(&self.cell_metrics);

        div()
            .id("agent-terminal-viewport")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(colors.bg)
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        last_bounds_slot.set(Some(bounds));
                        if focused {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                        }

                        let cell_w = measure_cell_width(&font, window);
                        let cell_h = px((f32::from(FONT_SIZE) * LINE_HEIGHT_RATIO).ceil());
                        cell_metrics_slot.set((cell_w, cell_h));

                        let inner_w = (bounds.size.width - PADDING_X * 2.0).max(cell_w * 20.0);
                        let inner_h = (bounds.size.height - PADDING_Y * 2.0).max(cell_h * 4.0);
                        let cols =
                            (f32::from(inner_w) / f32::from(cell_w)).floor().max(20.0) as usize;
                        let rows =
                            (f32::from(inner_h) / f32::from(cell_h)).floor().max(4.0) as usize;
                        session.resize(cols, rows);

                        let Some(screen) = snapshot_screen(&session, colors) else {
                            return;
                        };
                        let caret = paint_screen(
                            window,
                            cx,
                            bounds,
                            &font,
                            cell_w,
                            cell_h,
                            &screen,
                            colors,
                            focused,
                            marked_text.as_deref(),
                        );
                        cursor_bounds_slot.set(caret);
                    },
                )
                .size_full(),
            )
    }
}

fn measure_cell_width(font: &Font, window: &Window) -> Pixels {
    let run = TextRun {
        len: 1,
        font: font.clone(),
        color: rgb(0xffffff).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(SharedString::from("M"), FONT_SIZE, &[run], None);
    shaped.width.max(px(6.0))
}

fn snapshot_screen(session: &PtySession, colors: TerminalThemeColors) -> Option<PaintedScreen> {
    session.with_term(|term| {
        let content = term.renderable_content();
        let cols = term.columns();
        let rows = term.screen_lines();
        let display_offset = content.display_offset as i32;
        let selection = content.selection;
        let mut lines: Vec<PaintedRow> = (0..rows)
            .map(|_| PaintedRow {
                cells: Vec::with_capacity(cols),
            })
            .collect();

        for indexed in content.display_iter {
            let row_idx = indexed.point.line.0 + display_offset;
            if row_idx < 0 || row_idx as usize >= rows {
                continue;
            }
            let col = indexed.point.column.0;
            if col >= cols {
                continue;
            }
            let cell = indexed.cell;
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER)
                || flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let mut fg = resolve_ansi_color(cell.fg, colors, true);
            let mut bg = resolve_ansi_color(cell.bg, colors, false);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::DIM) {
                fg.a *= 0.65;
            }
            let selected = selection.is_some_and(|sel| sel.contains(indexed.point));
            lines[row_idx as usize].cells.push(PaintedCell {
                col,
                c: if flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.c
                },
                fg,
                bg,
                flags,
                selected,
            });
        }

        let cursor_visible = content.mode.contains(TermMode::SHOW_CURSOR)
            && content.cursor.shape != CursorShape::Hidden;
        let cursor = if cursor_visible {
            let cy = content.cursor.point.line.0 + display_offset;
            if cy >= 0 && (cy as usize) < rows {
                Some((
                    content.cursor.point.column.0.min(cols.saturating_sub(1)),
                    cy as usize,
                    content.cursor.shape,
                ))
            } else {
                None
            }
        } else {
            None
        };

        PaintedScreen {
            cols,
            rows,
            lines,
            cursor,
            default_bg: colors.bg,
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn paint_screen(
    window: &mut Window,
    cx: &mut gpui::App,
    bounds: Bounds<Pixels>,
    font: &Font,
    cell_w: Pixels,
    cell_h: Pixels,
    screen: &PaintedScreen,
    colors: TerminalThemeColors,
    focused: bool,
    marked_text: Option<&str>,
) -> Option<Bounds<Pixels>> {
    let origin_x = bounds.origin.x + PADDING_X;
    let origin_y = bounds.origin.y + PADDING_Y;

    // 1. Background quads (coalesced per contiguous span) and selection highlights.
    for (row_idx, row) in screen.lines.iter().enumerate() {
        let y0 = cell_edge(origin_y, cell_h, row_idx);
        let y1 = cell_edge(origin_y, cell_h, row_idx + 1);
        let row_h = y1 - y0;
        let mut span: Option<(usize, usize, Hsla)> = None;
        for cell in &row.cells {
            let width_cells = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let cell_bg = if cell.selected {
                colors.selection_bg
            } else if cell.bg != screen.default_bg {
                cell.bg
            } else {
                if let Some((start, end, bg)) = span.take() {
                    paint_cell_bg(window, origin_x, y0, cell_w, row_h, start, end, bg);
                }
                continue;
            };
            match span {
                Some((start, end, bg)) if end == cell.col && bg == cell_bg => {
                    span = Some((start, cell.col + width_cells, bg));
                }
                Some((start, end, bg)) => {
                    paint_cell_bg(window, origin_x, y0, cell_w, row_h, start, end, bg);
                    span = Some((cell.col, cell.col + width_cells, cell_bg));
                }
                None => {
                    span = Some((cell.col, cell.col + width_cells, cell_bg));
                }
            }
        }
        if let Some((start, end, bg)) = span {
            paint_cell_bg(window, origin_x, y0, cell_w, row_h, start, end, bg);
        }
    }

    // 2. Text runs per row (coalescing single-width runs with identical style; wide CJK glyphs
    //    drawn at their exact cell column; Unicode Block Elements painted as crisp edge-to-edge
    //    quads so CLI pixel-art logos and bars stay aligned regardless of font metrics).
    for (row_idx, row) in screen.lines.iter().enumerate() {
        let y = origin_y + cell_h * row_idx as f32;
        let y0 = cell_edge(origin_y, cell_h, row_idx);
        let y1 = cell_edge(origin_y, cell_h, row_idx + 1);
        let mut run_text = String::new();
        let mut run_start_col: usize = 0;
        let mut run_next_col: usize = 0;
        let mut run_style: Option<(Hsla, Flags)> = None;

        let flush_run = |window: &mut Window,
                         cx: &mut gpui::App,
                         text: &mut String,
                         start_col: usize,
                         style: &mut Option<(Hsla, Flags)>| {
            let Some((fg, flags)) = style.take() else {
                text.clear();
                return;
            };
            if text.is_empty() {
                return;
            }
            let shaped_run = make_text_run(text.len(), font, fg, flags);
            let shaped = window.text_system().shape_line(
                SharedString::from(std::mem::take(text)),
                FONT_SIZE,
                &[shaped_run],
                Some(cell_w),
            );
            let _ = shaped.paint(
                point(origin_x + cell_w * start_col as f32, y),
                cell_h,
                window,
                cx,
            );
        };

        for cell in &row.cells {
            let is_wide = cell.flags.contains(Flags::WIDE_CHAR);
            let has_decoration = cell.flags.intersects(
                Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::UNDERCURL | Flags::STRIKEOUT,
            );
            if cell.c == ' ' && !has_decoration {
                flush_run(window, cx, &mut run_text, run_start_col, &mut run_style);
                continue;
            }

            if !has_decoration && is_block_element(cell.c) {
                flush_run(window, cx, &mut run_text, run_start_col, &mut run_style);
                let x0 = cell_edge(origin_x, cell_w, cell.col);
                let x1 = cell_edge(origin_x, cell_w, cell.col + if is_wide { 2 } else { 1 });
                paint_block_element(window, x0, y0, x1 - x0, y1 - y0, cell.c, cell.fg);
                continue;
            }

            if is_wide {
                flush_run(window, cx, &mut run_text, run_start_col, &mut run_style);
                let s = cell.c.to_string();
                let shaped_run = make_text_run(s.len(), font, cell.fg, cell.flags);
                let shaped = window.text_system().shape_line(
                    SharedString::from(s),
                    FONT_SIZE,
                    &[shaped_run],
                    None,
                );
                let _ = shaped.paint(
                    point(origin_x + cell_w * cell.col as f32, y),
                    cell_h,
                    window,
                    cx,
                );
                continue;
            }

            let style_key = (
                cell.fg,
                cell.flags
                    & (Flags::BOLD
                        | Flags::ITALIC
                        | Flags::UNDERLINE
                        | Flags::DOUBLE_UNDERLINE
                        | Flags::UNDERCURL
                        | Flags::STRIKEOUT),
            );
            if run_style == Some(style_key) && run_next_col == cell.col {
                run_text.push(cell.c);
                run_next_col = cell.col + 1;
            } else {
                flush_run(window, cx, &mut run_text, run_start_col, &mut run_style);
                run_start_col = cell.col;
                run_next_col = cell.col + 1;
                run_style = Some(style_key);
                run_text.push(cell.c);
            }
        }
        flush_run(window, cx, &mut run_text, run_start_col, &mut run_style);
    }

    // 3. Cursor + IME preedit overlay.
    let mut caret_bounds = None;
    if let Some((col, row, shape)) = screen.cursor {
        let cx_pos = origin_x + cell_w * col as f32;
        let cy_pos = origin_y + cell_h * row as f32;
        let cell_rect = Bounds {
            origin: point(cx_pos, cy_pos),
            size: size(cell_w, cell_h),
        };
        caret_bounds = Some(cell_rect);

        let mut cursor_color = colors.accent;
        cursor_color.a = if focused { 0.85 } else { 0.35 };
        match shape {
            CursorShape::Beam => {
                window.paint_quad(fill(
                    Bounds {
                        origin: point(cx_pos, cy_pos),
                        size: size(px(2.0), cell_h),
                    },
                    cursor_color,
                ));
            }
            CursorShape::Underline => {
                window.paint_quad(fill(
                    Bounds {
                        origin: point(cx_pos, cy_pos + cell_h - px(2.0)),
                        size: size(cell_w, px(2.0)),
                    },
                    cursor_color,
                ));
            }
            _ => {
                let mut block_color = colors.accent;
                block_color.a = if focused { 0.35 } else { 0.18 };
                window.paint_quad(fill(cell_rect, block_color));
                window.paint_quad(fill(
                    Bounds {
                        origin: point(cx_pos, cy_pos + cell_h - px(2.0)),
                        size: size(cell_w, px(2.0)),
                    },
                    cursor_color,
                ));
            }
        }

        if let Some(preedit) = marked_text
            && !preedit.is_empty()
        {
            let run = TextRun {
                len: preedit.len(),
                font: font.clone(),
                color: colors.fg,
                background_color: None,
                underline: Some(UnderlineStyle {
                    thickness: px(1.5),
                    color: Some(colors.accent),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(preedit.to_owned()),
                FONT_SIZE,
                &[run],
                None,
            );
            let max_w = (bounds.origin.x + bounds.size.width - cx_pos - PADDING_X).max(cell_w);
            let overlay_w = shaped.width.min(max_w) + px(4.0);
            let overlay_bg = if colors.is_dark {
                Hsla {
                    l: (colors.bg.l + 0.08).min(1.0),
                    ..colors.bg
                }
            } else {
                Hsla {
                    l: (colors.bg.l - 0.06).max(0.0),
                    ..colors.bg
                }
            };
            window.paint_quad(fill(
                Bounds {
                    origin: point(cx_pos, cy_pos),
                    size: size(overlay_w, cell_h),
                },
                overlay_bg,
            ));
            let _ = shaped.paint(point(cx_pos + px(2.0), cy_pos), cell_h, window, cx);
            caret_bounds = Some(Bounds {
                origin: point(cx_pos + shaped.width.min(max_w), cy_pos),
                size: size(px(2.0), cell_h),
            });
        }
    } else if screen.cols > 0 && screen.rows > 0 {
        caret_bounds = Some(Bounds {
            origin: point(origin_x, origin_y),
            size: size(cell_w, cell_h),
        });
    }

    caret_bounds
}

/// Pixel-snapped coordinate for a cell boundary so adjacent backgrounds and block elements share
/// identical edges without subpixel seams.
fn cell_edge(origin: Pixels, step: Pixels, index: usize) -> Pixels {
    px((f32::from(origin) + f32::from(step) * index as f32).round())
}

/// Returns whether `ch` is in the Unicode Block Elements block (`U+2580..=U+259F`).
fn is_block_element(ch: char) -> bool {
    ('\u{2580}'..='\u{259F}').contains(&ch)
}

/// Decomposes a Unicode Block Element (`U+2580..=U+259F`) into normalized rectangles
/// `(x0, y0, x1, y1)` in `[0.0, 1.0]` plus an opacity multiplier (for shade blocks `░▒▓`).
fn block_element_rects(ch: char) -> (Vec<(f32, f32, f32, f32)>, f32) {
    let mut rects = Vec::new();
    let alpha = match ch {
        '\u{2580}' => {
            // ▀ Upper half block
            rects.push((0.0, 0.0, 1.0, 0.5));
            1.0
        }
        '\u{2581}'..='\u{2588}' => {
            // ▁..█ Lower 1/8 .. Full block
            let eighths = (ch as u32 - 0x2580) as f32 / 8.0;
            rects.push((0.0, 1.0 - eighths, 1.0, 1.0));
            1.0
        }
        '\u{2589}'..='\u{258F}' => {
            // ▉..▏ Left 7/8 .. 1/8 block
            let eighths = (0x2590 - ch as u32) as f32 / 8.0;
            rects.push((0.0, 0.0, eighths, 1.0));
            1.0
        }
        '\u{2590}' => {
            // ▐ Right half block
            rects.push((0.5, 0.0, 1.0, 1.0));
            1.0
        }
        '\u{2591}' => {
            // ░ Light shade
            rects.push((0.0, 0.0, 1.0, 1.0));
            0.25
        }
        '\u{2592}' => {
            // ▒ Medium shade
            rects.push((0.0, 0.0, 1.0, 1.0));
            0.50
        }
        '\u{2593}' => {
            // ▓ Dark shade
            rects.push((0.0, 0.0, 1.0, 1.0));
            0.75
        }
        '\u{2594}' => {
            // ▔ Upper 1/8 block
            rects.push((0.0, 0.0, 1.0, 0.125));
            1.0
        }
        '\u{2595}' => {
            // ▕ Right 1/8 block
            rects.push((0.875, 0.0, 1.0, 1.0));
            1.0
        }
        '\u{2596}'..='\u{259F}' => {
            // Quadrant combinations (UL=1, UR=2, LL=4, LR=8)
            let mask: u8 = match ch {
                '\u{2596}' => 0b0100,                   // ▖ LL
                '\u{2597}' => 0b1000,                   // ▗ LR
                '\u{2598}' => 0b0001,                   // ▘ UL
                '\u{2599}' => 0b0001 | 0b0100 | 0b1000, // ▙ UL+LL+LR
                '\u{259A}' => 0b0001 | 0b1000,          // ▚ UL+LR
                '\u{259B}' => 0b0001 | 0b0010 | 0b0100, // ▛ UL+UR+LL
                '\u{259C}' => 0b0001 | 0b0010 | 0b1000, // ▜ UL+UR+LR
                '\u{259D}' => 0b0010,                   // ▝ UR
                '\u{259E}' => 0b0010 | 0b0100,          // ▞ UR+LL
                '\u{259F}' => 0b0010 | 0b0100 | 0b1000, // ▟ UR+LL+LR
                _ => 0,
            };
            if mask & 0b0001 != 0 {
                rects.push((0.0, 0.0, 0.5, 0.5));
            }
            if mask & 0b0010 != 0 {
                rects.push((0.5, 0.0, 1.0, 0.5));
            }
            if mask & 0b0100 != 0 {
                rects.push((0.0, 0.5, 0.5, 1.0));
            }
            if mask & 0b1000 != 0 {
                rects.push((0.5, 0.5, 1.0, 1.0));
            }
            1.0
        }
        _ => 1.0,
    };
    (rects, alpha)
}

#[allow(clippy::too_many_arguments)]
fn paint_block_element(
    window: &mut Window,
    x: Pixels,
    y: Pixels,
    w: Pixels,
    h: Pixels,
    ch: char,
    fg: Hsla,
) {
    let (rects, alpha) = block_element_rects(ch);
    let mut color = fg;
    color.a *= alpha;
    let bx = f32::from(x);
    let by = f32::from(y);
    let bw = f32::from(w);
    let bh = f32::from(h);
    for (rx0, ry0, rx1, ry1) in rects {
        let qx0 = (bx + bw * rx0).round();
        let qy0 = (by + bh * ry0).round();
        let qx1 = (bx + bw * rx1).round();
        let qy1 = (by + bh * ry1).round();
        if qx1 > qx0 && qy1 > qy0 {
            window.paint_quad(fill(
                Bounds {
                    origin: point(px(qx0), px(qy0)),
                    size: size(px(qx1 - qx0), px(qy1 - qy0)),
                },
                color,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_cell_bg(
    window: &mut Window,
    origin_x: Pixels,
    y: Pixels,
    cell_w: Pixels,
    cell_h: Pixels,
    start_col: usize,
    end_col: usize,
    bg: Hsla,
) {
    let x0 = cell_edge(origin_x, cell_w, start_col);
    let x1 = cell_edge(origin_x, cell_w, end_col);
    window.paint_quad(fill(
        Bounds {
            origin: point(x0, y),
            size: size(x1 - x0, cell_h),
        },
        bg,
    ));
}

fn make_text_run(len: usize, base_font: &Font, fg: Hsla, flags: Flags) -> TextRun {
    let mut font = base_font.clone();
    if flags.contains(Flags::BOLD) {
        font.weight = FontWeight::BOLD;
    }
    if flags.contains(Flags::ITALIC) {
        font.style = FontStyle::Italic;
    }
    let underline =
        if flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::UNDERCURL) {
            Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(fg),
                wavy: flags.contains(Flags::UNDERCURL),
            })
        } else {
            None
        };
    let strikethrough = flags
        .contains(Flags::STRIKEOUT)
        .then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(fg),
        });
    TextRun {
        len,
        font,
        color: fg,
        background_color: None,
        underline,
        strikethrough,
    }
}

fn resolve_ansi_color(color: AnsiColor, colors: TerminalThemeColors, is_fg: bool) -> Hsla {
    match color {
        AnsiColor::Spec(rgb_val) => rgb_to_hsla(rgb_val),
        AnsiColor::Named(named) => named_color_to_hsla(named, colors, is_fg),
        AnsiColor::Indexed(idx) => indexed_color_to_hsla(idx, colors),
    }
}

fn named_color_to_hsla(named: NamedColor, colors: TerminalThemeColors, is_fg: bool) -> Hsla {
    let dark = colors.is_dark;
    match named {
        NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground => {
            colors.fg
        }
        NamedColor::Background => colors.bg,
        NamedColor::Cursor => colors.accent,
        NamedColor::Black | NamedColor::DimBlack => {
            rgb(if dark { 0x1e2028 } else { 0x24292f }).into()
        }
        NamedColor::Red | NamedColor::DimRed => rgb(if dark { 0xe06c75 } else { 0xcf222e }).into(),
        NamedColor::Green | NamedColor::DimGreen => {
            rgb(if dark { 0x98c379 } else { 0x1a7f37 }).into()
        }
        NamedColor::Yellow | NamedColor::DimYellow => {
            rgb(if dark { 0xe5c07b } else { 0x9a6700 }).into()
        }
        NamedColor::Blue | NamedColor::DimBlue => {
            rgb(if dark { 0x61afef } else { 0x0969da }).into()
        }
        NamedColor::Magenta | NamedColor::DimMagenta => {
            rgb(if dark { 0xc678dd } else { 0x8250df }).into()
        }
        NamedColor::Cyan | NamedColor::DimCyan => {
            rgb(if dark { 0x56b6c2 } else { 0x1b7c83 }).into()
        }
        NamedColor::White | NamedColor::DimWhite => {
            rgb(if dark { 0xdcdfe4 } else { 0x57606a }).into()
        }
        NamedColor::BrightBlack => rgb(if dark { 0x5c6370 } else { 0x6e7781 }).into(),
        NamedColor::BrightRed => rgb(if dark { 0xff7b86 } else { 0xa40e26 }).into(),
        NamedColor::BrightGreen => rgb(if dark { 0xb5e890 } else { 0x2da44e }).into(),
        NamedColor::BrightYellow => rgb(if dark { 0xffd68a } else { 0xbf8700 }).into(),
        NamedColor::BrightBlue => rgb(if dark { 0x7cc4ff } else { 0x218bff }).into(),
        NamedColor::BrightMagenta => rgb(if dark { 0xd98ff0 } else { 0xa475f9 }).into(),
        NamedColor::BrightCyan => rgb(if dark { 0x6fd0dc } else { 0x3192aa }).into(),
        NamedColor::BrightWhite => rgb(if dark { 0xffffff } else { 0x1f2328 }).into(),
        #[allow(unreachable_patterns)]
        _ => {
            if is_fg {
                colors.fg
            } else {
                colors.bg
            }
        }
    }
}

fn indexed_color_to_hsla(idx: u8, colors: TerminalThemeColors) -> Hsla {
    match idx {
        0 => named_color_to_hsla(NamedColor::Black, colors, true),
        1 => named_color_to_hsla(NamedColor::Red, colors, true),
        2 => named_color_to_hsla(NamedColor::Green, colors, true),
        3 => named_color_to_hsla(NamedColor::Yellow, colors, true),
        4 => named_color_to_hsla(NamedColor::Blue, colors, true),
        5 => named_color_to_hsla(NamedColor::Magenta, colors, true),
        6 => named_color_to_hsla(NamedColor::Cyan, colors, true),
        7 => named_color_to_hsla(NamedColor::White, colors, true),
        8 => named_color_to_hsla(NamedColor::BrightBlack, colors, true),
        9 => named_color_to_hsla(NamedColor::BrightRed, colors, true),
        10 => named_color_to_hsla(NamedColor::BrightGreen, colors, true),
        11 => named_color_to_hsla(NamedColor::BrightYellow, colors, true),
        12 => named_color_to_hsla(NamedColor::BrightBlue, colors, true),
        13 => named_color_to_hsla(NamedColor::BrightMagenta, colors, true),
        14 => named_color_to_hsla(NamedColor::BrightCyan, colors, true),
        15 => named_color_to_hsla(NamedColor::BrightWhite, colors, true),
        16..=231 => {
            let v = idx - 16;
            let b = v % 6;
            let g = (v / 6) % 6;
            let r = v / 36;
            let level = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
            rgb_to_hsla(Rgb {
                r: level(r),
                g: level(g),
                b: level(b),
            })
        }
        232..=255 => {
            let gray = 8 + (idx - 232) * 10;
            rgb_to_hsla(Rgb {
                r: gray,
                g: gray,
                b: gray,
            })
        }
    }
}

fn rgb_to_hsla(c: Rgb) -> Hsla {
    let packed = ((c.r as u32) << 16) | ((c.g as u32) << 8) | (c.b as u32);
    rgb(packed).into()
}

fn hsla_to_rgb(color: Hsla) -> Rgb {
    let rgba = color.to_rgb();
    Rgb {
        r: (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        g: (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        b: (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

fn utf16_to_byte(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (byte_idx, ch) in text.char_indices() {
        if units >= utf16_offset {
            return byte_idx;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn byte_to_utf16(text: &str, byte_offset: usize) -> usize {
    text[..byte_offset.min(text.len())].encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn block_element_geometry_covers_half_full_shade_and_quadrant_blocks() {
        assert!(is_block_element('▀'));
        assert!(is_block_element('▄'));
        assert!(is_block_element('█'));
        assert!(!is_block_element('A'));

        let (upper, a_u) = block_element_rects('▀');
        assert_eq!(upper, vec![(0.0, 0.0, 1.0, 0.5)]);
        assert_eq!(a_u, 1.0);

        let (lower, a_l) = block_element_rects('▄');
        assert_eq!(lower, vec![(0.0, 0.5, 1.0, 1.0)]);
        assert_eq!(a_l, 1.0);

        let (full, a_f) = block_element_rects('█');
        assert_eq!(full, vec![(0.0, 0.0, 1.0, 1.0)]);
        assert_eq!(a_f, 1.0);

        let (shade, a_s) = block_element_rects('▒');
        assert_eq!(shade, vec![(0.0, 0.0, 1.0, 1.0)]);
        assert_eq!(a_s, 0.5);

        let (quad, a_q) = block_element_rects('▚');
        assert_eq!(quad, vec![(0.0, 0.0, 0.5, 0.5), (0.5, 0.5, 1.0, 1.0)]);
        assert_eq!(a_q, 1.0);
    }

    #[gpui::test]
    fn ime_composition_overlays_preedit_and_commits_utf8_to_pty(cx: &mut gpui::TestAppContext) {
        let sink = Arc::new(Mutex::new(Vec::<u8>::new()));
        let session = Arc::new(PtySession::headless_for_test(80, 24, Arc::clone(&sink)));
        session.feed_bytes(b"prompt> ");

        let theme = Theme::default();
        let (view, cx) = cx.add_window_view(|_window, cx| TerminalView::new(session, &theme, cx));
        cx.run_until_parked();

        // 1. IME preedit must NOT write to the PTY yet, and must expose marked_text_range.
        view.update_in(cx, |this, window, cx| {
            this.replace_and_mark_text_in_range(None, "さっきょく", Some(0..5), window, cx);
            assert_eq!(this.marked_text_range(window, cx), Some(0..5));
        });
        assert!(sink.lock().unwrap().is_empty());

        // 2. Committing Japanese text clears marked range and sends UTF-8 bytes to the PTY.
        view.update_in(cx, |this, window, cx| {
            this.replace_text_in_range(None, "作曲して", window, cx);
            assert_eq!(this.marked_text_range(window, cx), None);
        });
        assert_eq!(sink.lock().unwrap().as_slice(), "作曲して".as_bytes());
    }
}
