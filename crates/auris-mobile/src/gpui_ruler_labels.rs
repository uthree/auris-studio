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

/// Full-size lyrics use the body font and retain nine pixels of padding on either side.
pub(super) fn caption_line(rem: f32) -> f32 {
    (rem * 1.5).max(24.)
}

#[test]
fn lyrics_keep_the_default_height_and_grow_with_body_text() {
    for (rem, height) in [(12., 42.), (16., 42.), (24., 54.), (32., 66.)] {
        assert_eq!(caption_line(rem) + 18., height);
    }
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

#[path = "../../auris-gpui/src/ui/tempo_label.rs"]
mod tempo_label;

/// Keep the extra row stable while scrolling, even across stretches without changes.
pub(super) fn tempo_row_height(points: usize, rem: f32) -> f32 {
    if points > 1 {
        (rem * 1.125).max(18.)
    } else {
        0.
    }
}

/// Limit work to the viewport. A ramp at the right edge still points to its offscreen target.
pub(super) fn tempo_labels(
    points: &[auris_session::prelude::TempoPoint],
    start: Ticks,
    end: Ticks,
) -> Vec<(Ticks, String)> {
    if points.len() < 2 || start >= end {
        return Vec::new();
    }
    let first = points.partition_point(|point| point.tick < start);
    let stop = points.partition_point(|point| point.tick < end);
    (first..stop)
        .map(|i| (points[i].tick, tempo_label::tempo_mark(points, i)))
        .collect()
}

#[test]
fn tempo_ruler_follows_the_visible_range_and_keeps_ramp_context() {
    let mut map = auris_session::prelude::TempoMap::constant(120.);
    assert!(tempo_labels(map.points(), Ticks::ZERO, Ticks(960)).is_empty());
    assert_eq!(tempo_row_height(map.points().len(), 24.), 0.);
    map.set_point(Ticks(480), 97.5);
    map.set_point(Ticks(960), 80.);
    map.set_ramp(Ticks(480), true);
    let points = map.points();
    assert_eq!(
        tempo_labels(points, Ticks(480), Ticks(960)),
        [(Ticks(480), "97.5 →".to_owned())]
    );
    assert_eq!(
        tempo_labels(points, Ticks(960), Ticks(1920)),
        [(Ticks(960), "80".to_owned())]
    );
    assert!(tempo_labels(points, Ticks(481), Ticks(960)).is_empty());
    assert!(tempo_row_height(points.len(), 24.) > tempo_row_height(points.len(), 16.));
}

#[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
#[derive(Default)]
pub(super) struct TempoRow {
    height: crate::gpui::Pixels,
    labels: Vec<(Ticks, String)>,
    visible: (Ticks, Ticks),
}

#[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
impl TempoRow {
    pub(super) fn new(
        points: &[auris_session::prelude::TempoPoint],
        visible: (Ticks, Ticks),
        rem: crate::gpui::Pixels,
    ) -> Self {
        Self {
            height: crate::gpui::px(tempo_row_height(points.len(), f32::from(rem))),
            labels: tempo_labels(points, visible.0, visible.1),
            visible,
        }
    }

    pub(super) fn height(&self) -> crate::gpui::Pixels {
        self.height
    }

    /// Paint below the bar or beat labels and return the space left for them.
    pub(super) fn paint(
        &self,
        window: &mut crate::gpui::Window,
        cx: &mut crate::gpui::App,
        area: crate::gpui::Bounds<crate::gpui::Pixels>,
    ) -> crate::gpui::Bounds<crate::gpui::Pixels> {
        use crate::gpui::{self, Bounds, fill, point, px, rgb, size};
        use crate::gpui_roll::palette;
        let tempo_height = self.height;
        let mut bars = area;
        bars.size.height -= tempo_height;
        let (start, end) = self.visible;
        let x_at = |tick: Ticks| {
            area.origin.x
                + area.size.width * ((tick - start).raw() as f32 / (end - start).raw() as f32)
        };
        if !self.labels.is_empty() {
            use super::canvas_text::{LINE_HEIGHT, label, measure_label};
            let top = area.origin.y + bars.size.height;
            let font = (tempo_height - px(2.)) * (1. / LINE_HEIGHT);
            let color = rgb(palette().accent_text);
            let right = area.origin.x + area.size.width;
            for (index, (tick, text)) in self.labels.iter().enumerate() {
                let x = x_at(*tick);
                let edge = self
                    .labels
                    .get(index + 1)
                    .map_or(right, |(next, _)| x_at(*next));
                window.paint_quad(fill(
                    Bounds {
                        origin: point(x, top),
                        size: size(px(2.).min(right - x), tempo_height),
                    },
                    color,
                ));
                // Keep the tick even if its BPM cannot fit before the next change.
                let mut text: gpui::SharedString = text.clone().into();
                let available = edge - x - px(6.);
                if available <= px(0.) {
                    continue;
                }
                let mut width = measure_label(window, text.clone(), font);
                if width > available && text.contains(' ') {
                    text = text.replace(' ', "").into();
                    width = measure_label(window, text.clone(), font);
                }
                // Leave at least ten scaled pixels for legibility.
                let small = (window.rem_size() * 0.625).min(font);
                let font = if width <= available {
                    font
                } else if measure_label(window, text.clone(), small) <= available {
                    small
                } else {
                    continue;
                };
                let y = top + (tempo_height - font * LINE_HEIGHT) * 0.5;
                label(window, cx, point(x + px(4.), y), text, font, color.into());
            }
        }
        bars
    }
}

/// Use song positions across bars and beat numbers within a single bar.
/// The right edge is exclusive, including when it lands on a meter change.
pub(super) enum RollLabels {
    Bars(Vec<SignatureSpan>),
    Beats(Vec<(f32, u32, Option<TimeSignature>)>),
}

impl RollLabels {
    pub(super) fn new(
        map: &auris_session::prelude::SignatureMap,
        (start, end): (Ticks, Ticks),
        beats: impl Iterator<Item = (Ticks, u32)>,
    ) -> Self {
        if end > start && map.bar_floor(start) != map.bar_floor(end - Ticks(1)) {
            return Self::Bars(map.spans());
        }
        let length = (end - start).raw().max(1) as f32;
        let change = map.change_at(start);
        Self::Beats(
            beats
                .map(|(at, number)| {
                    let meter = (at == start && at == change && at > Ticks::ZERO)
                        .then(|| map.signature_at(at));
                    ((at - start).raw().max(0) as f32 / length, number, meter)
                })
                .collect(),
        )
    }

    #[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
    pub(super) fn paint(
        &self,
        window: &mut crate::gpui::Window,
        cx: &mut crate::gpui::App,
        area: crate::gpui::Bounds<crate::gpui::Pixels>,
        (start, end): (Ticks, Ticks),
    ) {
        match self {
            Self::Bars(spans) => paint_bars(window, cx, area, spans, start, end),
            Self::Beats(beats) => paint_marks(window, cx, area, beats, true),
        }
    }
}

#[test]
fn roll_labels_keep_a_meter_at_the_bar_start_and_switch_to_song_positions() {
    use auris_session::prelude::{SignatureMap, SignaturePoint};
    let change = Ticks(3840);
    let three = TimeSignature::new(3, 4);
    let map = SignatureMap::from_points(vec![
        SignaturePoint {
            tick: Ticks::ZERO,
            signature: TimeSignature::new(4, 4),
        },
        SignaturePoint {
            tick: change,
            signature: three,
        },
    ]);
    let end = change + three.ticks_per_bar();
    let beats = [
        (change, 1),
        (change + Ticks(960), 2),
        (change + Ticks(1920), 3),
    ];
    let RollLabels::Beats(full) = RollLabels::new(&map, (change, end), beats.into_iter()) else {
        panic!()
    };
    assert_eq!(full[0], (0., 1, Some(three)));
    assert_eq!(full[2].1, 3);
    let RollLabels::Beats(part) =
        RollLabels::new(&map, (change + Ticks(480), end), beats.into_iter())
    else {
        panic!()
    };
    assert_eq!(part[0], (0., 1, None));
    assert_eq!(part[1], (0.2, 2, None));
    let RollLabels::Bars(spans) = RollLabels::new(&map, (Ticks::ZERO, end), beats.into_iter())
    else {
        panic!()
    };
    assert_eq!(
        marks(&spans, Ticks::ZERO, end, 700.)[1],
        (400., 2, Some(three))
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
    let bars = marks(spans, start, end, f32::from(area.size.width));
    paint_marks(window, cx, area, &bars, false);
}

#[cfg(any(target_os = "android", feature = "gpui-desktop-probe"))]
fn paint_marks(
    window: &mut crate::gpui::Window,
    cx: &mut crate::gpui::App,
    area: crate::gpui::Bounds<crate::gpui::Pixels>,
    bars: &[(f32, u32, Option<TimeSignature>)],
    beat_cells: bool,
) {
    use super::canvas_text::{LINE_HEIGHT, label, measure_label};
    use crate::gpui::{point, px, rgb};
    use crate::gpui_roll::palette;
    let font = (window.rem_size() * 0.75).min((area.size.height - px(2.)) * (1. / LINE_HEIGHT));
    let y = area.origin.y + (area.size.height - font * LINE_HEIGHT) * 0.5;
    let width = f32::from(area.size.width);
    let scale = if beat_cells { width } else { 1. };
    let mut changes = bars.iter().filter(|m| m.2.is_some()).peekable();
    let mut free = 0.;
    let color = window.text_style().color;
    for (index, &(left, bar, meter)) in bars.iter().enumerate() {
        if meter.is_some() {
            changes.next();
        }
        let x = left * scale + 4.;
        if x < free {
            continue;
        }
        let edge = if beat_cells && meter.is_none() {
            bars.get(index + 1).map_or(width, |m| m.0 * scale)
        } else {
            changes.peek().map_or(width, |m| m.0 * scale)
        };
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

/// Keep the roll at least as wide as at the 900 px side-by-side threshold.
/// A small window can still pan the table instead of shrinking its text.
#[cfg(any(test, target_os = "android"))]
pub(super) fn event_pane_width(width: f32, rem: f32) -> f32 {
    let preferred = 370. * (rem / 16.).clamp(1., 1.5);
    preferred.min((width - 530.).max(0.))
}

/// Use the same text scale and row extent for drawing and playback following.
#[cfg(any(test, target_os = "android"))]
pub(super) fn event_metrics(rem: f32) -> (f32, f32) {
    let font = (rem * 13. / 16.).clamp(13., 20.);
    (font, (font * 2.5).max(48.))
}

#[test]
fn event_table_keeps_touch_targets_and_room_for_the_roll() {
    assert_eq!(event_metrics(16.), (13., 48.));
    assert_eq!(event_metrics(24.), (19.5, 48.75));
    assert_eq!(event_metrics(32.), (20., 50.));
    assert_eq!(event_pane_width(900., 32.), 370.);
    assert_eq!(event_pane_width(1200., 24.), 555.);
    assert_eq!(event_pane_width(1200., 16.), 370.);
    for width in 900..1400 {
        let width = width as f32;
        assert!(width - event_pane_width(width, 24.) - 8. >= 522.);
    }
}
