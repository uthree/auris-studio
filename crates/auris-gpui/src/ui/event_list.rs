//! The piano roll's event list: the clip in hand as a table, one row per event.
//!
//! The grid is the picture of a clip and this is its text — where each event falls (bar, tick
//! within the bar, and the step from the one above), what it is, how long it is held and how
//! hard. A row is a note or a point on one of the clip's curves, which is everything a clip
//! sends an instrument. Every cell but the step's is the same field the roll drags, so a value
//! typed here and a value dragged there are the same edit; the commands are
//! [`Session::clip_events`] and [`Session::edit_clip_event`], and this module only turns their
//! rows into text and text back into an [`EventEdit`](auris_session::EventEdit).
//!
//! Selecting a note's row selects that note in the roll and scrolls the grid to it, so the two
//! views are one selection seen twice. A double-click on a cell opens a field in the cell itself,
//! and Return there walks on to the same cell of the next row — the flow a list editor teaches.
//!
//! The table itself is Atelier's [`atelier::Table`]: its heading, its rows built only while on
//! screen, the stripe and tint of each event's family, the row being heard, the arrow keys, and
//! the spot every visible cell records so a field can open over it.

use auris_i18n::{Key, Language};
#[cfg(test)]
use auris_session::EventEdit;
use auris_session::prelude::*;
use auris_session::{ClipEvent, ClipEventKind, EventRef};

use atelier::{Column, RowMark, Table, TableCell, TableRow};
use gpui::{Pixels, SharedString, div, prelude::*, px};

use crate::app::AurisApp;
use crate::ui::inline_edit::InlinePlace;
use crate::ui::prompt::{Prompt, PromptTarget};

/// How wide the list is drawn.
///
/// Wide enough for the six columns at the interface's text size with the event's name in full,
/// and no wider: every pixel it takes is a pixel of grid the notes no longer have.
pub(crate) const EVENT_LIST_WIDTH: Pixels = px(370.0);

/// How tall one row is.
const ROW_HEIGHT: Pixels = px(18.0);

/// The table's id: its rows' and cells' selectors and its cells' spots start with it.
const TABLE_ID: &str = "event-list";

/// What the list remembers between frames.
#[derive(Default)]
pub(crate) struct EventListState {
    /// Where the list is scrolled to.
    pub scroll: gpui::UniformListScrollHandle,
    /// The row last clicked, when it is a curve point — a note's row is selected through the
    /// roll's own note selection, so the two never disagree about it.
    pub row: Option<EventRef>,
    /// The row playback last scrolled the list to, so it scrolls once per row it reaches
    /// rather than every frame — a hand scrolling the list during playback is left alone until
    /// the music moves on to another row.
    pub followed: Option<usize>,
}

/// The rows a list scrolled to `offset` shows in a viewport `height` tall, as a half-open range.
fn rows_in_view(offset: Pixels, height: Pixels) -> std::ops::Range<usize> {
    shared::rows_in_view(f32::from(offset), f32::from(height), f32::from(ROW_HEIGHT))
}

#[path = "event_list_ui.rs"]
mod shared;
pub use shared::EventColumn;
use shared::{cell_text, clip_time, follows_to, now_playing, parse_cell, row_cells};

impl EventColumn {
    /// The column as Atelier's table draws it: the numbers fixed and to the right, the event's
    /// name taking what is left.
    fn column(self, language: Language) -> Column {
        let column = Column::new(self.label().get(language));
        match self.width() {
            Some(width) => column.width(px(width)).end(),
            None => column.grow(1.0),
        }
    }
}

/// The spot key the table's cell at `row` and `column` records where it was painted under, so
/// its field opens in the cell.
fn cell_spot(row: usize, column: EventColumn) -> SharedString {
    Table::cell_key(
        TABLE_ID,
        TableCell {
            row,
            column: column.index(),
        },
    )
}

/// The family a row's event belongs to, which is what its colour says.
///
/// A list of a few hundred rows is read by scanning, and scanning wants the kinds apart before
/// the words are read: the way a list editor colours notes, the bend and each sort of
/// controller differently, so a stray sustain pedal or a volume ride among the notes stands out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum EventTint {
    /// A note.
    Note,
    /// The pitch bend.
    Bend,
    /// A controller that sets a level: volume (7) or expression (11).
    Level,
    /// A pedal: sustain, portamento, sostenuto, soft, legato, hold 2 (64 to 69).
    Pedal,
    /// Any other controller.
    Controller,
}

