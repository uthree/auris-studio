//! MIDI event table presentation and native editor input shared by both frontends.

use auris_i18n::controller::controller_name;
use auris_i18n::{Key, Language};
use auris_session::prelude::*;
use auris_session::{ClipEvent, ClipEventKind, EventEdit, EventRef, parse_root_note};

/// One column of the list.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EventColumn {
    /// The bar the event falls in, from 1.
    Measure,
    /// Ticks from the start of that bar.
    Tick,
    /// Ticks after the event in the row above.
    Step,
    /// What the event is: a note's name, or which controller.
    Event,
    /// How long a note is held.
    Gate,
    /// A note's velocity, a controller's value, or the bend in semitones.
    Value,
}

impl EventColumn {
    /// Every column, left to right.
    pub const ALL: [EventColumn; 6] = [
        EventColumn::Measure,
        EventColumn::Tick,
        EventColumn::Step,
        EventColumn::Event,
        EventColumn::Gate,
        EventColumn::Value,
    ];

    /// The column's heading.
    pub fn label(self) -> Key {
        match self {
            EventColumn::Measure => Key::EventListMeasure,
            EventColumn::Tick => Key::EventListTick,
            EventColumn::Step => Key::EventListStep,
            EventColumn::Event => Key::EventListEvent,
            EventColumn::Gate => Key::EventListGate,
            EventColumn::Value => Key::EventListValue,
        }
    }

    /// How wide the column is drawn, or `None` for the one that takes what is left.
    pub(super) fn width(self) -> Option<f32> {
        match self {
            EventColumn::Measure => Some(40.0),
            EventColumn::Tick | EventColumn::Step | EventColumn::Gate => Some(46.0),
            EventColumn::Event => None,
            EventColumn::Value => Some(58.0),
        }
    }

    /// The column's place in [`EventColumn::ALL`], which is the table's column index.
    pub fn index(self) -> usize {
        EventColumn::ALL
            .iter()
            .position(|each| *each == self)
            .unwrap_or(0)
    }

    /// Whether a row of this kind has the column at all.
    ///
    /// A curve point has a place and a value and nothing else: no key to put it on and no
    /// length to hold it for.
    pub fn applies_to(self, event: EventRef) -> bool {
        match self {
            EventColumn::Event | EventColumn::Gate => matches!(event, EventRef::Note(_)),
            _ => true,
        }
    }

    /// Continue down this column in the order after an edit, skipping inapplicable cells.
    pub(super) fn next_row(self, events: &[ClipEvent], landed: EventRef) -> Option<usize> {
        let at = events.iter().position(|row| row.event == landed)?;
        (at + 1..events.len()).find(|&i| self.applies_to(events[i].event))
    }

    /// The line under the sheet's field saying what it takes.
    pub fn hint(self, event: EventRef) -> Key {
        match self {
            EventColumn::Measure => Key::HintEventMeasure,
            EventColumn::Tick => Key::HintEventTick,
            EventColumn::Step => Key::HintEventStep,
            EventColumn::Event => Key::HintEventPitch,
            EventColumn::Gate => Key::HintEventGate,
            EventColumn::Value => match event {
                EventRef::Note(_) => Key::HintEventVelocity,
                EventRef::Curve {
                    curve: ClipCurve::Bend,
                    ..
                } => Key::HintEventBend,
                EventRef::Curve {
                    curve: ClipCurve::Tension,
                    ..
                } => Key::HintEventTension,
                EventRef::Curve { .. } => Key::HintEventController,
            },
        }
    }
}

/// Where an event falls in the song, as the list reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Place {
    /// The bar, from 1.
    bar: u32,
    /// Ticks from the start of that bar.
    tick: i64,
}

fn place(signatures: &SignatureMap, at: Ticks) -> Place {
    Place {
        bar: signatures.bar_of(at),
        tick: (at - signatures.bar_floor(at)).raw(),
    }
}

/// What a row's event column says.
pub(super) fn event_name(kind: ClipEventKind, language: Language) -> String {
    match kind {
        ClipEventKind::Note { pitch, .. } => midi_name(i32::from(pitch)),
        ClipEventKind::Controller { number, .. } => match controller_name(number, language) {
            Some(name) => format!("CC#{number} {name}"),
            None => format!("CC#{number}"),
        },
        ClipEventKind::Bend { .. } => Key::CmdShowBendLane.get(language).to_string(),
        ClipEventKind::Tension { .. } => Key::TensionLane.get(language).to_string(),
    }
}

/// Song position and step as displayed in the first three columns.
pub(super) fn row_position(
    event: &ClipEvent,
    clip_start: Ticks,
    previous: Ticks,
    signatures: &SignatureMap,
) -> [i64; 3] {
    let at = clip_start + event.at;
    let Place { bar, tick } = place(signatures, at);
    [i64::from(bar), tick, (at - previous).raw()]
}

/// Every cell of one row, as text, in [`EventColumn::ALL`] order.
///
/// `previous` is where the row above falls, in song time, or the clip's start for the first
/// row: a step is always measured from something, and the clip's beginning is what the first
/// event is late by.
pub(super) fn row_cells(
    event: &ClipEvent,
    clip_start: Ticks,
    previous: Ticks,
    signatures: &SignatureMap,
    language: Language,
) -> [String; 6] {
    let [bar, tick, step] = row_position(event, clip_start, previous, signatures);
    let (gate, value) = match event.kind {
        ClipEventKind::Note { gate, velocity, .. } => {
            (gate.raw().to_string(), velocity.to_string())
        }
        ClipEventKind::Controller { value, .. } => (String::new(), value.to_string()),
        ClipEventKind::Bend { semitones } => (String::new(), format!("{semitones:+.2}")),
        ClipEventKind::Tension { value } => (String::new(), format!("{value:+.2}")),
    };
    [
        bar.to_string(),
        tick.to_string(),
        step.to_string(),
        event_name(event.kind, language),
        gate,
        value,
    ]
}

