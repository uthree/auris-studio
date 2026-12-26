//! Timeline labels use the desktop canvas font and the available pane width.

/// Drum pages use the current kit or filter order, never a MIDI pitch offset.
#[derive(Clone, Copy, Default)]
pub(super) struct DrumZoom(pub(super) bool);

impl DrumZoom {
    pub(super) fn size(self) -> usize {
        if self.0 { 6 } else { 12 }
    }

    pub(super) fn page(self, index: usize) -> usize {
        index / self.size()
    }

    pub(super) fn toggle(self, page: usize, selection: Option<usize>) -> (Self, usize) {
        let anchor = selection
            .filter(|i| self.page(*i) == page)
            .unwrap_or(page * self.size());
        let next = Self(!self.0);
        (next, next.page(anchor))
    }
}

#[test]
fn drum_zoom_preserves_the_visible_selection_or_first_lane() {
    let normal = DrumZoom::default();
    for index in 0..128 {
        let page = normal.page(index);
        let (zoom, focused) = normal.toggle(page, Some(index));
        assert_eq!(focused, index / 6);
        assert_eq!(zoom.toggle(focused, Some(index)).1, page);
        assert_eq!(zoom.toggle(focused, None).1, page);
    }
    assert_eq!(normal.toggle(2, Some(5)).1, 4);
    assert_eq!(normal.toggle(10, None).1, 20);
}

/// A melodic page follows MIDI key order, including the short final octave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PitchPage {
    Full,
    Lower,
    Upper,
}

impl PitchPage {
    pub(super) fn for_pitch(pitch: u8) -> Self {
        let split = if pitch >= 120 { 4 } else { 6 };
        if pitch % 12 < split {
            Self::Lower
        } else {
            Self::Upper
        }
    }

    pub(super) fn includes(self, pitch: u8) -> bool {
        self == Self::Full || self == Self::for_pitch(pitch)
    }

    pub(super) fn step(self, octave: i8, up: bool) -> (i8, Self) {
        match (self, up) {
            (Self::Lower, true) => (octave, Self::Upper),
            (Self::Upper, false) => (octave, Self::Lower),
            (Self::Upper, true) => (octave + 1, Self::Lower),
            (Self::Lower, false) => (octave - 1, Self::Upper),
            (Self::Full, _) => (octave + if up { 1 } else { -1 }, self),
        }
    }
}

#[test]
fn zoom_pages_cover_every_midi_key_once_in_both_directions() {
    use PitchPage::*;
    let mut at = (-1, Lower);
    let mut visited = Vec::new();
    while at.0 <= 9 {
        let start = ((at.0 + 1) * 12) as u8;
        let pitches = (start..=(start + 11).min(127)).filter(|p| at.1.includes(*p));
        visited.extend(pitches);
        let next = at.1.step(at.0, true);
        assert_eq!(next.1.step(next.0, false), at);
        at = next;
    }
    assert_eq!(visited, (0..=127).collect::<Vec<u8>>());
    assert_eq!(Full.step(4, false), (3, Full));
    assert_eq!(Full.step(4, true), (5, Full));
    assert!(Full.includes(127) && Lower.includes(123) && Upper.includes(124));
}

/// Keep the track header, clip painting and drag hit testing on the same row geometry.
pub(super) fn track_layout(pane: f32, rem: f32) -> (f32, f32, bool) {
    let scale = (rem / 16.).clamp(1., 2.);
    let width = (pane * 0.34)
        .clamp(128., 272. * scale)
        .min(pane.max(0.) * 0.44);
    let stacked = width < 112. + 124. * scale;
    let height = 24. + 48. * scale + if stacked { 48. } else { 44. };
    (width, height, stacked)
}

#[test]
fn tracks_leave_room_for_clips_and_stack_touch_controls_on_phones() {
    for rem in [16., 24., 32.] {
        for pane in [280., 360., 600., 840., 1280.] {
            let (header, row, stacked) = track_layout(pane, rem);
            assert!(header >= 112. && header <= pane * 0.44);
            assert!(row >= if stacked { 120. } else { 116. });
        }
    }
    assert!(track_layout(360., 16.).2);
    assert!(!track_layout(840., 16.).2);
    assert!(track_layout(840., 24.).2);
}

/// Grow the common track gutter with text while leaving room to edit in split view.
pub(super) fn track_gutter(pane: f32, rem: f32) -> f32 {
    (76. * (rem / 16.).clamp(1., 1.5)).min((pane * 0.30).max(0.))
}