impl EventTint {
    /// The family `kind` belongs to.
    pub(crate) fn of(kind: ClipEventKind) -> Self {
        match kind {
            ClipEventKind::Note { .. } => EventTint::Note,
            ClipEventKind::Bend { .. } | ClipEventKind::Tension { .. } => EventTint::Bend,
            ClipEventKind::Controller { number: 7 | 11, .. } => EventTint::Level,
            ClipEventKind::Controller {
                number: 64..=69, ..
            } => EventTint::Pedal,
            ClipEventKind::Controller { .. } => EventTint::Controller,
        }
    }

    /// The theme's categorical colour the family's stripe is drawn in: one each, so a stray
    /// sustain pedal or a volume ride among the notes stands out on any theme, even one that
    /// draws every semantic colour from its accent.
    fn mark(self) -> RowMark {
        RowMark::Category(match self {
            EventTint::Note => 0,
            EventTint::Bend => 1,
            EventTint::Level => 2,
            EventTint::Pedal => 3,
            EventTint::Controller => 4,
        })
    }

    /// Whether the row's text is in its family's colour too. A note's is not: notes are most of
    /// any list, and the colour is what makes the rest stand out among them.
    fn tints_text(self) -> bool {
        self != EventTint::Note
    }
}

impl AurisApp {
    /// Shows or hides the roll's event list, and remembers it.
    pub(crate) fn toggle_event_list(&mut self) {
        self.panels.event_list = !self.panels.event_list;
        self.remember_layout();
    }

    /// The list's rows for `clip`, in the session's order.
    fn event_rows(&self, clip: ClipId) -> Vec<ClipEvent> {
        self.session.clip_events(clip).unwrap_or_default()
    }

    /// Opens a field over one cell, in place.
    pub(crate) fn open_event_prompt(&mut self, clip: ClipId, event: EventRef, column: EventColumn) {
        if !column.applies_to(event) {
            return;
        }
        let events = self.event_rows(clip);
        let Some(row) = events.iter().position(|each| each.event == event) else {
            return;
        };
        let Some(clip_start) = self.session.midi_clip(clip).map(|target| target.start) else {
            return;
        };
        let text = cell_text(&events, row, column, clip_start, &self.project().signatures);
        self.select_event(event);
        let title = format!("{} — {}", self.t(Key::EventList), self.t(column.label()));
        // The cell may be scrolled out of the list — Return walking past the bottom — so the
        // list is brought round to it; the field lands in the cell from the next frame on.
        self.event_list
            .scroll
            .scroll_to_item(row, gpui::ScrollStrategy::Bottom);
        self.open_prompt(
            Prompt::new(
                title,
                PromptTarget::Event {
                    clip,
                    event,
                    column,
                },
                text,
            )
            .inline(InlinePlace::Spot(cell_spot(row, column))),
        );
    }

    /// Applies what was typed into a cell, then walks the sheet on to the same cell of the next
    /// row that has one.
    pub(crate) fn commit_event_prompt(
        &mut self,
        clip: ClipId,
        event: EventRef,
        column: EventColumn,
        text: &str,
    ) -> Result<(), String> {
        let events = self.event_rows(clip);
        let row = events.iter().position(|each| each.event == event);
        let clip_start = self.session.midi_clip(clip).map(|target| target.start);
        let (Some(row), Some(clip_start)) = (row, clip_start) else {
            return Err(self.t(Key::EventListEmpty).to_string());
        };
        let Some(edit) = parse_cell(
            &events,
            row,
            column,
            text,
            clip_start,
            &self.project().signatures,
        ) else {
            return Err(self.t(column.hint(event)).to_string());
        };
        let landed = self
            .session
            .edit_clip_event(clip, event, edit)
            .map_err(|error| error.to_string())?;
        self.select_event(landed);
        self.walk_event_prompt(clip, landed, column);
        Ok(())
    }

    /// Opens the sheet on the same cell of the row after `event`, when a row after it has one.
    pub(crate) fn walk_event_prompt(&mut self, clip: ClipId, event: EventRef, column: EventColumn) {
        // The next row along in the list as it stands now, which a moved event has rejoined
        // wherever it now falls.
        let events = self.event_rows(clip);
        if let Some(next) = column.next_row(&events, event) {
            self.open_event_prompt(clip, events[next].event, column);
        }
    }