/// What the sheet opens holding for one cell.
pub(super) fn cell_text(
    events: &[ClipEvent],
    row: usize,
    column: EventColumn,
    clip_start: Ticks,
    signatures: &SignatureMap,
) -> String {
    let previous = row
        .checked_sub(1)
        .map_or(clip_start, |above| clip_start + events[above].at);
    let cells = row_cells(
        &events[row],
        clip_start,
        previous,
        signatures,
        Language::English,
    );
    let index = column.index();
    match (column, events[row].kind) {
        // The name for reading; a number is as good for typing and the parser takes either.
        (EventColumn::Event, ClipEventKind::Note { pitch, .. }) => midi_name(i32::from(pitch)),
        _ => cells[index].clone(),
    }
}

/// Reads what was typed into one cell of the row at `row` as an edit, or `None` when it is not
/// something that cell can hold.
///
/// Out-of-range numbers are refused rather than clamped: the sheet says what the range is, and
/// a typo of 1270 for 127 is better caught than quietly turned into the loudest note there is.
pub(super) fn parse_cell(
    events: &[ClipEvent],
    row: usize,
    column: EventColumn,
    text: &str,
    clip_start: Ticks,
    signatures: &SignatureMap,
) -> Option<EventEdit> {
    let event = events.get(row)?;
    if !column.applies_to(event.event) {
        return None;
    }
    let text = text.trim();
    let at = clip_start + event.at;
    let whole = || text.parse::<i64>().ok();
    Some(match column {
        EventColumn::Measure => {
            let bar = text.parse::<u32>().ok().filter(|bar| *bar >= 1)?;
            let into = at - signatures.bar_floor(at);
            EventEdit::Position(signatures.bar_start(bar) + into - clip_start)
        }
        EventColumn::Tick => {
            let tick = whole().filter(|tick| *tick >= 0)?;
            EventEdit::Position(signatures.bar_floor(at) + Ticks(tick) - clip_start)
        }
        EventColumn::Step => {
            let step = whole().filter(|step| *step >= 0)?;
            let previous = row
                .checked_sub(1)
                .map_or(Ticks::ZERO, |above| events[above].at);
            EventEdit::Position(previous + Ticks(step))
        }
        EventColumn::Event => EventEdit::Pitch(parse_root_note(text)?),
        EventColumn::Gate => EventEdit::Gate(Ticks(whole().filter(|gate| *gate >= 1)?)),
        EventColumn::Value => {
            let value = text.parse::<f32>().ok().filter(|value| value.is_finite())?;
            let (low, high) = match event.kind {
                ClipEventKind::Note { .. } => (1.0, 127.0),
                ClipEventKind::Controller { .. } => (0.0, 127.0),
                ClipEventKind::Bend { .. } => (-BEND_LIMIT, BEND_LIMIT),
                ClipEventKind::Tension { .. } => (-TENSION_LIMIT, TENSION_LIMIT),
            };
            EventEdit::Value((low..=high).contains(&value).then_some(value)?)
        }
    })
}

/// Highlight sustained notes and the current event in the table.
pub(super) fn now_playing(events: &[ClipEvent], at: Ticks) -> (Vec<bool>, Option<usize>) {
    let mut sounding = vec![false; events.len()];
    let mut in_force: Vec<(ClipCurve, usize)> = Vec::new();
    let mut cursor = None;
    for (index, event) in events.iter().enumerate() {
        if event.at > at {
            continue;
        }
        cursor = Some(index);
        match (event.event, event.kind) {
            (_, ClipEventKind::Note { gate, .. }) => sounding[index] = at < event.at + gate,
            (EventRef::Curve { curve, .. }, _) => {
                match in_force.iter_mut().find(|(each, _)| *each == curve) {
                    Some(held) => held.1 = index,
                    None => in_force.push((curve, index)),
                }
            }
            _ => {}
        }
    }
    for (_, index) in in_force {
        sounding[index] = true;
    }
    (sounding, cursor)
}

/// Where in the clip's own time the playhead is, when it is inside the clip.
///
/// A looping clip repeats its content up to its loop end, so the playhead on the third pass is
/// read back onto the first: that is the pass the list shows.
pub(super) fn clip_time(
    playhead: Ticks,
    start: Ticks,
    length: Ticks,
    looped_to: Option<Ticks>,
) -> Option<Ticks> {
    let into = playhead - start;
    let end = looped_to.unwrap_or(length).max(length);
    if into < Ticks::ZERO || into >= end || length <= Ticks::ZERO {
        return None;
    }
    Some(Ticks(into.raw() % length.raw()))
}

/// The visible rows for a table with a fixed row height.
pub(super) fn rows_in_view(offset: f32, height: f32, row_height: f32) -> std::ops::Range<usize> {
    let top = (-offset / row_height).max(0.0);
    let bottom = top + height / row_height;
    top.floor() as usize..bottom.ceil() as usize
}

/// Whether playback reaching `row` should scroll the list to it.
///
/// Always when nothing has been followed yet — playback has just reached the clip. After that
/// only while the row last followed, or the new one, is in `in_view`: a hand that scrolled the
/// list away from the music is looking at something else and is left to it.
pub(super) fn follows_to(
    followed: Option<usize>,
    row: usize,
    in_view: std::ops::Range<usize>,
) -> bool {
    match followed {
        None => true,
        Some(previous) => in_view.contains(&previous) || in_view.contains(&row),
    }
}