/// Size the piano, custom tuning or drum gutter after reserving compact controls.
pub(super) fn keyboard_gutter(base: f32, pane: f32, rem: f32) -> f32 {
    (base * (rem / 16.).clamp(1., 2.)).min((pane * 0.35).max(0.))
}

#[cfg(test)]
#[test]
fn keyboard_gutter_scales_but_preserves_note_space() {
    assert_eq!(keyboard_gutter(39., 680., 16.), 39.);
    assert_eq!(keyboard_gutter(39., 680., 24.), 58.5);
    assert_eq!(keyboard_gutter(78., 680., 32.), 156.);
    assert_eq!(keyboard_gutter(93., 240., 32.), 84.);
}

/// Move long headings above the plot so the time axis stays aligned with adjacent tracks.
#[cfg(any(test, target_os = "android"))]
pub(super) fn spectrum_header_above(gutter: f32, title: f32, scale: f32) -> bool {
    title.max(scale) + 4. > gutter
}

#[cfg(test)]
#[test]
fn split_panes_keep_chart_space_and_move_long_labels_above() {
    assert_eq!(track_gutter(420., 16.), 76.);
    assert_eq!(track_gutter(800., 32.), 114.);
    assert!((track_gutter(300., 24.) - 90.).abs() < 0.001);
    assert!(!spectrum_header_above(76., 72., 60.));
    assert!(spectrum_header_above(76., 73., 60.));
    assert!(spectrum_header_above(76., 55., 80.));
}

/// Adaptive ruler label stride matching `atelier::timeline::label_every`.
fn ruler_label_every(bar_width: f32) -> u32 {
    if bar_width >= 44. {
        1
    } else if bar_width >= 12. {
        4
    } else {
        16
    }
}

use auris_session::prelude::{SignatureSpan, Ticks, TimeSignature};

/// Sample each meter separately, even when a change falls between overview grid lines.
fn marks(
    spans: &[SignatureSpan],
    start: Ticks,
    end: Ticks,
    width: f32,
) -> Vec<(f32, u32, Option<TimeSignature>)> {
    let mut result = Vec::new();
    if width <= 0. || start >= end {
        return result;
    }
    let unit = width / (end - start).raw() as f32;
    for span in spans {
        let stop = span.end.unwrap_or(end).min(end);
        if span.start >= stop || start >= stop {
            continue;
        }
        let bar = span.signature.ticks_per_bar().raw().max(1);
        let pixels = unit * bar as f32;
        // Bound work on whole-song overviews independently of project length.
        let every = i64::from(ruler_label_every(pixels)).max((12. / pixels).ceil() as i64);
        let from = (start.max(span.start) - span.start).raw();
        let last = (stop - span.start).raw() - 1;
        let first = from / bar;
        let mut index = first - first % every;
        while index <= last / bar {
            let offset = index * bar;
            if offset >= from {
                let x = (span.start + Ticks(offset) - start).raw() as f32 * unit;
                let number = span.first_bar.saturating_add(index as u32);
                result.push((
                    x,
                    number,
                    (index == 0 && number > 1).then_some(span.signature),
                ));
            }
            let Some(next) = index.checked_add(every) else {
                break;
            };
            index = next;
        }
    }
    result
}

#[test]
fn meter_changes_survive_overview_and_partial_bars() {
    use auris_session::prelude::{SignatureMap, SignaturePoint};
    let four = TimeSignature::new(4, 4);
    let three = TimeSignature::new(3, 4);
    let change = Ticks(four.ticks_per_bar().raw() * 3);
    let spans = SignatureMap::from_points(vec![
        SignaturePoint {
            tick: Ticks::ZERO,
            signature: four,
        },
        SignaturePoint {
            tick: change,
            signature: three,
        },
    ])
    .spans();
    let end = change + Ticks(three.ticks_per_bar().raw() * 10000);
    let overview = marks(&spans, Ticks::ZERO, end, 320.);
    assert!(overview.len() < 32);
    assert_eq!(overview[1].1, 4);
    assert_eq!(overview[1].2, Some(three));
    let partial = marks(
        &spans,
        change - Ticks(1),
        change + three.ticks_per_bar(),
        400.,
    );
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].2, Some(three));
    assert!(
        marks(
            &spans,
            change + Ticks(1),
            change + three.ticks_per_bar(),
            200.
        )
        .is_empty()
    );
    assert!(
        marks(&spans, Ticks::ZERO, change, 200.)
            .iter()
            .all(|m| m.2.is_none())
    );
}