    /// Makes `event` the list's selected row, and the roll's selected note when it is one.
    fn select_event(&mut self, event: EventRef) {
        self.event_list.row = Some(event);
        self.selected_notes.clear();
        if let EventRef::Note(index) = event {
            self.selected_notes.insert(index);
        }
    }

    /// Scrolls the grid so the row's event is in view: its time, and a note's pitch.
    fn reveal_event(&mut self, clip: ClipId, event: &ClipEvent) {
        let Some(clip_start) = self.session.midi_clip(clip).map(|target| target.start) else {
            return;
        };
        let Some(bounds) = self.canvas.roll.get() else {
            return;
        };
        self.roll_timeline
            .scroll_to_reveal(clip_start + event.at, bounds.size.width);
        if let ClipEventKind::Note { pitch, .. } = event.kind {
            let top = self.pitch.y_to_pitch(px(0.0));
            let bottom = self.pitch.y_to_pitch(bounds.size.height);
            if pitch > top || pitch < bottom {
                self.pitch.center_on(pitch, bounds.size.height);
            }
        }
    }

    /// A click on a row, or an arrow key onto it: select it, or with Shift or the secondary
    /// modifier add it to (or take it from) the selection of notes.
    fn press_event_row(&mut self, clip: ClipId, row: usize, modifiers: gpui::Modifiers) {
        let Some(found) = self.event_rows(clip).into_iter().nth(row) else {
            return;
        };
        let event = found.event;
        let extend = modifiers.shift || modifiers.secondary();
        match (event, extend) {
            (EventRef::Note(index), true) => {
                self.event_list.row = Some(event);
                if !self.selected_notes.remove(&index) {
                    self.selected_notes.insert(index);
                }
            }
            _ => self.select_event(event),
        }
        self.reveal_event(clip, &found);
    }

    /// The rows the list showed when it was last laid out, as a half-open range.
    fn event_list_rows_in_view(&self) -> std::ops::Range<usize> {
        let handle = self.event_list.scroll.0.borrow();
        let base = &handle.base_handle;
        rows_in_view(base.offset().y, base.bounds().size.height)
    }

    /// The list itself: a heading row and the events of `clip` under it.
    pub(crate) fn render_event_list(
        &mut self,
        clip: ClipId,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme.clone();
        let language = self.language();
        let events = self.event_rows(clip);
        let (clip_start, clip_length) = self
            .session
            .midi_clip(clip)
            .map(|target| (target.start, target.length))
            .unwrap_or((Ticks::ZERO, Ticks::ZERO));
        let signatures = self.project().signatures.clone();
        let looped_to = self
            .session
            .midi_clip(clip)
            .filter(|target| target.is_looped())
            .map(|target| target.loop_end);
        let (sounding, cursor) = match self.is_playing() {
            true => clip_time(self.playhead_ticks(), clip_start, clip_length, looped_to)
                .map(|at| now_playing(&events, at))
                .unwrap_or_else(|| (vec![false; events.len()], None)),
            false => (vec![false; events.len()], None),
        };
        // Follow the music: once per row reached, and only far enough to bring it into view —
        // unless the list has been scrolled away from the row it was following, which leaves
        // it where the hand put it until the playing row is in sight again.
        if let Some(row) = cursor
            && cursor != self.event_list.followed
            && follows_to(
                self.event_list.followed,
                row,
                self.event_list_rows_in_view(),
            )
        {
            self.event_list
                .scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Bottom);
        }
        self.event_list.followed = cursor;
        let mut previous = clip_start;
        let refs: Vec<EventRef> = events.iter().map(|event| event.event).collect();
        let rows: Vec<TableRow> = events
            .iter()
            .zip(sounding)
            .map(|(event, sounding)| {
                let cells = row_cells(event, clip_start, previous, &signatures, language);
                previous = clip_start + event.at;
                let selected = match event.event {
                    EventRef::Note(index) => self.selected_notes.contains(&index),
                    curve => self.event_list.row == Some(curve),
                };
                let tint = EventTint::of(event.kind);
                let row = TableRow::new(cells)
                    .mark(tint.mark())
                    .active(sounding)
                    .faint(event.at >= clip_length)
                    .selected(selected);
                if tint.tints_text() { row.tinted() } else { row }
            })
            .collect();

        let table = Table::new(
            TABLE_ID,
            EventColumn::ALL.map(|column| column.column(language)),
            rows,
        )
        .row_height(ROW_HEIGHT)
        .track_scroll(&self.event_list.scroll)
        .spots(&self.canvas.spots)
        .empty(self.t(Key::EventListEmpty))
        .on_select(cx.listener(move |app, row: &usize, window, cx| {
            app.press_event_row(clip, *row, window.modifiers());
            cx.notify();
        }))
        .on_activate(cx.listener(move |app, cell: &TableCell, _, cx| {
            if let (Some(event), Some(column)) =
                (refs.get(cell.row), EventColumn::ALL.get(cell.column))
            {
                app.open_event_prompt(clip, *event, *column);
            }
            cx.notify();
        }));

        div()
            .id("event-list-panel")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(EVENT_LIST_WIDTH)
            .h_full()
            .bg(theme.surface)
            .border_r_1()
            .border_color(theme.border)
            .child(table)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{double_click, paint, with_a_clip};
    use gpui::TestAppContext;

    #[test]
    fn the_list_follows_playback_only_while_the_followed_row_is_in_sight() {
        // Eighteen pixels a row: scrolled down ten rows, a 90 px list shows rows 10 to 14.
        let view = rows_in_view(px(-180.0), px(90.0));
        assert_eq!(view, 10..15);
        assert!(
            follows_to(None, 40, view.clone()),
            "playback just reached the clip"
        );
        assert!(
            follows_to(Some(14), 15, view.clone()),
            "the music walked off the bottom"
        );
        assert!(
            !follows_to(Some(30), 31, view.clone()),
            "the list was scrolled away from the music"
        );
        assert!(
            follows_to(Some(9), 10, view),
            "and the music came back into sight"
        );
    }