#[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
pub(super) fn paint_bars(
    window: &mut crate::gpui::Window,
    cx: &mut crate::gpui::App,
    area: crate::gpui::Bounds<crate::gpui::Pixels>,
    spans: &[SignatureSpan],
    start: Ticks,
    end: Ticks,
) {
    use super::canvas_text::{LINE_HEIGHT, label, measure_label};
    use crate::gpui::{point, px, rgb};
    use crate::gpui_roll::palette;
    let font = (window.rem_size() * 0.75).min((area.size.height - px(2.)) * (1. / LINE_HEIGHT));
    let y = area.origin.y + (area.size.height - font * LINE_HEIGHT) * 0.5;
    let width = f32::from(area.size.width);
    let bars = marks(spans, start, end, width);
    let mut changes = bars.iter().filter(|m| m.2.is_some()).peekable();
    let mut free = 0.;
    let color = window.text_style().color;
    for &(left, bar, meter) in &bars {
        if meter.is_some() {
            changes.next();
        }
        let x = left + 4.;
        if x < free {
            continue;
        }
        let edge = changes.peek().map_or(width, |m| m.0);
        let number: crate::gpui::SharedString = bar.to_string().into();
        let size = f32::from(measure_label(window, number.clone(), font));
        let origin = point(area.origin.x + px(x), y);
        if let Some(signature) = meter {
            let text: crate::gpui::SharedString = signature.to_string().into();
            let w = f32::from(measure_label(window, text.clone(), font));
            let mut at = x;
            if fits(x, size + 4. + w, free, edge) {
                label(window, cx, origin, number.clone(), font, color);
                at += size + 4.;
            }
            if fits(at, w, free, edge) {
                label(
                    window,
                    cx,
                    point(area.origin.x + px(at), y),
                    text,
                    font,
                    rgb(palette().accent_text).into(),
                );
                free = at + w + 4.;
                continue;
            }
        }
        if fits(x, size, free, edge) {
            label(window, cx, origin, number.clone(), font, color);
            free = x + size + 4.;
        }
    }
}

fn fits(start: f32, width: f32, next_free: f32, edge: f32) -> bool {
    start >= next_free && start + width + 4.0 <= edge
}

#[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
pub(super) fn paint(
    window: &mut crate::gpui::Window,
    cx: &mut crate::gpui::App,
    area: crate::gpui::Bounds<crate::gpui::Pixels>,
    labels: impl Iterator<Item = (f32, f32, u32)>,
) {
    use super::canvas_text::{LINE_HEIGHT, label, measure_label};
    use crate::gpui::{point, px};
    let font = (window.rem_size() * 0.75).min((area.size.height - px(2.)) * (1.0 / LINE_HEIGHT));
    let y = area.origin.y + (area.size.height - font * LINE_HEIGHT) * 0.5;
    let width = f32::from(area.size.width);
    let mut next_free = 0.;
    let color = window.text_style().color;
    for (fraction, limit, number) in labels {
        let x = fraction * width + 4.;
        if fraction < 0. || x < next_free || fraction >= 1. {
            continue;
        }
        let text: crate::gpui::SharedString = number.to_string().into();
        let size = f32::from(measure_label(window, text.clone(), font));
        if fits(x, size, next_free, width * limit.min(1.)) {
            label(
                window,
                cx,
                point(area.origin.x + px(x), y),
                text,
                font,
                color,
            );
            next_free = x + size + 8.;
        }
    }
}

#[cfg(test)]
#[test]
fn measured_labels_respect_neighbors_and_cell_edges() {
    assert!(fits(4., 12., 0., 20.));
    assert!(!fits(4., 18., 0., 20.));
    assert!(!fits(20., 12., 24., 100.));
    assert!(fits(24., 12., 24., 100.));
    assert!(!fits(90., 12., 24., 100.));
}

/// First row and count in display order, descending for pitched instruments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowWindow {
    pub(super) first: usize,
    pub(super) count: usize,
}

impl RowWindow {
    pub(super) fn gesture(self, total: usize, y: f32, moved: f32, scale: f32) -> Self {
        if total == 0 {
            return self;
        }
        let count =
            ((self.count as f32 / scale).round() as usize).clamp(total.min(4), total.min(48));
        let anchor = self.first as f32 + y * self.count as f32;
        let first = (anchor - moved * count as f32)
            .round()
            .clamp(0., (total - count) as f32) as usize;
        Self { first, count }
    }
}