    fn cell_at(
        cx: &mut gpui::VisualTestContext,
        row: usize,
        column: EventColumn,
    ) -> gpui::Point<Pixels> {
        let selector: &'static str =
            Box::leak(format!("{TABLE_ID}-cell-{row}-{}", column.index()).into_boxed_str());
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("no cell `{selector}` was drawn"))
            .center()
    }

    #[gpui::test]
    fn the_list_selects_with_the_roll_and_return_walks_down_a_column(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(480)))
                .unwrap();
            this.session
                .add_note(clip, Note::new(64, Ticks(960), Ticks(480)))
                .unwrap();
            this.session
                .set_curve_point(clip, ClipCurve::MODULATION, Ticks(480), 0.5);
            this.open_clip_in_editor(clip);
            this.panels.event_list = true;
        });
        paint(&app, cx);

        // The second note is the third row: the wheel point falls between the two notes.
        let at = cell_at(cx, 2, EventColumn::Event);
        cx.simulate_click(at, gpui::Modifiers::none());
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.selected_notes.iter().copied().collect::<Vec<_>>(), [1]);
        });

        let at = cell_at(cx, 0, EventColumn::Value);
        double_click(cx, at);
        paint(&app, cx);
        cx.simulate_input("90");
        cx.simulate_keystrokes("enter");
        paint(&app, cx);
        // Return walked on to the wheel point's value, and the field sits in the list, not
        // in a sheet over the window.
        let cell = cx
            .debug_bounds("event-list-cell-1-5")
            .expect("the wheel's value cell is drawn");
        cx.update(|window, cx| {
            let this = app.read(cx);
            let prompt = this.prompt.as_ref().expect("the walk opened the next cell");
            let field = this
                .inline_bounds(prompt, window)
                .expect("the field is in place");
            assert!(
                field.contains(&cell.center()),
                "the field {field:?} covers the cell {cell:?}"
            );
            assert_eq!(
                this.prompt.as_ref().and_then(|prompt| prompt.target()),
                Some(PromptTarget::Event {
                    clip,
                    event: EventRef::Curve {
                        curve: ClipCurve::MODULATION,
                        at: Ticks(480)
                    },
                    column: EventColumn::Value,
                })
            );
        });
        cx.simulate_input("127");
        cx.simulate_keystrokes("enter");
        paint(&app, cx);
        cx.simulate_keystrokes("escape");
        paint(&app, cx);

        app.update(cx, |this, _| {
            let target = this.session.midi_clip(clip).unwrap();
            assert_eq!((target.notes[0].velocity * 127.0).round() as u8, 90);
            assert_eq!(target.curve(ClipCurve::MODULATION)[0].value, 1.0);
            assert!(this.prompt.is_none());
            // Each Return was one step.
            this.session.undo();
            let target = this.session.midi_clip(clip).unwrap();
            assert_eq!(target.curve(ClipCurve::MODULATION)[0].value, 0.5);
            assert_eq!((target.notes[0].velocity * 127.0).round() as u8, 90);
        });
    }

    #[gpui::test]
    fn a_column_a_row_does_not_have_opens_no_sheet(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.session
                .set_curve_point(clip, ClipCurve::Bend, Ticks::ZERO, 1.0);
            this.open_clip_in_editor(clip);
            this.panels.event_list = true;
        });
        paint(&app, cx);
        let at = cell_at(cx, 0, EventColumn::Gate);
        double_click(cx, at);
        paint(&app, cx);
        app.read_with(cx, |this, _| assert!(this.prompt.is_none()));
    }

    const BAR: i64 = 3840;

    #[test]
    fn advancing_uses_the_landed_row_and_skips_cells_without_a_gate_or_pitch() {
        let events = [note(1, 10, 61), wheel(20), note(0, 30, 60)];
        for col in [EventColumn::Gate, EventColumn::Event] {
            assert_eq!(col.next_row(&events, EventRef::Note(1)), Some(2));
        }
        assert_eq!(
            EventColumn::Value.next_row(&events, EventRef::Note(1)),
            Some(1)
        );
        assert_eq!(
            EventColumn::Value.next_row(&events, EventRef::Note(0)),
            None
        );
        assert_eq!(EventColumn::Tick.next_row(&events, EventRef::Note(9)), None);
    }

    fn note(index: usize, at: i64, pitch: u8) -> ClipEvent {
        ClipEvent {
            at: Ticks(at),
            event: EventRef::Note(index),
            kind: ClipEventKind::Note {
                pitch,
                velocity: 100,
                gate: Ticks(480),
            },
        }
    }

    fn wheel(at: i64) -> ClipEvent {
        ClipEvent {
            at: Ticks(at),
            event: EventRef::Curve {
                curve: ClipCurve::MODULATION,
                at: Ticks(at),
            },
            kind: ClipEventKind::Controller {
                number: 1,
                value: 64,
            },
        }
    }

    fn four_four() -> SignatureMap {
        SignatureMap::constant(TimeSignature::new(4, 4))
    }

    #[test]
    fn a_row_reads_bar_tick_step_and_what_it_is_in_song_time() {
        // A clip starting on bar 2, its event a beat and a half in.
        let event = note(0, 1440, 60);
        let cells = row_cells(
            &event,
            Ticks(BAR),
            Ticks(BAR),
            &four_four(),
            Language::English,
        );
        assert_eq!(
            cells,
            ["2", "1440", "1440", "C4", "480", "100"].map(String::from)
        );

        let cells = row_cells(
            &wheel(0),
            Ticks::ZERO,
            Ticks::ZERO,
            &four_four(),
            Language::English,
        );
        assert_eq!(cells[3], "CC#1 Modulation");
        assert_eq!(cells[4], "", "a controller has no gate");
    }

    #[test]
    fn each_family_of_event_has_its_own_colour() {
        let controller = |number| ClipEventKind::Controller { number, value: 0 };
        assert_eq!(EventTint::of(note(0, 0, 60).kind), EventTint::Note);
        assert_eq!(
            EventTint::of(ClipEventKind::Bend { semitones: 0.0 }),
            EventTint::Bend
        );
        assert_eq!(EventTint::of(controller(7)), EventTint::Level);
        assert_eq!(EventTint::of(controller(11)), EventTint::Level);
        assert_eq!(EventTint::of(controller(64)), EventTint::Pedal);
        assert_eq!(EventTint::of(controller(1)), EventTint::Controller);
        assert_eq!(EventTint::of(controller(74)), EventTint::Controller);
        // Each family has a stripe of its own, and only the notes keep the text colour.
        let tints = [
            EventTint::Note,
            EventTint::Bend,
            EventTint::Level,
            EventTint::Pedal,
            EventTint::Controller,
        ];
        for (i, a) in tints.iter().enumerate() {
            for b in &tints[i + 1..] {
                assert_ne!(a.mark(), b.mark(), "{a:?} and {b:?}");
            }
        }
        assert!(!EventTint::Note.tints_text());
        assert!(EventTint::Pedal.tints_text());
    }

    #[test]
    fn what_is_heard_is_the_held_notes_and_the_curve_point_in_force() {
        // A note held across the wheel's two points, and a second note after.
        let events = [note(0, 0, 60), wheel(240), wheel(720), note(1, 960, 64)];
        let (sounding, cursor) = now_playing(&events, Ticks(300));
        assert_eq!(sounding, [true, true, false, false]);
        assert_eq!(cursor, Some(1));
        // Past the first note's end, the wheel's later point has taken over.
        let (sounding, cursor) = now_playing(&events, Ticks(800));
        assert_eq!(sounding, [false, false, true, false]);
        assert_eq!(cursor, Some(2));
        let (sounding, cursor) = now_playing(&events, Ticks(960));
        assert_eq!(sounding, [false, false, true, true]);
        assert_eq!(cursor, Some(3));
    }

    #[test]
    fn a_looping_clip_is_read_back_onto_its_first_pass() {
        let (start, length) = (Ticks(BAR), Ticks(BAR));
        assert_eq!(clip_time(Ticks(0), start, length, None), None);
        assert_eq!(
            clip_time(Ticks(BAR + 10), start, length, None),
            Some(Ticks(10))
        );
        assert_eq!(clip_time(Ticks(2 * BAR + 10), start, length, None), None);
        assert_eq!(
            clip_time(Ticks(3 * BAR + 10), start, length, Some(Ticks(4 * BAR))),
            Some(Ticks(10))
        );
    }

    #[test]
    fn the_bend_reads_in_signed_semitones() {
        let bend = ClipEvent {
            at: Ticks::ZERO,
            event: EventRef::Curve {
                curve: ClipCurve::Bend,
                at: Ticks::ZERO,
            },
            kind: ClipEventKind::Bend { semitones: 2.0 },
        };
        let cells = row_cells(
            &bend,
            Ticks::ZERO,
            Ticks::ZERO,
            &four_four(),
            Language::Japanese,
        );
        assert_eq!(cells[3], "ピッチベンド");
        assert_eq!(cells[5], "+2.00");
    }

    #[test]
    fn typed_places_land_in_clip_time() {
        let events = [note(0, 0, 60), note(1, 1440, 64)];
        let start = Ticks(BAR);
        let parse = |column, text| parse_cell(&events, 1, column, text, start, &four_four());
        // Bar 3 keeps the tick within the bar: one bar later than it was.
        assert_eq!(
            parse(EventColumn::Measure, "3"),
            Some(EventEdit::Position(Ticks(BAR + 1440)))
        );
        assert_eq!(
            parse(EventColumn::Tick, "960"),
            Some(EventEdit::Position(Ticks(960)))
        );
        // A step is measured from the row above.
        assert_eq!(
            parse(EventColumn::Step, "240"),
            Some(EventEdit::Position(Ticks(240)))
        );
        assert_eq!(parse(EventColumn::Measure, "0"), None);
        assert_eq!(parse(EventColumn::Tick, "-1"), None);
    }

    #[test]
    fn typed_values_are_read_in_the_rows_own_units_and_refused_out_of_range() {
        let events = [note(0, 0, 60), wheel(0)];
        let parse =
            |row, column, text| parse_cell(&events, row, column, text, Ticks::ZERO, &four_four());
        assert_eq!(
            parse(0, EventColumn::Event, "F#3"),
            Some(EventEdit::Pitch(54))
        );
        assert_eq!(
            parse(0, EventColumn::Event, "72"),
            Some(EventEdit::Pitch(72))
        );
        assert_eq!(
            parse(0, EventColumn::Gate, "120"),
            Some(EventEdit::Gate(Ticks(120)))
        );
        assert_eq!(parse(0, EventColumn::Gate, "0"), None);
        assert_eq!(
            parse(0, EventColumn::Value, "127"),
            Some(EventEdit::Value(127.0))
        );
        assert_eq!(
            parse(0, EventColumn::Value, "0"),
            None,
            "velocity 0 is note-off"
        );
        assert_eq!(
            parse(1, EventColumn::Value, "0"),
            Some(EventEdit::Value(0.0))
        );
        assert_eq!(parse(1, EventColumn::Value, "128"), None);
        assert_eq!(
            parse(1, EventColumn::Gate, "120"),
            None,
            "no gate on a controller"
        );
        assert_eq!(parse(1, EventColumn::Event, "C4"), None);
    }
}