/// Snap only within a finger-sized margin and never across an entire beat.
pub(super) fn tap_tick(
    map: &auris_session::prelude::SignatureMap,
    tick: Ticks,
    visible: (Ticks, Ticks),
    width: f32,
) -> Ticks {
    let bar = map.snap_bar(tick);
    let margin = (10. * (visible.1 - visible.0).raw() as f32 / width.max(1.)) as i64;
    let cap = map.signature_at(tick).ticks_per_beat().raw() / 4;
    if bar >= visible.0 && bar < visible.1 && (tick - bar).raw().abs() <= margin.min(cap) {
        bar
    } else {
        tick
    }
}

#[test]
fn roll_pan_and_zoom_preserve_anchor_and_clamp_both_edges() {
    let rows = RowWindow {
        first: 56,
        count: 12,
    };
    assert_eq!(
        rows.gesture(128, 0.5, 0.75, 1.),
        RowWindow {
            first: 53,
            count: 12
        }
    );
    assert_eq!(
        rows.gesture(128, 0.5, 0.5, 2.),
        RowWindow {
            first: 59,
            count: 6
        }
    );
    assert_eq!(
        rows.gesture(128, 0.5, 0.5, 0.5),
        RowWindow {
            first: 50,
            count: 24
        }
    );
    assert_eq!(rows.gesture(128, 0., 10., 1.).first, 0);
    assert_eq!(rows.gesture(128, 0., -10., 1.).first, 116);
    assert_eq!(
        RowWindow { first: 0, count: 2 }
            .gesture(2, 0., 1., 2.)
            .count,
        2
    );
}

#[test]
fn ruler_taps_snap_on_both_sides_of_the_bar_but_preserve_intentional_offsets() {
    let map = auris_session::prelude::SignatureMap::default();
    let bar = map.bar_start(2);
    let visible = (Ticks::ZERO, map.bar_start(3));
    for offset in [-60, 0, 50] {
        assert_eq!(tap_tick(&map, bar + Ticks(offset), visible, 768.), bar);
    }
    assert_eq!(
        tap_tick(&map, bar + Ticks(180), visible, 768.),
        bar + Ticks(180)
    );
    assert_eq!(
        tap_tick(&map, bar + Ticks(30), (bar + Ticks(20), visible.1), 500.),
        bar + Ticks(30)
    );
}

/// Only the written start has a handle, even if the viewport or a key change
/// splits a chord into several visible blocks.
#[derive(Clone, Copy)]
pub(super) struct ChordPress {
    pub(super) at: Ticks,
    pub(super) revision: u64,
    pub(super) preview: Option<Ticks>,
    x: f32,
    handle: bool,
    moved: bool,
}

impl ChordPress {
    pub(super) fn new(at: Ticks, revision: u64, x: f32, edge: Option<f32>) -> Self {
        Self {
            at,
            revision,
            x,
            handle: edge.is_some_and(|edge| edge >= 0. && (0.0..16.).contains(&(x - edge))),
            moved: false,
            preview: None,
        }
    }

    pub(super) fn update(
        &mut self,
        x: f32,
        ticks_per_pixel: f32,
        snap: impl FnOnce(Ticks) -> Ticks,
    ) {
        let dx = x - self.x;
        self.moved |= dx.abs() >= 4.;
        self.preview = (self.handle && self.moved).then(|| {
            let delta = Ticks((dx * ticks_per_pixel).round() as i64);
            if delta == Ticks::ZERO {
                self.at
            } else {
                snap((self.at + delta).max_zero())
            }
        });
    }

    pub(super) fn tap(self) -> bool {
        !self.moved
    }
}

#[test]
fn chord_drags_preserve_the_grab_offset_and_never_move_a_clipped_start() {
    let mut press = ChordPress::new(Ticks(480), 8, 54., Some(48.));
    let snap = |t: Ticks| t.snap_nearest(Ticks(120));
    press.update(57., 10., snap);
    assert!(press.tap() && press.preview.is_none());
    press.update(102., 10., snap);
    assert_eq!(press.preview, Some(Ticks(960)));
    press.update(4., 10., snap);
    assert_eq!(press.preview, Some(Ticks::ZERO));
    press.update(54., 10., snap);
    assert_eq!(press.preview, Some(press.at));
    assert!(!press.tap());
    for (x, edge) in [
        (2., Some(-1.)),
        (64., Some(48.)),
        (120., Some(48.)),
        (50., None),
    ] {
        let mut body = ChordPress::new(Ticks(480), 8, x, edge);
        assert_eq!(body.revision, 8);
        body.update(180., 10., snap);
        assert!(!body.tap() && body.preview.is_none());
    }
}
