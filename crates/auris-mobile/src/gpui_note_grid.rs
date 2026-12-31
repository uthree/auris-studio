use super::SelectionAction;
use super::ruler_labels::{DrumZoom, PitchPage, RowWindow, TempoRow};
use crate::gpui_roll::palette;
#[cfg(target_os = "android")]
#[path = "gpui_reference_grid.rs"]
mod reference_grid;
#[path = "gpui_sung_pitch.rs"]
mod sung;
use super::roll_drum::{HIT_WIDTH, paint_hit, paint_step, stroke_cell, stroke_cells, swept};
use super::roll_glissando::{DYNAMICS, HOLDS, step_choices};
use super::roll_glissando::{
    GlissandoHit, hit_at, is_silent_stub, moved_point, with_point_inserted, without_point,
};
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::prelude::{Glissando, GlissandoId, PitchClasses};
use std::collections::BTreeSet;
use std::{ops::RangeInclusive, rc::Rc, time::Duration};
use sung::SungState;

use auris_session::{
    PianoRollGrid,
    prelude::{ClipId, Clipboard, PitchClass, Quantize, SignatureMap, TICKS_PER_QUARTER, Ticks},
};

use crate::{
    editor::{BarEdit, Editor, NoteCommand, ROLL_OCTAVES, RollEdit, RollNote, roll_translation},
    gpui::{
        Bounds, Context, Corners, Div, Edges, Hsla, Pixels, Point, Task, Window, canvas, div, fill,
        point, prelude::*, px, relative, rgb, size,
    },
};

use super::{
    Panel, PianoRoll,
    arrangement_paint::region_tint,
    button, drum_page, drum_page_controls,
    pointer_input::{Pointer, pointer_input, pointer_input_with_kind},
    roll_grid::{NOTE_GRIDS, NoteSnap, grid_label, grid_step},
    roll_note::{
        AUDITION_VELOCITY, dragged_velocity, midi_velocity, paint_note_body, paint_velocity_bar,
        resize_grab,
    },
    score_preview::{ScoreLayer, ScorePreview},
    selection_geometry::{band_bounds, spans_overlap},
    time_axis::TimelineView,
    transport::RulerGesture,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RollMenu {
    Phonemes,
    Ornaments,
    Grid,
    Quantize,
    Adjust,
    Edit,
}

// Align the shelf with whole rows, including when Android scales the font.
// Open menus get one extra row on phones so their first commands are visible.
fn shelf_height(rem: Pixels, compact: bool, menu: Option<RollMenu>) -> Pixels {
    let rows = match (compact, menu) {
        (true, None) => 2.,
        (true, Some(_)) => 3.,
        (false, _) => 4.,
    };
    let height = super::button_height(rem);
    height * rows + px(4.) * (rows - 1.)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunTool {
    Settings,
    Draw,
    Erase,
}

struct RunDrag {
    clip: ClipId,
    before: Option<Glissando>,
    preview: Option<Glissando>,
    index: usize,
    origin: Point<Pixels>,
    moved: bool,
}

impl RunDrag {
    fn begin(
        editor: &Editor,
        clip: ClipId,
        grid: Grid<'_>,
        pos: Point<Pixels>,
        tool: RunTool,
        touch: bool,
    ) -> Option<Self> {
        let lines = editor.roll_glissandi(clip);
        let reach = if touch { 14. } else { 5. };
        let hit = hit_at(
            lines,
            pos,
            |p| point(grid.x(p.at), grid.run_y(p.value)),
            reach,
            reach * 0.8,
        );
        let (at, pitch) = grid.run_point(pos, editor.length())?;
        let (before, preview, index) = if let Some(hit) = hit {
            let line = lines.iter().find(|l| l.id == hit.id())?;
            let (preview, index) = match (tool, hit) {
                (RunTool::Settings, _) => (Some(line.clone()), 0),
                (RunTool::Erase, GlissandoHit::Point { index, .. }) => {
                    (without_point(line, index), index)
                }
                (RunTool::Erase, GlissandoHit::Line { .. }) => (None, 0),
                (RunTool::Draw, GlissandoHit::Point { index, .. }) => (Some(line.clone()), index),
                (RunTool::Draw, GlissandoHit::Line { after, .. }) => {
                    let (bent, index) = with_point_inserted(line, after, at, pitch)?;
                    (Some(bent), index)
                }
            };
            (Some(line.clone()), preview, index)
        } else {
            if tool != RunTool::Draw || at >= editor.length() {
                return None;
            }
            let steps = PitchClasses::of_key(editor.harmony().key_at(editor.clip_start() + at));
            (
                None,
                Some(Glissando::new(
                    GlissandoId::default(),
                    (at, pitch),
                    (at + Ticks(1), pitch),
                    steps,
                )),
                1,
            )
        };
        Some(Self {
            clip,
            before,
            preview,
            index,
            origin: pos,
            moved: false,
        })
    }

    fn update(&mut self, grid: Grid<'_>, pos: Point<Pixels>, length: Ticks) {
        if !self.moved
            && (pos.x - self.origin.x)
                .abs()
                .max((pos.y - self.origin.y).abs())
                < px(3.)
        {
            return;
        }
        self.moved = true;
        let Some((at, pitch)) = grid.run_point(pos, length) else {
            return;
        };
        if let Some(line) = &self.preview {
            let (next, index) = moved_point(line, self.index, at, pitch);
            if next
                .path
                .iter()
                .all(|p| p.at >= Ticks::ZERO && p.at <= length)
            {
                self.preview = Some(next);
                self.index = index;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrumTool {
    Paint,
    Erase,
}

#[derive(Clone)]
struct DrumStroke {
    clip: ClipId,
    tool: DrumTool,
    anchor: Ticks,
    step: Ticks,
    last: Option<(u8, Ticks)>,
    hits: BTreeSet<(u8, Ticks)>,
    erased: Vec<RollNote>,
}

impl DrumStroke {
    fn begin(clip: ClipId, tool: DrumTool, grid: Grid<'_>, x: Pixels, clip_length: Ticks) -> Self {
        let step = paint_step(
            (grid.snap)(grid.tick(x)).grid,
            f32::from(grid.area.size.width) / grid.length.raw() as f32,
        );
        let anchor = grid.cell_start(x, clip_length);
        Self {
            clip,
            tool,
            anchor,
            step,
            last: None,
            hits: BTreeSet::new(),
            erased: Vec::new(),
        }
    }

    fn sample(
        &mut self,
        grid: Grid<'_>,
        position: Point<Pixels>,
        length: Ticks,
        notes: &[RollNote],
    ) {
        let Some(pitch) = grid.pitch(position.y) else {
            return;
        };
        let local = grid.tick(position.x);
        let previous = self.last.filter(|(row, _)| *row == pitch).map(|(_, at)| at);
        let current = match self.tool {
            DrumTool::Erase => {
                let (from, to) = swept(previous, local);
                let reach = grid.hit_reach();
                for &note in notes {
                    if note.pitch == pitch
                        && note.start <= to
                        && note.start + reach >= from
                        && !self.erased.contains(&note)
                    {
                        self.erased.push(note);
                    }
                }
                local
            }
            DrumTool::Paint => {
                // Nearest rounding can move a valid last-cell tap past the clip.
                // Limit the sweep on the stroke's own lattice, including when zoomed out.
                let last = self.anchor + (length - Ticks(1) - self.anchor).snap_floor(self.step);
                let at = stroke_cell(self.anchor, self.step, local).min(last);
                for start in stroke_cells(previous, at, self.step) {
                    if start < length && !notes.iter().any(|n| n.pitch == pitch && n.start == start)
                    {
                        self.hits.insert((pitch, start));
                    }
                }
                at
            }
        };
        self.last = Some((pitch, current));
    }

    /// True only if the stroke added at least one new hit.
    fn commit(self, editor: &mut Editor) -> crate::editor::Result<bool> {
        match self.tool {
            DrumTool::Paint => editor.add_drum_hits(self.clip, &self.hits, self.step),
            DrumTool::Erase if !self.erased.is_empty() => {
                editor.remove_roll_notes(&self.erased).map(|()| false)
            }
            DrumTool::Erase => Ok(false),
        }
    }
}

#[path = "../../auris-gpui/src/curve_lanes.rs"]
mod curve_lanes;
use curve_lanes::CurveLanes;

// Match the desktop settings keys without serializing any project or gesture state.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct RollPreferences {
    #[serde(flatten)]
    curves: CurveLanes,
    event_list: bool,
    piano_roll_grid: PianoRollGrid,
    relative_note_snap: bool,
    snap_note_lengths: bool,
    hide_sung_pitch: bool,
    note_haptics: bool,
}

impl Default for RollPreferences {
    fn default() -> Self {
        Self {
            curves: CurveLanes::default(),
            event_list: false,
            piano_roll_grid: PianoRollGrid::default(),
            relative_note_snap: false,
            snap_note_lengths: true,
            hide_sung_pitch: false,
            note_haptics: false,
        }
    }
}

#[cfg(any(target_os = "android", test))]
pub(super) const LYRIC_TAP_INTERVAL: Duration = Duration::from_millis(350);

pub(super) struct GridState {
    layer: ScoreLayer,
    visible_step: std::cell::Cell<Ticks>,
    playback: std::cell::RefCell<Option<ScorePreview>>,
    sung: SungState,
    pub(super) bar: usize,
    octave: i8,
    pitch_page: PitchPage,
    pub(super) drum_zoom: DrumZoom,
    preferences: RollPreferences,
    menu: Option<RollMenu>,
    phoneme_preview: Option<(ClipId, usize, usize, u64, f64)>,
    velocity: bool,
    drum_tool: Option<DrumTool>,
    drum_stroke: Option<DrumStroke>,
    run_tool: Option<RunTool>,
    run_menu: Option<(ClipId, Glissando)>,
    run_drag: Option<RunDrag>,
    selected: Vec<RollNote>,
    paste_into: Option<ClipId>,
    note_drag: Option<NoteDrag>,
    defer_note_actions: bool,
    lyric_tap: Option<(RollNote, u64, Point<Pixels>, std::time::Instant)>,
    hold: Option<Task<()>>,
    ruler_gesture: RulerGesture,
    timeline: Option<(ClipId, TimelineView)>,
    #[cfg(target_os = "android")]
    pinch_center: Option<(Point<Pixels>, (f32, f32), TimelineView, RowWindow, f32)>,
    pub(super) row_window: Option<(ClipId, RowWindow)>,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            layer: ScoreLayer::Source,
            visible_step: std::cell::Cell::new(Ticks::ZERO),
            playback: Default::default(),
            sung: SungState::default(),
            bar: 0,
            octave: 4,
            pitch_page: PitchPage::Full,
            drum_zoom: DrumZoom::default(),
            preferences: RollPreferences::default(),
            menu: None,
            phoneme_preview: None,
            velocity: false,
            drum_tool: None,
            drum_stroke: None,
            run_tool: None,
            run_menu: None,
            run_drag: None,
            selected: Vec::new(),
            paste_into: None,
            note_drag: None,
            defer_note_actions: false,
            lyric_tap: None,
            hold: None,
            ruler_gesture: RulerGesture::default(),
            timeline: None,
            #[cfg(target_os = "android")]
            pinch_center: None,
            row_window: None,
        }
    }
}

impl GridState {
    fn reveal_pitch(&mut self, pitch: u8) {
        self.row_window = None;
        self.octave = ((pitch / 12) as i8 - 1).clamp(*ROLL_OCTAVES.start(), *ROLL_OCTAVES.end());
        if self.pitch_page != PitchPage::Full {
            self.pitch_page = PitchPage::for_pitch(pitch);
        }
    }

    fn toggle_sung_pitch(&mut self) {
        self.preferences.hide_sung_pitch = !self.preferences.hide_sung_pitch;
        self.sung.drag = None;
    }

    fn playback(
        &self,
        editor: &Editor,
        id: ClipId,
    ) -> Option<std::sync::Arc<Vec<auris_session::prelude::Note>>> {
        let clip = editor.session().midi_clip(id)?;
        if self.layer.editable() && !self.layer.compares(clip) {
            return None;
        }
        let revision = editor.session().revision();
        let mut slot = self.playback.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|p| p.clip != id || p.revision != revision)
        {
            *slot = Some(ScorePreview::new(clip, editor.project(), revision));
        }
        slot.as_ref().map(|p| p.notes.clone())
    }

    fn switch_layer(&mut self, layer: ScoreLayer) {
        if !layer.editable() {
            self.forget_notes();
            self.menu = None;
            self.velocity = false;
            self.drum_tool = None;
            self.run_tool = None;
        }
        if layer == ScoreLayer::Source {
            self.playback.get_mut().take();
        }
        self.layer = layer;
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn load(path: &std::path::Path) -> Self {
        let preferences = auris_session::settings::read_config_text(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            preferences,
            ..Self::default()
        }
    }

    #[cfg(any(target_os = "android", test))]
    fn save_preferences(&self, path: &std::path::Path) -> std::io::Result<()> {
        auris_session::settings::write_config_bytes(path, &serde_json::to_vec(&self.preferences)?)
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn curves(&self) -> &CurveLanes {
        &self.preferences.curves
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn source_curves_visible(&self) -> bool {
        self.layer.editable() && self.curves().ordered().next().is_some()
    }

    #[cfg(any(test, target_os = "android"))]
    pub(super) fn shows_event_list(&self) -> bool {
        self.preferences.event_list && self.layer.editable()
    }

    pub(super) fn reset_score(&mut self) {
        *self = Self {
            preferences: std::mem::take(&mut self.preferences),
            ..Self::default()
        };
    }

    #[cfg(target_os = "android")]
    pub(super) fn busy(&self) -> bool {
        self.note_drag.is_some() || self.run_drag.is_some() || self.drum_stroke.is_some()
    }

    #[cfg(target_os = "android")]
    pub(super) fn is_event_note_selected(&self, clip: ClipId, index: usize) -> bool {
        self.selected
            .iter()
            .any(|note| note.clip == clip && note.index == index)
    }

    pub(super) fn reveal_notes(
        &mut self,
        editor: &Editor,
        indices: &BTreeSet<usize>,
        first: usize,
    ) -> Option<usize> {
        if !self.layer.editable() {
            self.switch_layer(ScoreLayer::Source);
        }
        self.forget_notes();
        self.menu = None;
        self.drum_tool = None;
        self.run_tool = None;
        self.timeline = None;
        self.selected = editor
            .roll_notes()
            .filter(|note| indices.contains(&note.index))
            .collect();
        let note = self
            .selected
            .iter()
            .find(|note| note.index == first)
            .copied()?;
        let bars = editor.roll_bars()?;
        let bar = editor
            .signatures()
            .bar_of(editor.clip_start() + note.start)
            .clamp(*bars.start(), *bars.end());
        self.bar = (bar - bars.start()) as usize;
        self.reveal_pitch(note.pitch);
        if editor.is_drum() {
            return editor
                .octave_rows(self.octave)
                .iter()
                .position(|r| r.pitch == note.pitch)
                .map(|i| self.drum_zoom.page(i));
        }
        None
    }

    pub(super) fn cancel_paste(&mut self) {
        self.paste_into = None;
    }

    // Recognize completed taps only. A second press may still become a resize or a band.
    #[cfg(any(target_os = "android", test))]
    fn lyric_double_tap(
        &mut self,
        editor: &Editor,
        drag: NoteDrag,
        now: std::time::Instant,
    ) -> Option<RollNote> {
        let previous = self.lyric_tap.take();
        let (DragAction::Move(note) | DragAction::Resize(note)) = drag.action else {
            return None;
        };
        if drag.moved() || !editor.is_singer() || editor.roll_notes().nth(note.index) != Some(note)
        {
            return None;
        }
        let revision = editor.session().revision();
        if let Some((last, version, point, time)) = previous
            && last == note
            && version == revision
            && now.duration_since(time) <= LYRIC_TAP_INTERVAL
            && (point.x - drag.current.x).abs() <= px(20.)
            && (point.y - drag.current.y).abs() <= px(20.)
        {
            self.selected = vec![note];
            return Some(note);
        }
        self.lyric_tap = Some((note, revision, drag.current, now));
        None
    }

    // Changing the time axis invalidates every in-flight pointer coordinate.
    // Keep the selection, including the note under the first finger.
    fn cancel_grid_gesture(&mut self) {
        self.lyric_tap = None;
        self.defer_note_actions = false;
        self.phoneme_preview = None;
        self.sung.drag = None;
        self.drum_stroke = None;
        self.run_drag = None;
        self.note_drag = None;
        self.hold = None;
    }

    pub(super) fn forget_notes(&mut self) {
        self.cancel_grid_gesture();
        self.selected.clear();
        self.run_menu = None;
        self.cancel_paste();
    }
}

#[derive(Clone, Copy)]
pub(crate) struct NoteDrag {
    origin: Point<Pixels>,
    current: Point<Pixels>,
    action: DragAction,
    scroll_origin: Ticks,
}

#[derive(Clone, Copy)]
enum DragAction {
    Create,
    Paste,
    Band,
    Pan,
    Move(RollNote),
    Resize(RollNote),
    Velocity(RollNote),
    Phoneme(RollNote, sung::Boundary),
}

impl NoteDrag {
    fn moved(self) -> bool {
        let delta = self.current - self.origin;
        delta.x.abs() >= px(3.) || delta.y.abs() >= px(3.)
    }

    fn note_edit(self, grid: Grid<'_>) -> Option<(RollNote, RollEdit)> {
        if !self.moved() {
            return None;
        }
        let travel = (self.current.x - self.origin.x) / grid.area.size.width.max(px(1.));
        let travel = Ticks((travel * grid.length.raw() as f32).round() as i64);
        let delta = |edge| (grid.snap)(edge + travel).delta(edge, travel);
        match self.action {
            DragAction::Phoneme(..)
            | DragAction::Create
            | DragAction::Paste
            | DragAction::Band
            | DragAction::Pan => None,
            DragAction::Move(note) => Some((
                note,
                RollEdit::Move {
                    delta: delta(note.start),
                    pitch: grid.pitch(self.current.y)?,
                },
            )),
            DragAction::Resize(note) => {
                let end = note.start + note.length;
                let shift = if grid.snap_ends { delta(end) } else { travel };
                Some((
                    note,
                    RollEdit::Resize((end + shift).max(note.start + Ticks(1))),
                ))
            }
            DragAction::Velocity(note) => Some((
                note,
                RollEdit::Velocity(dragged_velocity(
                    midi_velocity(note.velocity),
                    self.current.y - self.origin.y,
                )),
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct Grid<'a> {
    area: Bounds<Pixels>,
    start: Ticks,
    length: Ticks,
    snap: &'a dyn Fn(Ticks) -> NoteSnap,
    snap_ends: bool,
    pitches: &'a [u8],
}

fn constrain_timeline(timeline: &mut TimelineView, width: Pixels, (start, end): (Ticks, Ticks)) {
    let max_left = (end - timeline.width_to_duration(width).max(Ticks(1))).max(start);
    timeline.scroll_ticks = timeline.scroll_ticks.clamp(start, max_left);
}

fn tick_in_bar(area: Bounds<Pixels>, x: Pixels, length: Ticks) -> Ticks {
    let fraction = ((x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
    Ticks((fraction * length.raw() as f32).floor() as i64)
}

impl Grid<'_> {
    fn note_action(
        self,
        held: Option<RollNote>,
        position: Point<Pixels>,
        velocity: bool,
        drum: bool,
        clip_length: Ticks,
    ) -> DragAction {
        held.map_or(DragAction::Create, |note| {
            if velocity {
                DragAction::Velocity(note)
            } else {
                let end = self.x((note.start + note.length).min(clip_length));
                if !drum && position.x >= end - px(resize_grab(end - self.x(note.start))) {
                    DragAction::Resize(note)
                } else {
                    DragAction::Move(note)
                }
            }
        })
    }
    fn run_y(self, pitch: f32) -> Pixels {
        self.area.origin.y
            + self.row_height()
                * (self.pitches.first().copied().unwrap_or_default() as f32 - pitch + 0.5)
    }

    fn run_point(self, pos: Point<Pixels>, length: Ticks) -> Option<(Ticks, f32)> {
        Some((
            (self.snap)(self.tick(pos.x))
                .position(self.tick(pos.x))
                .clamp(Ticks::ZERO, length),
            self.pitch(pos.y)? as f32,
        ))
    }

    fn row_height(self) -> Pixels {
        self.area.size.height / self.pitches.len().max(1) as f32
    }

    fn pitch(self, y: Pixels) -> Option<u8> {
        let row = ((y - self.area.origin.y) / self.row_height()).floor() as usize;
        self.pitches
            .get(row.min(self.pitches.len().saturating_sub(1)))
            .copied()
    }

    fn tick(self, x: Pixels) -> Ticks {
        self.start + tick_in_bar(self.area, x, self.length)
    }

    fn cell_start(self, x: Pixels, clip_length: Ticks) -> Ticks {
        let at = self.tick(x);
        let snap = (self.snap)(at);
        let nearest = snap.position(at);
        // A tap in the last half-cell must still create a note inside the clip.
        if nearest >= clip_length {
            (snap.origin + (at - snap.origin).snap_floor(snap.grid)).max_zero()
        } else {
            nearest.max_zero()
        }
    }

    fn x(self, tick: Ticks) -> Pixels {
        let fraction = (tick - self.start).raw() as f32 / self.length.raw() as f32;
        self.area.origin.x + self.area.size.width * fraction
    }

    fn hit_reach(self) -> Ticks {
        Ticks(
            ((HIT_WIDTH + 2.) * self.length.raw() as f32 / f32::from(self.area.size.width).max(1.))
                .ceil() as i64,
        )
    }

    fn note_bounds(self, note: RollNote) -> Option<Bounds<Pixels>> {
        let row = self.pitches.iter().position(|pitch| *pitch == note.pitch)?;
        let x = self.x(note.start);
        let width = self.x(note.start + note.length) - x;
        Some(Bounds {
            origin: point(
                x,
                self.area.origin.y + self.row_height() * row as f32 + px(1.),
            ),
            size: size(width.max(px(2.)), (self.row_height() - px(2.)).max(px(2.))),
        })
    }

    fn notes_in_band(
        self,
        notes: &[RollNote],
        drum: bool,
        a: Point<Pixels>,
        b: Point<Pixels>,
    ) -> Vec<RollNote> {
        let row_at = |position: Pixels| {
            ((position - self.area.origin.y) / self.row_height()).floor() as usize
        };
        let low = row_at(a.y.min(b.y));
        let high = row_at(a.y.max(b.y)).min(self.pitches.len().saturating_sub(1));
        let Some(pitches) = self.pitches.get(low..=high) else {
            return Vec::new();
        };
        let ticks = (self.tick(a.x), self.tick(b.x));
        notes
            .iter()
            .copied()
            .filter(|note| {
                pitches.contains(&note.pitch)
                    && spans_overlap(
                        note.start,
                        if drum { self.hit_reach() } else { note.length },
                        ticks,
                    )
            })
            .collect()
    }
}

impl PianoRoll {
    #[cfg(target_os = "android")]
    pub(crate) fn capture_agent_selection(&self) -> Option<serde_json::Value> {
        Some(
            self.editor
                .as_ref()
                .ok()?
                .agent_selection(&self.grid.selected),
        )
    }

    fn phoneme_controls(&self, selected: RollNote, cx: &Context<Self>) -> Option<Div> {
        use super::param_widget::{SliderFill, slider_face};
        let editor = self.editor.as_ref().ok()?;
        let session = editor.session();
        let RollNote { clip, index, .. } = selected;
        let note = session.midi_clip(clip)?.notes.get(index)?;
        let revision = session.revision();
        let boundaries = session.phoneme_boundaries(clip, index);
        if boundaries.is_empty() {
            return None;
        }
        Some(
            div().flex().flex_col().gap(px(5.)).w_full().children(
                boundaries
                    .into_iter()
                    .enumerate()
                    .map(|(i, (actual, limit))| {
                        let seconds = self
                            .grid
                            .phoneme_preview
                            .filter(|&(c, n, p, r, _)| (c, n, p, r) == (clip, index, i, revision))
                            .map_or(actual, |x| x.4);
                        let label = format!(
                            "{} → {}   {:.0} ms",
                            note.phonemes[i],
                            note.phonemes[i + 1],
                            seconds * 1000.
                        );
                        let bar = div()
                            .id(("phoneme-boundary", i))
                            .relative()
                            .flex()
                            .w_full()
                            .h(px(40.))
                            .child(slider_face(
                                (seconds / limit) as f32,
                                SliderFill::FromStart,
                                label.into(),
                                super::controls::slider_look(),
                            ));
                        pointer_input(bar, cx, move |view, area, phase, pos, cx| {
                            let fraction = ((pos.x - area.origin.x) / area.size.width.max(px(1.)))
                                .clamp(0., 1.);
                            let value = (f64::from(fraction) * limit)
                                .max(auris_session::MIN_PHONEME_SECONDS);
                            let active =
                                view.grid.phoneme_preview.is_some_and(|(c, n, p, r, _)| {
                                    (c, n, p, r) == (clip, index, i, revision)
                                });
                            match phase {
                                Pointer::Start => {
                                    view.grid.phoneme_preview =
                                        Some((clip, index, i, revision, value))
                                }
                                Pointer::Move if active => {
                                    view.grid.phoneme_preview =
                                        Some((clip, index, i, revision, value))
                                }
                                Pointer::End if active => {
                                    view.grid.phoneme_preview = None;
                                    view.edit(
                                        |editor| {
                                            if editor.session().revision() != revision
                                                || editor.roll_notes().nth(index) != Some(selected)
                                            {
                                                return Ok(());
                                            }
                                            editor.singer_session().set_phoneme_duration(
                                                clip,
                                                index,
                                                i,
                                                Some(value),
                                            )?;
                                            Ok(())
                                        },
                                        cx,
                                    );
                                }
                                Pointer::Cancel | Pointer::End => view.grid.phoneme_preview = None,
                                _ => return,
                            }
                            cx.notify();
                        })
                    }),
            ),
        )
    }

    fn note_placed(&self) {
        #[cfg(target_os = "android")]
        if self.grid.preferences.note_haptics {
            use gpui_mobile::android::jni as mobile_jni;
            use jni::{jni_sig, jni_str};
            if let Err(error) = mobile_jni::with_env(|env| {
                let activity = mobile_jni::activity(env)?;
                env.call_method(&activity, jni_str!("notePlaced"), jni_sig!("()V"), &[])
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }) {
                log::warn!("Note feedback unavailable: {error}");
            }
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn set_curve_visibility(
        &mut self,
        which: auris_session::prelude::ClipCurve,
        shown: bool,
    ) {
        if self.grid.curves().contains(which) != shown {
            self.grid.preferences.curves.set(which, shown);
            self.remember_roll_preferences();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn close_curve_lanes(&mut self) {
        self.curve_lane = Default::default();
        self.grid.preferences.curves = CurveLanes::default();
        self.remember_roll_preferences();
    }

    #[cfg(target_os = "android")]
    pub(super) fn set_event_list(&mut self, open: bool) {
        self.event_list.suspended = false;
        self.event_list.followed = None;
        if self.grid.preferences.event_list != open {
            self.grid.preferences.event_list = open;
            self.remember_roll_preferences();
        }
    }

    fn remember_roll_preferences(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(projects) = &self.projects
            && let Err(error) = self.grid.save_preferences(&projects.roll_settings_path())
        {
            self.message = Some(error.to_string().into());
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn follow_event_in_grid(&mut self, clip: ClipId, event: auris_session::ClipEvent) {
        let Ok(editor) = &self.editor else {
            return;
        };
        let Some(bars) = editor
            .roll_bars()
            .filter(|_| editor.roll_clip() == Some(clip))
        else {
            return;
        };
        let number = editor
            .signatures()
            .bar_of(editor.clip_start() + event.at)
            .clamp(*bars.start(), *bars.end());
        self.grid.bar = (number - bars.start()) as usize;
        if let Some((active, timeline)) = &mut self.grid.timeline
            && *active == clip
        {
            timeline.scroll_ticks = editor.clip_start() + event.at;
        }
        self.grid.forget_notes();
        if let auris_session::EventRef::Curve { curve, at } = event.event {
            self.focus_curve(clip, curve, at);
            return;
        }
        if let auris_session::EventRef::Note(index) = event.event
            && let Some(note) = editor.roll_notes().nth(index)
        {
            self.grid.selected.push(note);
            self.grid.reveal_pitch(note.pitch);
            if editor.is_drum() {
                self.lane_page = editor
                    .octave_rows(self.grid.octave)
                    .iter()
                    .position(|row| row.pitch == note.pitch)
                    .map(|index| (editor.track(), self.grid.drum_zoom.page(index)));
            }
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn close_pin_menus(&mut self) {
        self.grid.menu = None;
        self.grid.cancel_paste();
        self.arrangement.close_pin_tools();
    }

    pub(super) fn render_grid(
        &self,
        rem: Pixels,
        width: Pixels,
        compact: bool,
        split_tools: Option<&crate::gpui::ScrollHandle>,
        cx: &Context<Self>,
    ) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let Some(bars) = editor.roll_bars() else {
            return div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(auris_i18n::Key::MobileSelectClip.get(ui_language()))
                .child(
                    button(
                        "arrangement",
                        auris_i18n::Key::MenuArrangement.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx)),
                    ),
                );
        };
        let bar_count = (bars.end() - bars.start() + 1) as usize;
        let bar = self.grid.bar.min(bar_count - 1);
        let Some(clip) = editor.roll_clip() else {
            return div();
        };
        let drum = editor.is_drum();
        let base_width = if drum {
            93.
        } else if editor.session().tuning().is_standard() {
            39.
        } else {
            78.
        };
        // Reserve the same space for painting, hit testing and timeline zoom.
        let rail = compact && width >= px(500.);
        let rail_width = px(224.);
        let gap = px(8.);
        let width = if rail {
            width - rail_width - gap
        } else {
            width
        };
        let key_width = px(super::ruler_labels::keyboard_gutter(
            base_width,
            f32::from(width),
            f32::from(rem),
        ));
        let body_width = (width - key_width).max(px(1.));
        let number = *bars.start() + bar as u32;
        let signatures = Rc::new(editor.signatures().clone());
        let bar_start = signatures.bar_start(number);
        let signature = signatures.signature_at(bar_start);
        let base_length = signature.ticks_per_bar();
        let clip_bars = (
            signatures.bar_start(*bars.start()),
            signatures.bar_start(bars.end().saturating_add(1)),
        );
        let custom = self.grid.timeline.as_ref().filter(|(id, _)| *id == clip);
        let mut timeline = custom.map_or_else(
            || TimelineView {
                pixels_per_beat: f32::from(body_width) * TICKS_PER_QUARTER as f32
                    / base_length.raw() as f32,
                scroll_ticks: bar_start,
            },
            |(_, timeline)| timeline.clone(),
        );
        constrain_timeline(&mut timeline, body_width, clip_bars);
        let (start, end) = timeline.visible_range(body_width);
        let view_length = (end - start).max(Ticks(1));
        let visible_bar = (signatures.bar_of(start) - bars.start()) as usize;
        let grid_label = grid_label(self.grid.preferences.piano_roll_grid, ui_language());
        let division = self.grid.preferences.piano_roll_grid;
        let relative_snap = self.grid.preferences.relative_note_snap;
        let snap_ends = self.grid.preferences.snap_note_lengths;
        let project_grid = editor.session().project().grid;
        let clip_origin = editor.clip_start();
        let meter = signatures.clone();
        let zoom = (self.grid.menu == Some(RollMenu::Grid)).then(|| {
            let step = |id: &'static str, key: Key, zoom_in| {
                let mut next = timeline.clone();
                next.zoom_step(zoom_in);
                constrain_timeline(&mut next, body_width, clip_bars);
                button(id, key.get(ui_language()))
                    .min_h(px(super::TOUCH_TARGET))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.grid.cancel_grid_gesture();
                        view.grid.timeline = Some((clip, next.clone()));
                        cx.notify();
                    }))
            };
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .child(step("roll-zoom-out", Key::CmdZoomOut, false))
                .child(step("roll-zoom-in", Key::CmdZoomIn, true))
                .child(
                    button("roll-fit-bar", Key::MobileFitBar.get(ui_language()))
                        .min_h(px(super::TOUCH_TARGET))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.grid.cancel_grid_gesture();
                            view.grid.bar = visible_bar;
                            view.grid.timeline = None;
                            cx.notify();
                        })),
                )
        });
        let axis = timeline.clone();
        // Convert the song's meter origin to clip coordinates once per target.
        let snap = move |at: Ticks| {
            let song = (clip_origin + at).max_zero();
            NoteSnap {
                grid: grid_step(&axis, meter.signature_at(song), division, project_grid),
                origin: meter.change_at(song) - clip_origin,
                relative: relative_snap,
            }
        };
        let cell = snap(start - clip_origin).grid;
        // Keyboard nudges use the same zoom- and meter-dependent step as the arrows.
        self.grid.visible_step.set(cell);
        let drawn_snap = snap.clone();
        let octave = self.grid.octave;
        let mut rows = editor.octave_rows(octave);
        let pitch_page = self.grid.pitch_page;
        if !drum {
            rows.retain(|row| pitch_page.includes(row.pitch));
        }
        let lane_zoom = self.grid.drum_zoom;
        let page_size = if drum { lane_zoom.size() } else { 12 };
        let (page, pages) = drum_page(editor.track(), self.lane_page, rows.len(), page_size);
        let total = if drum { rows.len() } else { 128 };
        let custom = self
            .grid
            .row_window
            .filter(|(id, _)| *id == clip)
            .map(|(_, w)| w.gesture(total, 0., 0., 1.));
        let visible_rows = custom.unwrap_or_else(|| {
            if drum {
                let first = page * page_size;
                RowWindow {
                    first,
                    count: page_size.min(total.saturating_sub(first)),
                }
            } else {
                RowWindow {
                    first: 127 - rows[0].pitch as usize,
                    count: rows.len(),
                }
            }
        });
        if !drum && custom.is_some() {
            let high = 127 - visible_rows.first;
            rows = editor.rows_for((high + 1 - visible_rows.count) as u8..=high as u8);
        }
        let page_controls = if drum {
            use crate::editor::DrumRowsMode;
            let mode = editor.drum_mode;
            let track = editor.track();
            let selected_row = self.grid.selected.iter().find_map(|note| {
                rows.iter()
                    .position(|row| row.pitch == note.pitch)
                    .filter(|index| lane_zoom.page(*index) == page)
            });
            Some(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(
                        [
                            ("drum-map-notes", Key::DrumEditorMap, DrumRowsMode::Map),
                            ("drum-used-notes", Key::DrumEditorUsed, DrumRowsMode::Used),
                            ("drum-all-notes", Key::DrumEditorAllNotes, DrumRowsMode::All),
                        ]
                        .map(|(id, label, value)| {
                            button(id, label.get(ui_language()))
                                .bg(rgb(if value == mode {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.grid.cancel_grid_gesture();
                                    view.grid.row_window = None;
                                    view.lane_page = None;
                                    if let Ok(editor) = &mut view.editor {
                                        editor.drum_mode = value;
                                    }
                                    cx.notify();
                                }))
                        }),
                    )
                    .children((!rows.is_empty() || lane_zoom.0).then(|| {
                        let key = if lane_zoom.0 {
                            Key::MobilePitchFull
                        } else {
                            Key::MobilePitchZoom
                        };
                        button("drum-zoom", key.get(ui_language())).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.grid.cancel_grid_gesture();
                                let (next, focus) = lane_zoom.toggle(page, selected_row);
                                view.grid.drum_zoom = next;
                                view.grid.row_window = None;
                                view.lane_page = Some((track, focus));
                                cx.notify();
                            },
                        ))
                    }))
                    .children((pages > 1).then(|| drum_page_controls(track, page, pages, cx))),
            )
        } else {
            let twelve = editor.session().tuning().is_twelve_tone();
            let page_label = if twelve && (custom.is_some() || pitch_page != PitchPage::Full) {
                format!("{}–{}", rows.last().unwrap().label, rows[0].label)
            } else if twelve {
                format!("{} {octave}", Key::MidiOctave.get(ui_language()))
            } else {
                // Twelve keys per page need not span one sounding octave.
                format!("{}–{}", rows.last().unwrap().pitch, rows[0].pitch)
            };
            Some(self.octave_controls(octave, page_label, rail || width < rem * 22., cx))
        };
        let rows: Vec<_> = rows
            .into_iter()
            .skip(if drum { visible_rows.first } else { 0 })
            .take(visible_rows.count)
            .collect();
        let editable = self.grid.layer.editable();
        let playback = self.grid.playback(editor, clip);
        let pitch_trace = if !editable && !drum && !editor.is_singer() && playback.is_some() {
            self.grid.playback.borrow().as_ref().map(|p| p.bend.clone())
        } else {
            None
        };
        let notes: Rc<[RollNote]> = if editable {
            editor.roll_notes().collect::<Vec<_>>().into()
        } else {
            Rc::default()
        };
        let selected: Rc<[RollNote]> = self
            .grid
            .selected
            .iter()
            .copied()
            .filter(|note| notes.get(note.index) == Some(note))
            .collect::<Vec<_>>()
            .into();
        let drawn_selection = selected.clone();
        let drag = self.grid.note_drag;
        if let Some((target, line)) = &self.grid.run_menu
            && *target == clip
            && editor.roll_glissandi(clip).contains(line)
        {
            return self.run_settings(editor, clip, line, cx);
        }
        let can_draw = !drum && editor.current_instrument().is_some();
        let active = can_draw && self.grid.run_tool.is_some();
        let mut lines = if drum || !editable {
            Vec::new()
        } else {
            editor.roll_glissandi(clip).to_vec()
        };
        if active && let Some(drag) = self.grid.run_drag.as_ref().filter(|d| d.clip == clip) {
            if let Some(old) = &drag.before {
                lines.retain(|l| l.id != old.id);
            }
            lines.extend(drag.preview.clone());
        }
        let clip_length = editor.length();
        let clip_start = editor.clip_start();
        let geometry = editable
            .then(|| self.grid.sung_geometry(editor, clip))
            .flatten();
        let overlay = self.grid.pitch_overlay(&geometry);
        let manual = editable
            && editor.is_singer()
            && super::roll_singing::clip_accepts_phonemes(editor.session(), clip);
        let show_static = manual && geometry.is_none();
        let timed = manual && geometry.is_some();
        let hit_overlay = overlay.clone();
        let handle_drag = self.grid.sung.drag.clone();
        let local_start = start - clip_start;
        // Index by storage order so a drag preview keeps the source note's words.
        let lyrics = (editable && editor.is_singer()).then(|| {
            editor
                .session()
                .midi_clip(clip)
                .into_iter()
                .flat_map(|clip| clip.notes.iter().enumerate())
                .filter(|(_, n)| {
                    (!n.lyric.is_empty() || !n.phonemes.is_empty())
                        && n.start < local_start + view_length
                        && n.start + n.length > local_start
                })
                .map(|(index, n)| {
                    (
                        index,
                        (
                            n.lyric.clone(),
                            if show_static {
                                n.phonemes.clone()
                            } else {
                                Vec::new()
                            },
                        ),
                    )
                })
                .collect::<std::collections::HashMap<_, _>>()
        });
        let beats = musical_beats(&signatures, start, end);
        let drawn_beats = beats.clone();
        let playhead = self.playhead.map(|position| position - clip_start);
        let pitches: Rc<[u8]> = rows.iter().map(|row| row.pitch).collect::<Vec<_>>().into();
        let row_count = rows.len();
        let shading: Vec<_> = rows
            .iter()
            .map(|row| (row.dark, row.period_start))
            .collect();
        let hit_pitches = pitches.clone();
        let hit_notes = notes.clone();
        let stroke = self
            .grid
            .drum_stroke
            .as_ref()
            .filter(|s| drum && s.clip == clip)
            .cloned();
        let track = editor.track();
        let keys = (!drum).then(|| editor.harmony().keys.clone());

        let tag_meter = signatures.clone();
        let tag_names = drag.filter(|drag| drag.moved()).map(|_| {
            rows.iter()
                .map(|row| (row.pitch, row.label.clone()))
                .collect::<Vec<_>>()
        });
        let keyboard = div()
            .w(key_width)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .children(rows.into_iter().map(|row| {
                let pitch = row.pitch;
                let sounding = self.audio.sounding(track, pitch);
                #[cfg(target_os = "android")]
                let sounding = sounding || self.midi.sounding(track, pitch);
                div()
                    .id(("roll-key", pitch as usize))
                    .flex_1()
                    .min_h_0()
                    .pl(px(4.))
                    .flex()
                    .items_center()
                    .bg(rgb(match (sounding, row.dark) {
                        (true, _) => palette().accent,
                        (false, true) => 0x20242c,
                        (false, false) => 0xd0d8e5,
                    }))
                    .text_color(rgb(if sounding {
                        palette().on_accent
                    } else if row.dark {
                        0xe0e8f5
                    } else {
                        0x20242c
                    }))
                    .text_size(rem * 0.625)
                    .child(super::picker_label::bounded_row_label(row.label, true))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.audition_pitch(pitch, AUDITION_VELOCITY, cx);
                    }))
            }));

        let grid = div()
            .id("note-grid")
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, cx| {
                        let grid = Grid {
                            area,
                            start: local_start,
                            length: view_length,
                            snap: &drawn_snap,
                            snap_ends,
                            pitches: &pitches,
                        };
                        paint_grid(window, grid, &shading, &drawn_beats, clip_start, playhead);
                        if !lines.is_empty() {
                            let accent = rgb(palette().accent).into();
                            super::roll_glissando::paint_runs(
                                window,
                                &lines,
                                clip_length,
                                grid.row_height(),
                                super::roll_glissando::RunStyle {
                                    accent,
                                    handles: active
                                        .then_some((px(10.), rgb(palette().sunken).into())),
                                },
                                |tick| grid.x(tick),
                                |pitch| grid.run_y(pitch),
                            );
                        }
                        let mask = rgb(palette().sunken).into();
                        region_tint(window, area, area.origin.x, grid.x(Ticks::ZERO), mask);
                        region_tint(
                            window,
                            area,
                            grid.x(clip_length),
                            area.origin.x + area.size.width,
                            mask,
                        );
                        let preview = drag.and_then(|drag| drag.note_edit(grid));
                        let translation = match preview {
                            Some((note, RollEdit::Move { delta, pitch }))
                                if drawn_selection.len() > 1 && drawn_selection.contains(&note) =>
                            {
                                let pitch = if drum {
                                    0
                                } else {
                                    i32::from(pitch) - i32::from(note.pitch)
                                };
                                Some(roll_translation(
                                    &drawn_selection,
                                    clip_length,
                                    delta,
                                    pitch,
                                ))
                            }
                            _ => None,
                        };
                        let draw_hit = |window: &mut Window, note: RollNote, selected: bool| {
                            if let Some(mut row) = grid.note_bounds(note) {
                                row.size.width = px(HIT_WIDTH);
                                paint_hit(
                                    window,
                                    row,
                                    note.velocity,
                                    selected,
                                    rgb(palette().accent).into(),
                                    rgb(palette().text).into(),
                                );
                            }
                        };
                        if let Some(stroke) = &stroke {
                            for &(pitch, start) in &stroke.hits {
                                draw_hit(
                                    window,
                                    RollNote {
                                        clip,
                                        index: 0,
                                        pitch,
                                        start,
                                        length: stroke.step,
                                        velocity: AUDITION_VELOCITY,
                                    },
                                    true,
                                );
                            }
                        }
                        let mut readout = None;
                        for &note in notes.iter() {
                            if stroke.as_ref().is_some_and(|s| s.erased.contains(&note)) {
                                continue;
                            }
                            let chosen = drawn_selection.contains(&note);
                            let drawn = if let Some((delta, pitch)) = translation.filter(|_| chosen)
                            {
                                RollNote {
                                    start: note.start + delta,
                                    pitch: (i32::from(note.pitch) + pitch) as u8,
                                    ..note
                                }
                            } else {
                                preview
                                    .filter(|(origin, _)| *origin == note)
                                    .map_or(note, |(_, edit)| edit.preview(note, clip_length))
                            };
                            if let Some((origin, edit)) = preview
                                && origin == note
                            {
                                readout = Some((drawn, edit));
                            }
                            if drawn.start < clip_length {
                                let mut visible = drawn;
                                visible.length = visible.length.min(clip_length - visible.start);
                                let outside_scale = keys.as_ref().is_some_and(|keys| {
                                    !keys
                                        .key_at(clip_start + visible.start)
                                        .contains_pitch_class(PitchClass::new(i32::from(
                                            visible.pitch,
                                        )))
                                });
                                if drum {
                                    draw_hit(window, visible, chosen)
                                } else {
                                    paint_note(
                                        window,
                                        cx,
                                        grid,
                                        visible,
                                        chosen,
                                        outside_scale,
                                        lyrics.as_ref().and_then(|words| words.get(&note.index)),
                                    );
                                }
                            }
                        }
                        if let Some(playback) = &playback {
                            for (index, note) in playback.iter().enumerate() {
                                if note.start >= local_start + view_length
                                    || note.start + note.length <= local_start
                                    || note.start >= clip_length
                                {
                                    continue;
                                }
                                let visible = RollNote {
                                    clip,
                                    index,
                                    start: note.start,
                                    length: note.length.min(clip_length - note.start),
                                    pitch: note.pitch,
                                    velocity: note.velocity,
                                };
                                if editable {
                                    if let Some(mut bounds) = grid.note_bounds(visible) {
                                        bounds.origin.y += bounds.size.height * 0.33;
                                        bounds.size.height =
                                            (bounds.size.height * 0.34).max(px(2.));
                                        window.paint_quad(fill(
                                            bounds,
                                            Hsla {
                                                a: 0.8,
                                                ..rgb(palette().warning).into()
                                            },
                                        ));
                                    }
                                } else if drum {
                                    draw_hit(window, visible, false)
                                } else {
                                    paint_note(window, cx, grid, visible, false, false, None);
                                }
                            }
                            if let (Some(bend), Some(&top_pitch)) =
                                (&pitch_trace, grid.pitches.first())
                            {
                                super::score_preview::PitchTrace {
                                    visible: local_start
                                        ..=(local_start + view_length).min(clip_length),
                                    top_pitch,
                                    top: grid.area.origin.y,
                                    row_height: grid.row_height(),
                                    color: rgb(palette().warning).into(),
                                }
                                .paint(
                                    window,
                                    playback,
                                    bend,
                                    |at| grid.x(at),
                                );
                            }
                        }
                        if manual && let Some(geometry) = &geometry {
                            geometry.paint_phonemes(window, cx, grid);
                            if let Some(drag) = drag
                                && let DragAction::Phoneme(note, boundary) = drag.action
                                && drag.moved()
                            {
                                boundary.paint(window, cx, grid, geometry, note, drag.current.x);
                            }
                        }
                        if let Some(overlay) = &overlay {
                            overlay.paint(window, grid, handle_drag.as_ref());
                        }
                        if let Some((note, edit)) = readout
                            && let Some(mut bounds) = grid.note_bounds(note)
                            && let Some((_, name)) = tag_names.as_ref().and_then(|names| {
                                names.iter().find(|(pitch, _)| *pitch == note.pitch)
                            })
                        {
                            if drum {
                                bounds.size.width = px(HIT_WIDTH);
                            }
                            let count = if translation.is_some() {
                                drawn_selection.len()
                            } else {
                                1
                            };
                            let lines = match edit {
                                RollEdit::Velocity(value) => vec![value.to_string()],
                                _ => super::roll_note::edit_lines(
                                    ui_language(),
                                    auris_i18n::messages::note_drag_title(
                                        ui_language(),
                                        name,
                                        count,
                                    ),
                                    &tag_meter,
                                    clip_start + note.start,
                                    note.length,
                                )
                                .into(),
                            };
                            super::roll_note::paint_readout(
                                window,
                                cx,
                                grid.area,
                                bounds,
                                &lines,
                                readout_style(),
                            );
                        }
                        if let Some(drag) =
                            drag.filter(|drag| matches!(drag.action, DragAction::Band))
                        {
                            let tint = Hsla {
                                a: 0.24,
                                ..rgb(palette().accent).into()
                            };
                            window.paint_quad(fill(band_bounds(drag.origin, drag.current), tint));
                        }
                    },
                )
                .size_full(),
            );
        #[cfg(target_os = "android")]
        let grid = grid.children(self.pins.tags(
            editor.session(),
            auris_session::prelude::CommentHost::Clip(clip),
            local_start,
            view_length,
            &hit_pitches,
        ));
        #[cfg(target_os = "android")]
        let grid = pinch_input(
            grid,
            clip,
            timeline.clone(),
            clip_bars,
            (visible_rows, total, drum),
            cx,
        );
        let grid =
            pointer_input_with_kind(grid, cx, move |view, area, phase, position, touch, cx| {
                #[cfg(target_os = "android")]
                if view.grid.pinch_center.is_some() {
                    return;
                }
                if matches!(phase, Pointer::Cancel) || !editable || !view.grid.layer.editable() {
                    view.grid.lyric_tap = None;
                    view.grid.defer_note_actions = false;
                }
                if !editable || !view.grid.layer.editable() {
                    return;
                }
                let grid = Grid {
                    area,
                    start: local_start,
                    length: view_length,
                    snap: &snap,
                    snap_ends,
                    pitches: &hit_pitches,
                };
                #[cfg(target_os = "android")]
                if view.pins.active {
                    view.pin_pointer(
                        auris_session::prelude::CommentHost::Clip(clip),
                        phase,
                        position,
                        area,
                        grid.tick(position.x),
                        local_start,
                        view_length,
                        grid.pitch(position.y),
                        |at| snap(at).position(at).max_zero().min(clip_length),
                        cx,
                    );
                    return;
                }
                if matches!(phase, Pointer::Start) {
                    view.grid.sung.drag = hit_overlay
                        .as_ref()
                        .filter(|_| !view.grid.velocity && view.grid.paste_into.is_none())
                        .and_then(|overlay| overlay.grab(grid, position, touch));
                }
                if let Some(mut drag) = view.grid.sung.drag.take() {
                    view.grid.lyric_tap = None;
                    view.grid.defer_note_actions = false;
                    drag.current = position;
                    match phase {
                        Pointer::Cancel => {}
                        Pointer::End => {
                            if drag.moved() {
                                view.edit(|editor| drag.commit(editor, grid), cx);
                            }
                        }
                        _ => view.grid.sung.drag = Some(drag),
                    }
                    cx.notify();
                    return;
                }
                if drum && let Some(tool) = view.grid.drum_tool {
                    if matches!(phase, Pointer::Cancel) {
                        view.grid.sung.drag = None;
                        view.grid.drum_stroke = None;
                    } else {
                        if matches!(phase, Pointer::Start) {
                            view.grid.drum_stroke = (Ticks::ZERO..clip_length)
                                .contains(&grid.tick(position.x))
                                .then(|| {
                                    DrumStroke::begin(clip, tool, grid, position.x, clip_length)
                                });
                        }
                        if let Some(stroke) =
                            view.grid.drum_stroke.as_mut().filter(|s| s.clip == clip)
                        {
                            stroke.sample(grid, position, clip_length, &hit_notes);
                        }
                        if matches!(phase, Pointer::End)
                            && let Some(stroke) = view.grid.drum_stroke.take()
                            && stroke.clip == clip
                        {
                            let mut added = false;
                            view.edit(
                                |editor| {
                                    added = stroke.commit(editor)?;
                                    Ok(())
                                },
                                cx,
                            );
                            if added {
                                view.note_placed();
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                if can_draw && let Some(tool) = view.grid.run_tool {
                    match phase {
                        Pointer::Start => {
                            view.grid.run_drag = view.editor.as_ref().ok().and_then(|editor| {
                                RunDrag::begin(editor, clip, grid, position, tool, touch)
                            });
                        }
                        Pointer::Move | Pointer::End => {
                            if tool == RunTool::Draw
                                && let Some(drag) = &mut view.grid.run_drag
                            {
                                drag.update(grid, position, clip_length);
                            }
                            if matches!(phase, Pointer::End)
                                && let Some(drag) = view.grid.run_drag.take()
                                && drag.clip == clip
                            {
                                if tool == RunTool::Settings {
                                    view.grid.run_menu = drag.before.map(|line| (clip, line));
                                } else {
                                    let after = drag.preview.filter(|line| {
                                        tool == RunTool::Erase || !is_silent_stub(line)
                                    });
                                    if drag.before.is_some() || after.is_some() {
                                        view.edit(
                                            |editor| {
                                                editor.commit_run(clip, drag.before.as_ref(), after)
                                            },
                                            cx,
                                        );
                                    }
                                }
                            }
                        }
                        Pointer::Cancel => view.grid.run_drag = None,
                    }
                    cx.notify();
                    return;
                }
                match phase {
                    Pointer::Start => {
                        let Some(pitch) = grid.pitch(position.y) else {
                            return;
                        };
                        let tick = grid.tick(position.x);
                        if view.grid.paste_into == Some(clip) {
                            view.grid.note_drag = Some(NoteDrag {
                                origin: position,
                                current: position,
                                action: DragAction::Paste,
                                scroll_origin: timeline.scroll_ticks,
                            });
                            return;
                        }
                        let held = hit_notes
                            .iter()
                            .rev()
                            .find(|note| {
                                note.pitch == pitch
                                    && tick >= note.start
                                    && tick
                                        < note.start
                                            + if drum { grid.hit_reach() } else { note.length }
                            })
                            .copied();
                        if let Some(note) = held
                            && !view.grid.selected.contains(&note)
                        {
                            // Adding lyric buttons above the roll moves the note under the
                            // finger. Keep the grid still until the second tap has landed.
                            #[cfg(target_os = "android")]
                            {
                                view.grid.defer_note_actions = view.grid.selected.is_empty()
                                    && !view.grid.velocity
                                    && view.editor.as_ref().is_ok_and(Editor::is_singer);
                            }
                            view.grid.selected = vec![note];
                        }
                        let action =
                            grid.note_action(held, position, view.grid.velocity, drum, clip_length);
                        let action = if timed
                            && view.grid.selected.len() == 1
                            && let DragAction::Move(note) = action
                            && let Ok(editor) = &view.editor
                            && let Some(boundary) =
                                sung::Boundary::grab(editor, note, grid, position.x, touch)
                        {
                            DragAction::Phoneme(note, boundary)
                        } else {
                            action
                        };
                        view.grid.note_drag = Some(NoteDrag {
                            origin: position,
                            current: position,
                            action,
                            scroll_origin: timeline.scroll_ticks,
                        });
                        if touch {
                            let executor = cx.background_executor().clone();
                            view.grid.hold = Some(cx.spawn(async move |view, cx| {
                                executor.timer(Duration::from_millis(500)).await;
                                let _ = view.update(cx, |view, cx| {
                                    if let Some(drag) = view.grid.note_drag.as_mut()
                                        && !drag.moved()
                                    {
                                        drag.action = DragAction::Band;
                                        view.grid.selected.clear();
                                        cx.notify();
                                    }
                                });
                            }));
                        }
                    }
                    Pointer::Move => {
                        let Some(drag) = &mut view.grid.note_drag else {
                            return;
                        };
                        drag.current = position;
                        if drag.moved() {
                            if let DragAction::Phoneme(note, _) = drag.action {
                                let delta = drag.current - drag.origin;
                                if delta.y.abs() > delta.x.abs() {
                                    drag.action = DragAction::Move(note);
                                }
                            }
                            view.grid.hold.take();
                            if matches!(drag.action, DragAction::Create) {
                                drag.action = if touch {
                                    DragAction::Pan
                                } else {
                                    DragAction::Band
                                };
                            }
                        }
                        match drag.action {
                            DragAction::Band => {
                                view.grid.selected =
                                    grid.notes_in_band(&hit_notes, drum, drag.origin, position);
                            }
                            DragAction::Pan => {
                                let mut moved = timeline.clone();
                                moved.scroll_ticks = drag.scroll_origin;
                                moved.scroll_by(drag.origin.x - position.x);
                                constrain_timeline(&mut moved, area.size.width, clip_bars);
                                view.grid.timeline = Some((clip, moved));
                            }
                            _ => {}
                        }
                    }
                    Pointer::End => {
                        view.grid.hold.take();
                        let Some(mut drag) = view.grid.note_drag.take() else {
                            return;
                        };
                        drag.current = position;
                        if let DragAction::Phoneme(note, boundary) = drag.action {
                            let delta = drag.current - drag.origin;
                            if delta.x.abs() >= px(3.) && delta.x.abs() >= delta.y.abs() {
                                view.grid.lyric_tap = None;
                                view.grid.defer_note_actions = false;
                                view.edit(
                                    |editor| boundary.commit(editor, note, grid.tick(position.x)),
                                    cx,
                                );
                                cx.notify();
                                return;
                            }
                            // Tapping a divider is still a note audition or lyric double tap.
                            drag.action = DragAction::Move(note);
                        }
                        #[cfg(target_os = "android")]
                        // GPUI can deliver a tap through its synthesized mouse events.
                        if let Ok(editor) = &view.editor
                            && let Some(note) =
                                view.grid
                                    .lyric_double_tap(editor, drag, std::time::Instant::now())
                        {
                            view.grid.defer_note_actions = false;
                            view.edit_note_lyric(note, cx);
                            cx.notify();
                            return;
                        }
                        #[cfg(target_os = "android")]
                        if view.grid.defer_note_actions {
                            if let Some(pending) = view.grid.lyric_tap {
                                let executor = cx.background_executor().clone();
                                cx.spawn(async move |view, cx| {
                                    executor.timer(LYRIC_TAP_INTERVAL).await;
                                    let _ = view.update(cx, |view, cx| {
                                        if view.grid.lyric_tap == Some(pending)
                                            && view.grid.note_drag.is_none()
                                        {
                                            view.grid.defer_note_actions = false;
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            } else {
                                view.grid.defer_note_actions = false;
                            }
                        }
                        if matches!(drag.action, DragAction::Paste) {
                            if !drag.moved()
                                && (Ticks::ZERO..clip_length).contains(&grid.tick(position.x))
                            {
                                view.grid.cancel_paste();
                                let mut pasted = Vec::new();
                                view.edit(
                                    |editor| {
                                        pasted = editor.paste_roll_notes(
                                            grid.cell_start(position.x, clip_length),
                                        )?;
                                        Ok(())
                                    },
                                    cx,
                                );
                                if view.message.is_none() {
                                    view.grid.selected = pasted;
                                }
                            }
                        } else if matches!(drag.action, DragAction::Band) {
                            view.grid.selected =
                                grid.notes_in_band(&hit_notes, drum, drag.origin, position);
                        } else if let Some((note, operation)) = drag.note_edit(grid) {
                            view.apply_roll_edit(note, operation, drum, cx);
                        } else if matches!(drag.action, DragAction::Create)
                            && !drag.moved()
                            && !view.grid.velocity
                            && (Ticks::ZERO..clip_length).contains(&grid.tick(position.x))
                            && let Some(pitch) = grid.pitch(position.y)
                        {
                            let start = grid.cell_start(position.x, clip_length);
                            view.grid.selected.clear();
                            let mut created = false;
                            view.edit(
                                |editor| {
                                    created = editor.toggle_roll_note(
                                        start,
                                        snap(grid.tick(position.x)).grid,
                                        pitch,
                                    )?;
                                    Ok(())
                                },
                                cx,
                            );
                            if created {
                                view.note_placed();
                                view.audition_pitch(pitch, AUDITION_VELOCITY, cx);
                            }
                        } else if !drag.moved() {
                            match drag.action {
                                DragAction::Move(note) | DragAction::Resize(note) => {
                                    view.audition_roll_note(note, AUDITION_VELOCITY, cx);
                                }
                                DragAction::Velocity(note) => {
                                    view.audition_roll_note(note, note.velocity, cx);
                                }
                                _ => {}
                            }
                        }
                    }
                    Pointer::Cancel => {
                        view.grid.hold.take();
                        if view.grid.note_drag.take().is_none() {
                            return;
                        }
                    }
                }
                cx.notify();
            });

        #[cfg(target_os = "android")]
        let lane = super::curve_lane::LaneWindow {
            clip,
            clip_start,
            clip_length,
            start,
            end,
            grid: cell,
            gutter: key_width,
            rem,
        };
        #[cfg(target_os = "android")]
        let curve = if editable {
            self.render_curve_lane(lane, cx)
        } else {
            self.grid
                .playback
                .borrow()
                .as_ref()
                .filter(|p| {
                    p.clip == clip
                        && p.revision == editor.session().revision()
                        && !p.bend.is_empty()
                })
                .map(|p| self.performed_bend_lane(lane, p.bend.clone()))
        };
        #[cfg(not(target_os = "android"))]
        let curve = None::<Div>;
        let tabs = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .children(ScoreLayer::TABS.map(|(layer, id, label)| {
                button(id, label.get(ui_language()))
                    .when(self.grid.layer == layer, |tab| {
                        tab.bg(rgb(palette().selected))
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.grid.switch_layer(layer);
                        #[cfg(target_os = "android")]
                        if !layer.editable() {
                            view.curve_lane = Default::default();
                        }
                        cx.notify();
                    }))
            }));
        let tools = if !editable {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(tabs)
                .child(self.roll_actions(visible_bar, &bars, selected, cx))
                .children(page_controls)
        } else {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .when(self.grid.menu.is_none(), |tools| tools.child(tabs))
                .gap(px(4.))
                .when(
                    !matches!(self.grid.menu, Some(RollMenu::Grid | RollMenu::Quantize)),
                    |tools| {
                        tools.child(self.roll_actions(visible_bar, &bars, selected.clone(), cx))
                    },
                )
                .when(self.grid.menu != Some(RollMenu::Edit), |tools| {
                    tools.child(self.roll_tools(
                        page_controls,
                        zoom,
                        grid_label,
                        cell,
                        selected.clone(),
                        cx,
                    ))
                })
                .children((self.grid.menu == Some(RollMenu::Edit)).then(|| {
                    self.roll_edit_menu(
                        *bars.start() + visible_bar as u32,
                        editor.clipboard(),
                        selected,
                        cx,
                    )
                }))
        };
        #[cfg(target_os = "android")]
        let tools = if self.pins.active {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(self.pin_toggle(cx))
                .child(super::controls::history_controls(cx))
        } else {
            tools
        };
        let grid = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(4.))
            .child(self.roll_ruler(
                (start, end),
                beats,
                signatures,
                key_width,
                TempoRow::new(editor.tempo_map().points(), (start, end), rem),
                cx,
            ))
            .child(if drum && row_count == 0 {
                use crate::editor::DrumRowsMode;
                let lang = ui_language();
                let message = if editor.drum_mode == DrumRowsMode::Used {
                    Key::DrumEditorNoHits
                } else {
                    Key::DrumEditorEmpty
                };
                let actions = div().flex().flex_wrap().gap(px(6.)).child(
                    button("drum-empty-all", Key::DrumEditorAllNotes.get(lang)).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.grid.cancel_grid_gesture();
                            view.grid.row_window = None;
                            view.lane_page = None;
                            if let Ok(editor) = &mut view.editor {
                                editor.drum_mode = DrumRowsMode::All;
                            }
                            cx.notify();
                        }),
                    ),
                );
                #[cfg(target_os = "android")]
                let actions = actions.child(
                    button("drum-empty-lanes", Key::MobileDrumLanes.get(lang)).on_click(
                        cx.listener(|view, _, _, cx| view.show_panel(Panel::DrumLanes, cx)),
                    ),
                );
                super::roll_drum::empty_rows(message.get(lang), actions).flex_1()
            } else {
                // Zoom changes the visible rows, never the height of the playing surface.
                div().flex().flex_1().min_h_0().child(keyboard).child(grid)
            })
            .children(curve);
        // A submenu must not inherit the offset of the scrolled tool list.
        let page = self.grid.menu.map_or(0, |menu| menu as usize + 1);
        let root = div().flex().flex_1().min_h_0().min_w_0();
        if rail {
            root.gap(gap)
                .child(
                    div()
                        .id(("roll-tool-rail", page))
                        .flex_none()
                        .w(rail_width)
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(tools),
                )
                .child(grid)
        } else {
            let root = root.flex_col().gap(px(4.));
            root.child(
                div()
                    .id(("roll-tool-shelf", page))
                    .when_some(split_tools.filter(|_| page == 0), |shelf, handle| {
                        shelf.track_scroll(handle)
                    })
                    .flex_none()
                    .max_h(shelf_height(rem, compact, self.grid.menu))
                    .overflow_y_scroll()
                    .child(tools),
            )
            .child(grid)
        }
    }

    fn octave_controls(
        &self,
        octave: i8,
        page_label: String,
        stacked: bool,
        cx: &Context<Self>,
    ) -> Div {
        let page = self.grid.pitch_page;
        let shift = |id, label, up| {
            let (target, next) = page.step(octave, up);
            let available = ROLL_OCTAVES.contains(&target);
            button(id, label)
                .when(!available, |view| view.opacity(0.45))
                .when(available, |view| {
                    view.on_click(cx.listener(move |view, _, _, cx| {
                        view.grid.forget_notes();
                        view.grid.row_window = None;
                        view.grid.octave = target;
                        view.grid.pitch_page = next;
                        cx.notify();
                    }))
                })
        };
        let navigation = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(shift("octave-down", "−", false))
            .child(div().min_w(px(65.)).text_center().child(page_label))
            .child(shift("octave-up", "+", true));
        div()
            .flex()
            .when(stacked, |group| group.flex_col())
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .child(navigation)
            .child(
                button(
                    "pitch-zoom",
                    if page == PitchPage::Full {
                        Key::MobilePitchZoom
                    } else {
                        Key::MobilePitchFull
                    }
                    .get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.grid.cancel_grid_gesture();
                    view.grid.row_window = None;
                    view.grid.pitch_page = if page == PitchPage::Full {
                        view.grid
                            .selected
                            .iter()
                            .find(|n| (n.pitch / 12) as i8 - 1 == octave)
                            .map_or(PitchPage::Lower, |n| PitchPage::for_pitch(n.pitch))
                    } else {
                        PitchPage::Full
                    };
                    cx.notify();
                })),
            )
    }

    fn run_settings(
        &self,
        editor: &Editor,
        clip: ClipId,
        line: &Glissando,
        cx: &Context<Self>,
    ) -> Div {
        let label = |key: Key| key.get(ui_language());
        let row = || div().flex().flex_wrap().gap(px(6.));
        let option = |key: Key, enabled: bool, next: Glissando| {
            let old = line.clone();
            button(label(key), label(key))
                .bg(rgb(if enabled {
                    palette().selected
                } else {
                    palette().raised
                }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| editor.commit_run(clip, Some(&old), Some(next.clone())),
                        cx,
                    );
                    if view.message.is_none() {
                        view.grid.run_menu = Some((clip, next.clone()));
                    }
                }))
        };
        let (key, chord) = line.path.first().map_or((PitchClasses::WHITE, None), |pt| {
            let position = editor.clip_start() + pt.at;
            let harmony = editor.harmony();
            (
                PitchClasses::of_key(harmony.key_at(position)),
                harmony.chord_at(position).map(PitchClasses::of_chord),
            )
        });
        let steps = row().children(step_choices(key, chord).into_iter().map(|(key, steps)| {
            option(
                key,
                line.steps == steps,
                Glissando {
                    steps,
                    ..line.clone()
                },
            )
        }));
        let holds = row().children(HOLDS.map(|(key, legato)| {
            option(
                key,
                (line.legato - legato).abs() < 1e-3,
                Glissando {
                    legato,
                    ..line.clone()
                },
            )
        }));
        let dynamics = row().children(DYNAMICS.map(|(key, velocity, velocity_end)| {
            option(
                key,
                (line.velocity - velocity).abs() < 1e-3
                    && (line.velocity_end - velocity_end).abs() < 1e-3,
                Glissando {
                    velocity,
                    velocity_end,
                    ..line.clone()
                },
            )
        }));
        let actions = row().children(
            [Key::MenuGlissandoBake, Key::MenuGlissandoRemove]
                .into_iter()
                .enumerate()
                .map(|(index, key)| {
                    let old = line.clone();
                    button(label(key), label(key)).on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| {
                                if index == 0 {
                                    editor.bake_run(clip, &old)
                                } else {
                                    editor.commit_run(clip, Some(&old), None)
                                }
                            },
                            cx,
                        );
                        view.grid.run_menu = None;
                        view.grid.run_tool = Some(RunTool::Draw);
                    }))
                }),
        );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(
                row()
                    .child(
                        button(
                            "close-run-menu",
                            auris_i18n::Key::WorkshopBack.get(ui_language()),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.grid.run_menu = None;
                            view.grid.run_tool = Some(RunTool::Draw);
                            cx.notify();
                        })),
                    )
                    .child(label(Key::MenuGlissando)),
            )
            .child(
                div()
                    .id("run-menu")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(12.))
                    .child(steps)
                    .child(holds)
                    .child(dynamics)
                    .child(actions),
            )
    }

    fn quantize_selection(&mut self, notes: &[RollNote], mode: Quantize, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        self.grid.menu = None;
        self.message = Some(match editor.quantize_roll_notes(notes, mode) {
            Ok(0) => Key::AlreadyOnTheGrid.get(ui_language()).into(),
            Ok(count) => auris_i18n::messages::notes_quantised(ui_language(), count).into(),
            Err(error) => error.to_string().into(),
        });
        self.refresh_selected_notes();
        cx.notify();
    }

    pub(super) fn roll_history(&mut self, action: fn(&mut Editor), cx: &mut Context<Self>) {
        self.edit(
            |editor| {
                action(editor);
                Ok(())
            },
            cx,
        );
        if self.grid.menu == Some(RollMenu::Adjust) {
            self.grid.forget_notes();
            self.grid.menu = Some(RollMenu::Edit);
        }
    }

    fn roll_tools(
        &self,
        page_controls: Option<Div>,
        zoom: Option<Div>,
        grid_label: &'static str,
        cell: Ticks,
        selected: Rc<[RollNote]>,
        cx: &Context<Self>,
    ) -> Div {
        let toggle = |menu| {
            cx.listener(move |view, _, _, cx| {
                view.grid.menu = (view.grid.menu != Some(menu)).then_some(menu);
                cx.notify();
            })
        };
        let children = match self.grid.menu {
            Some(RollMenu::Grid) => {
                let choices = [
                    PianoRollGrid::Smart,
                    PianoRollGrid::Bar,
                    PianoRollGrid::Beat,
                    PianoRollGrid::Division,
                    PianoRollGrid::Off,
                ]
                .into_iter()
                .chain(NOTE_GRIDS.map(|(choice, _, _)| choice));
                Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .children(zoom)
                        .children(choices.map(|division| {
                            let label = super::roll_grid::grid_label(division, ui_language());
                            button(label, label)
                                .px(px(6.))
                                .min_w(px(45.))
                                .justify_center()
                                .bg(rgb(if division == self.grid.preferences.piano_roll_grid {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.grid.preferences.piano_roll_grid = division;
                                    view.remember_roll_preferences();
                                    view.grid.menu = None;
                                    view.grid.note_drag = None;
                                    cx.notify();
                                }))
                        }))
                        .children([(Key::SnapAbsolute, false), (Key::SnapRelative, true)].map(
                            |(key, relative)| {
                                let label = key.get(ui_language());
                                button(label, label)
                                    .px(px(6.))
                                    .when(
                                        self.grid.preferences.relative_note_snap == relative,
                                        |b| b.bg(rgb(palette().selected)),
                                    )
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.grid.preferences.relative_note_snap = relative;
                                        view.remember_roll_preferences();
                                        cx.notify();
                                    }))
                            },
                        ))
                        .child(
                            button("snap-ends", Key::SnapNoteLengthsShort.get(ui_language()))
                                .px(px(6.))
                                .when(self.grid.preferences.snap_note_lengths, |b| {
                                    b.bg(rgb(palette().selected))
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.grid.preferences.snap_note_lengths =
                                        !view.grid.preferences.snap_note_lengths;
                                    view.remember_roll_preferences();
                                    cx.notify();
                                })),
                        )
                        .when(cfg!(target_os = "android"), |row| {
                            row.child(
                                button("note-haptics", Key::MobileNoteHaptics.get(ui_language()))
                                    .min_h(px(super::TOUCH_TARGET))
                                    .when(self.grid.preferences.note_haptics, |b| {
                                        b.bg(rgb(palette().selected))
                                    })
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.grid.preferences.note_haptics =
                                            !view.grid.preferences.note_haptics;
                                        view.remember_roll_preferences();
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            button("close-grid", Key::Close.get(ui_language()))
                                .on_click(toggle(RollMenu::Grid)),
                        ),
                )
            }
            Some(RollMenu::Quantize) => self.editor.as_ref().ok().map(|editor| {
                let grid = editor.project().grid;
                let row = || div().flex().flex_wrap().items_center().gap(px(5.));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(row().child(Key::Grid.get(ui_language())).children(
                        super::roll_grid::GRID_CHOICES.map(|(label, raw)| {
                            let label = if label == super::roll_grid::GRID_OFF_LABEL {
                                Key::GridFree.get(ui_language())
                            } else {
                                label
                            };
                            button(label, label)
                                .px(px(7.))
                                .when(grid == Ticks(raw), |b| b.bg(rgb(palette().selected)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(
                                        |editor| {
                                            editor.set_project_grid(Ticks(raw));
                                            Ok(())
                                        },
                                        cx,
                                    );
                                }))
                        }),
                    ))
                    .child(
                        row()
                            .children(super::roll_note::quantize_commands(editor.is_drum()).map(
                                |(key, mode)| {
                                    let label = key.get(ui_language());
                                    let selection = selected.clone();
                                    button(label, label)
                                        .px(px(7.))
                                        .when(selection.is_empty(), |b| b.opacity(0.45))
                                        .when(!selection.is_empty(), |b| {
                                            b.on_click(cx.listener(move |view, _, _, cx| {
                                                view.quantize_selection(&selection, mode, cx);
                                            }))
                                        })
                                },
                            ))
                            .child(
                                button("close-quantize", Key::Close.get(ui_language()))
                                    .on_click(toggle(RollMenu::Quantize)),
                            ),
                    )
            }),
            Some(RollMenu::Phonemes) => match selected.as_ref() {
                [note] => self.phoneme_controls(*note, cx),
                _ => None,
            },
            Some(RollMenu::Ornaments) => (self.editor.as_ref().is_ok_and(Editor::is_singer)
                && selected.len() == 1)
                .then(|| {
                    sung::ornament_buttons(
                        div().flex().flex_wrap().gap(px(6.)),
                        self,
                        selected[0],
                        cx,
                    )
                }),
            Some(RollMenu::Adjust) => {
                (!selected.is_empty()).then(|| {
                    let drums = self.editor.as_ref().is_ok_and(Editor::is_drum);
                    let action = |label: &'static str, command: NoteCommand| {
                        let notes = selected.clone();
                        button(label, label).px(px(7.)).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.run_note_command(&notes, command, cx);
                            },
                        ))
                    };
                    let row = || div().flex().flex_wrap().items_center().gap(px(5.));
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(row().children(super::roll_note::pitch_commands(drums).map(
                            |(key, step)| action(key.get(ui_language()), NoteCommand::Pitch(step)),
                        )))
                        .child(
                            row()
                                .child(action("←", NoteCommand::Nudge(Ticks::ZERO - cell)))
                                .child(grid_label)
                                .child(action("→", NoteCommand::Nudge(cell)))
                                .children(super::roll_note::DYNAMICS.map(|(name, value)| {
                                    action(name, NoteCommand::Dynamics(value))
                                })),
                        )
                })
            }
            Some(RollMenu::Edit) | None => None,
        };
        if matches!(
            self.grid.menu,
            Some(RollMenu::Adjust | RollMenu::Grid | RollMenu::Quantize)
        ) {
            return children.unwrap_or_else(div);
        }
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(page_controls)
                    .when(self.editor.as_ref().is_ok_and(Editor::is_singer), |bar| {
                        let visible = !self.grid.preferences.hide_sung_pitch;
                        bar.child(
                            button("roll-sung-pitch", Key::SingerPitchCurve.get(ui_language()))
                                .bg(rgb(if visible {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.grid.toggle_sung_pitch();
                                    view.remember_roll_preferences();
                                    cx.notify();
                                })),
                        )
                    })
                    .when(
                        self.editor.as_ref().is_ok_and(|editor| editor.is_drum()),
                        |mut bar| {
                            for (id, label, tool) in [
                                (
                                    "paint-hits",
                                    auris_i18n::Key::MobilePaint.get(ui_language()),
                                    DrumTool::Paint,
                                ),
                                (
                                    "erase-hits",
                                    auris_i18n::Key::MobileErase.get(ui_language()),
                                    DrumTool::Erase,
                                ),
                            ] {
                                let active = self.grid.drum_tool == Some(tool);
                                bar = bar.child(
                                    button(id, label)
                                        .bg(rgb(if active {
                                            palette().selected
                                        } else {
                                            palette().raised
                                        }))
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.grid.forget_notes();
                                            view.grid.velocity = false;
                                            view.grid.menu = None;
                                            view.grid.drum_tool = (!active).then_some(tool);
                                            cx.notify();
                                        })),
                                );
                            }
                            bar
                        },
                    )
                    .when(
                        self.editor.as_ref().is_ok_and(|editor| {
                            !editor.is_drum() && editor.current_instrument().is_some()
                        }),
                        |bar| {
                            let mut bar = bar;
                            for (id, label, tool) in [
                                (
                                    "glissando",
                                    Key::MenuGlissando.get(ui_language()),
                                    RunTool::Draw,
                                ),
                                (
                                    "run-settings",
                                    auris_i18n::Key::MobileRunSettings.get(ui_language()),
                                    RunTool::Settings,
                                ),
                                (
                                    "erase-run",
                                    auris_i18n::Key::MobileEraseRun.get(ui_language()),
                                    RunTool::Erase,
                                ),
                            ] {
                                if tool != RunTool::Draw && self.grid.run_tool.is_none() {
                                    continue;
                                }
                                let active = self.grid.run_tool == Some(tool);
                                bar = bar.child(
                                    button(id, label)
                                        .bg(rgb(if active {
                                            palette().selected
                                        } else {
                                            palette().raised
                                        }))
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.grid.forget_notes();
                                            view.grid.velocity = false;
                                            view.grid.menu = None;
                                            view.grid.run_tool = (!active).then_some(tool);
                                            cx.notify();
                                        })),
                                );
                            }
                            bar
                        },
                    )
                    .child(
                        button(
                            "grid-division",
                            format!("{} {grid_label}", Key::Grid.get(ui_language())),
                        )
                        .px(px(9.))
                        .on_click(toggle(RollMenu::Grid)),
                    )
                    .child(
                        button("quantize", Key::CmdQuantize.get(ui_language()))
                            .px(px(9.))
                            .on_click(toggle(RollMenu::Quantize)),
                    ),
            )
            .children(children)
    }

    fn run_note_command(
        &mut self,
        selected: &[RollNote],
        command: NoteCommand,
        cx: &mut Context<Self>,
    ) {
        self.edit(|editor| editor.command_roll_notes(selected, command), cx);
        if self.message.is_some() {
            return;
        }
        if matches!(command, NoteCommand::Cut) {
            self.grid.forget_notes();
            return;
        }
        self.grid.selected = selected.to_vec();
        self.refresh_selected_notes();
        let (Ok(editor), Some(first)) = (&self.editor, self.grid.selected.first()) else {
            return;
        };
        if matches!(command, NoteCommand::Pitch(_)) {
            if editor.is_drum() {
                self.lane_page = editor
                    .octave_rows(self.grid.octave)
                    .iter()
                    .position(|row| row.pitch == first.pitch)
                    .map(|index| (editor.track(), self.grid.drum_zoom.page(index)));
            } else {
                self.grid.reveal_pitch(first.pitch);
            }
        } else if matches!(command, NoteCommand::Nudge(_))
            && let Some(bars) = editor.roll_bars()
        {
            let bar = editor
                .signatures()
                .bar_of(editor.clip_start() + first.start)
                .clamp(*bars.start(), *bars.end());
            if self.grid.bar != (bar - bars.start()) as usize {
                self.grid.bar = (bar - bars.start()) as usize;
                self.grid.timeline = None;
            }
        }
    }

    pub(super) fn roll_note_action(&mut self, action: SelectionAction, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        if action == SelectionAction::Cancel {
            if self.grid.paste_into.take().is_some() {
                self.message = None;
                cx.notify();
            }
            return;
        }
        let Some(clip) = editor.roll_clip() else {
            return;
        };
        if !self.grid.layer.editable()
            || self.grid.defer_note_actions
            || self.grid.note_drag.is_some()
            || self.grid.drum_stroke.is_some()
            || self.grid.run_drag.is_some()
            || self.grid.sung.drag.is_some()
        {
            return;
        }
        if action == SelectionAction::Paste
            && !matches!(editor.clipboard(), Clipboard::Notes(notes) if !notes.is_empty())
        {
            return;
        }
        let selected = self.grid.selected.clone();
        if !matches!(action, SelectionAction::SelectAll | SelectionAction::Paste)
            && (selected.is_empty() || selected.iter().any(|note| note.clip != clip))
        {
            return;
        }
        if self.grid.paste_into.take().is_some() {
            self.message = None;
        }
        match action {
            SelectionAction::Transpose(step) => {
                self.run_note_command(&selected, NoteCommand::Pitch(step), cx)
            }
            SelectionAction::Quantize => self.quantize_selection(&selected, Quantize::Starts, cx),
            SelectionAction::Nudge(right) => {
                let step = self.grid.visible_step.get();
                if step > Ticks::ZERO {
                    self.run_note_command(
                        &selected,
                        NoteCommand::Nudge(if right { step } else { Ticks::ZERO - step }),
                        cx,
                    );
                }
            }
            SelectionAction::Join | SelectionAction::Loop | SelectionAction::Split => return,
            SelectionAction::SelectAll => {
                self.grid.forget_notes();
                self.grid.drum_tool = None;
                self.grid.run_tool = None;
                self.grid.selected = editor.roll_notes().collect();
                cx.notify();
            }
            SelectionAction::Cut => self.run_note_command(&selected, NoteCommand::Cut, cx),
            SelectionAction::Copy => {
                self.edit(|editor| editor.copy_roll_notes(&selected), cx);
                if self.message.is_none() {
                    self.message = Some(Key::MobileNotesCopied.get(ui_language()).into());
                }
            }
            SelectionAction::Duplicate => {
                let mut copies = Vec::new();
                self.edit(
                    |editor| {
                        copies = editor.duplicate_roll_notes(&selected)?;
                        Ok(())
                    },
                    cx,
                );
                if self.message.is_none() {
                    self.grid.selected = copies;
                    self.grid.menu = None;
                }
            }
            SelectionAction::Delete => {
                self.edit(|editor| editor.remove_roll_notes(&selected), cx);
                if self.message.is_none() {
                    self.grid.forget_notes();
                }
            }
            SelectionAction::Paste => {
                self.grid.cancel_grid_gesture();
                self.grid.drum_tool = None;
                self.grid.run_tool = None;
                self.grid.paste_into = Some(clip);
                self.grid.menu = None;
                self.message = Some(Key::MobilePasteHint.get(ui_language()).into());
                cx.notify();
            }
            SelectionAction::Cancel => unreachable!(),
        }
    }

    fn roll_edit_menu(
        &self,
        bar: u32,
        clipboard: &Clipboard,
        selected: Rc<[RollNote]>,
        cx: &Context<Self>,
    ) -> Div {
        let can_copy = !selected.is_empty();
        let can_paste_notes = matches!(clipboard, Clipboard::Notes(notes) if !notes.is_empty());
        let action_button = |id, label, enabled: bool, action| {
            button(id, label)
                .when(!enabled, |button| button.opacity(0.45))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |view, _, _, cx| {
                        view.roll_note_action(action, cx);
                    }))
                })
        };
        let cut = action_button(
            "cut-notes",
            Key::MenuCut.get(ui_language()),
            can_copy,
            SelectionAction::Cut,
        );
        let copy = action_button(
            "copy-notes",
            Key::MenuCopy.get(ui_language()),
            can_copy,
            SelectionAction::Copy,
        );
        let duplicate = action_button(
            "duplicate-notes",
            Key::MenuDuplicate.get(ui_language()),
            can_copy,
            SelectionAction::Duplicate,
        );
        let paste = action_button(
            "paste-notes",
            Key::MenuPaste.get(ui_language()),
            can_paste_notes,
            SelectionAction::Paste,
        );
        let bar_buttons = [
            ("copy-bar", Key::MenuCopy.get(ui_language()), BarEdit::Copy),
            (
                "paste-bar",
                Key::MenuPaste.get(ui_language()),
                BarEdit::Paste,
            ),
            (
                "duplicate-bar",
                Key::MenuDuplicate.get(ui_language()),
                BarEdit::Duplicate,
            ),
            (
                "insert-bar",
                auris_i18n::Key::MobileInsert.get(ui_language()),
                BarEdit::Insert,
            ),
            (
                "delete-bar",
                Key::MenuDelete.get(ui_language()),
                BarEdit::Delete,
            ),
        ]
        .map(|(id, label, operation)| {
            let enabled =
                !matches!(operation, BarEdit::Paste) || matches!(clipboard, Clipboard::ClipTime(_));
            button(id, label)
                .when(!enabled, |button| button.opacity(0.45))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(|editor| editor.edit_bar(bar, operation), cx);
                        if view.message.is_some() {
                            return;
                        }
                        if matches!(operation, BarEdit::Copy) {
                            view.message = Some(
                                auris_i18n::messages::mobile_bar_copied(ui_language(), bar).into(),
                            );
                            return;
                        }
                        view.grid.menu = None;
                        view.grid.timeline = None;
                        view.grid.selected.clear();
                        let current_bar = bar + u32::from(matches!(operation, BarEdit::Duplicate));
                        view.grid.bar = view
                            .editor
                            .as_ref()
                            .ok()
                            .and_then(Editor::roll_bars)
                            .map_or(0, |bars| current_bar.saturating_sub(*bars.start()) as usize);
                    }))
                })
        });
        let row = || div().flex().items_center().flex_wrap().gap(px(6.));
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                row()
                    .child(
                        button(
                            "select-all-notes",
                            Key::MenuSelectAllNotes.get(ui_language()),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.roll_note_action(SelectionAction::SelectAll, cx);
                        })),
                    )
                    .child(
                        button(
                            "adjust-notes",
                            format!("{}…", Key::GroupNotes.get(ui_language())),
                        )
                        .when(!can_copy, |b| b.opacity(0.45))
                        .when(can_copy, |b| {
                            b.on_click(cx.listener(|view, _, _, cx| {
                                view.grid.menu = Some(RollMenu::Adjust);
                                cx.notify();
                            }))
                        }),
                    )
                    .child(cut)
                    .child(copy)
                    .child(paste)
                    .child(duplicate),
            )
            .child(
                row()
                    .child(format!("{} {bar}", Key::SnapBar.get(ui_language())))
                    .children(bar_buttons)
                    .children({
                        #[cfg(target_os = "android")]
                        let toggle = Some(self.pin_toggle(cx));
                        #[cfg(not(target_os = "android"))]
                        let toggle = None::<crate::gpui::Stateful<Div>>;
                        toggle
                    }),
            )
    }

    fn apply_roll_edit(
        &mut self,
        note: RollNote,
        operation: RollEdit,
        drum: bool,
        cx: &mut Context<Self>,
    ) {
        let is_move = matches!(operation, RollEdit::Move { .. });
        let group = self.grid.selected.len() > 1 && self.grid.selected.contains(&note);
        if let RollEdit::Move { delta, pitch } = operation
            && group
        {
            let selected = self.grid.selected.clone();
            let pitch = if drum {
                0
            } else {
                i32::from(pitch) - i32::from(note.pitch)
            };
            self.edit(|editor| editor.move_roll_notes(&selected, delta, pitch), cx);
        } else {
            self.edit(|editor| editor.edit_roll_note(note, operation), cx);
        }
        self.refresh_selected_notes();
        if is_move && self.message.is_none() {
            if group {
                self.audition_selection(&self.grid.selected.clone(), cx);
            } else if let Some(current) = self
                .editor
                .as_ref()
                .ok()
                .and_then(|editor| editor.roll_notes().nth(note.index))
            {
                self.audition_roll_note(current, AUDITION_VELOCITY, cx);
            }
        }
    }

    fn refresh_selected_notes(&mut self) {
        let Ok(editor) = &self.editor else { return };
        let active: Vec<_> = editor.roll_notes().collect();
        self.grid.selected.retain_mut(|note| {
            let Some(current) = active
                .get(note.index)
                .filter(|current| current.clip == note.clip)
            else {
                return false;
            };
            *note = *current;
            true
        });
    }

    fn roll_actions(
        &self,
        bar: usize,
        bars: &RangeInclusive<u32>,
        selected: Rc<[RollNote]>,
        cx: &Context<Self>,
    ) -> Div {
        let selected = if self.grid.defer_note_actions {
            Rc::from([])
        } else {
            selected
        };
        let step = |label, target| {
            button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                view.grid.bar = target;
                view.grid.timeline = None;
                view.grid.selected.clear();
                cx.notify();
            }))
        };
        let velocity_mode = self.grid.velocity;
        let bar_number = *bars.start() + bar as u32;
        let bar_count = (bars.end() - bars.start() + 1) as usize;
        let position = if *bars.start() == 1 {
            format!(
                "{} {bar_number} / {bar_count}",
                Key::SnapBar.get(ui_language())
            )
        } else {
            format!("{} {bar_number}", Key::SnapBar.get(ui_language()))
        };
        if !self.grid.layer.editable() {
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .gap_y(px(4.))
                .children(
                    bar.checked_sub(1)
                        .map(|previous| step(Key::MobilePrevious.get(ui_language()), previous)),
                )
                .child(position)
                .children(
                    (bar + 1 < bar_count)
                        .then(|| step(Key::MobileNext.get(ui_language()), bar + 1)),
                );
        }
        let undo = button("roll-undo", auris_i18n::Key::CmdUndo.get(ui_language()))
            .on_click(cx.listener(|view, _, _, cx| view.roll_history(Editor::undo, cx)));
        let redo = button("roll-redo", auris_i18n::Key::CmdRedo.get(ui_language()))
            .on_click(cx.listener(|view, _, _, cx| view.roll_history(Editor::redo, cx)));
        // Replace navigation while editing so twelve key labels still fit on phones.
        if matches!(self.grid.menu, Some(RollMenu::Edit | RollMenu::Adjust)) {
            return div()
                .flex()
                .flex_wrap()
                .gap_x(px(6.))
                .gap_y(px(4.))
                .items_center()
                .child(
                    button("finish-note-edit", Key::Close.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.grid.menu = None;
                            cx.notify();
                        }),
                    ),
                )
                .when(self.grid.menu == Some(RollMenu::Adjust), |row| {
                    row.child(
                        button("back-to-edit", Key::GroupEdit.get(ui_language())).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.grid.menu = Some(RollMenu::Edit);
                                cx.notify();
                            }),
                        ),
                    )
                })
                .child(undo)
                .child(redo)
                .child(format!("{} · {}", position, selected.len()));
        }
        #[cfg(target_os = "android")]
        let lyric = super::singer::lyric_button(self.editor.as_ref().ok(), &selected, cx);
        #[cfg(not(target_os = "android"))]
        let lyric = None::<crate::gpui::AnyElement>;
        #[cfg(target_os = "android")]
        let midi_list = [self.event_list_button(cx), self.curve_menu_button(cx)];
        #[cfg(not(target_os = "android"))]
        let midi_list: [crate::gpui::AnyElement; 0] = [];
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(6.))
                    .gap_y(px(4.))
                    .children(
                        bar.checked_sub(1)
                            .map(|previous| step(Key::MobilePrevious.get(ui_language()), previous)),
                    )
                    .child(position)
                    .children(
                        (bar + 1 < bar_count)
                            .then(|| step(Key::MobileNext.get(ui_language()), bar + 1)),
                    )
                    .child(
                        button("add-bar", format!("+ {}", Key::SnapBar.get(ui_language())))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.extend_clip(), cx);
                                if view.message.is_none() {
                                    view.grid.bar = bar_count;
                                    view.grid.timeline = None;
                                }
                            })),
                    )
                    .child(
                        button(
                            "arrangement",
                            auris_i18n::Key::MenuArrangement.get(ui_language()),
                        )
                        .on_click(
                            cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx)),
                        ),
                    )
                    .children(super::part::edit_part_button(
                        self.editor.as_ref().ok(),
                        Panel::Roll,
                        cx,
                    ))
                    .child(
                        button(
                            "roll-edit",
                            if self.grid.paste_into.is_some() {
                                auris_i18n::Key::MobileCancelPaste.get(ui_language())
                            } else {
                                Key::GroupEdit.get(ui_language())
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            if view.grid.paste_into.is_some() {
                                view.grid.cancel_paste();
                                view.message = None;
                            } else {
                                view.grid.menu = (view.grid.menu != Some(RollMenu::Edit))
                                    .then_some(RollMenu::Edit);
                            }
                            cx.notify();
                        })),
                    )
                    .children(midi_list),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(6.))
                    .gap_y(px(4.))
                    .child(
                        button("velocity", Key::ToolVelocity.get(ui_language()))
                            .bg(rgb(if velocity_mode {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.grid.drum_tool = None;
                                view.grid.run_tool = None;
                                view.grid.sung.drag = None;
                                view.grid.drum_stroke = None;
                                view.grid.run_drag = None;
                                view.grid.velocity = !view.grid.velocity;
                                cx.notify();
                            })),
                    )
                    .child(undo)
                    .child(redo)
                    .when(
                        selected.len() > 1 || self.audio.previewing_selection(),
                        |row| {
                            let stop = self.audio.previewing_selection();
                            let label = if stop {
                                Key::TimbreMapStop
                            } else {
                                Key::PhysicalAudition
                            };
                            let notes = selected.clone();
                            row.child(
                                button("audition-selection", label.get(ui_language())).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        if view.audio.previewing_selection() {
                                            view.release_audition();
                                            cx.notify();
                                        } else if !stop {
                                            view.audition_selection(&notes, cx);
                                        }
                                    }),
                                ),
                            )
                        },
                    )
                    .children(lyric)
                    .when(
                        selected.len() == 1
                            && self.editor.as_ref().is_ok_and(|editor| {
                                !editor
                                    .session()
                                    .phoneme_boundaries(selected[0].clip, selected[0].index)
                                    .is_empty()
                            }),
                        |row| {
                            row.child(
                                button(
                                    "phoneme-timing",
                                    Key::MobilePhonemeTiming.get(ui_language()),
                                )
                                .when(self.grid.menu == Some(RollMenu::Phonemes), |b| {
                                    b.bg(rgb(palette().selected))
                                })
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.grid.menu = (view.grid.menu
                                            != Some(RollMenu::Phonemes))
                                        .then_some(RollMenu::Phonemes);
                                        view.grid.phoneme_preview = None;
                                        cx.notify();
                                    },
                                )),
                            )
                        },
                    )
                    .when(
                        self.editor.as_ref().is_ok_and(Editor::is_singer) && selected.len() == 1,
                        |row| {
                            row.child(
                                button(
                                    "ornaments",
                                    auris_i18n::Key::MobileOrnaments.get(ui_language()),
                                )
                                .bg(rgb(if self.grid.menu == Some(RollMenu::Ornaments) {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.grid.menu = (view.grid.menu
                                            != Some(RollMenu::Ornaments))
                                        .then_some(RollMenu::Ornaments);
                                        cx.notify();
                                    },
                                )),
                            )
                        },
                    )
                    .children((!selected.is_empty()).then(|| {
                        button(
                            "delete-note",
                            auris_i18n::Key::MenuDelete.get(ui_language()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.roll_note_action(SelectionAction::Delete, cx);
                        }))
                    })),
            )
    }

    fn roll_ruler(
        &self,
        visible: (Ticks, Ticks),
        beats: Rc<[Beat]>,
        signatures: Rc<SignatureMap>,
        key_width: Pixels,
        tempo: TempoRow,
        cx: &Context<Self>,
    ) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let end_of_song = editor.timeline_end();
        let region = editor.loop_region().filter(|_| editor.cycle_enabled());
        let length = (visible.1 - visible.0).max(Ticks(1));
        let shown = self
            .grid
            .ruler_gesture
            .preview(end_of_song, &signatures)
            .or(region);
        let ruler = beat_ruler(
            "loop-ruler",
            visible,
            &beats,
            &signatures,
            shown,
            self.playhead,
            tempo,
        );
        let ruler = pointer_input(ruler, cx, move |view, area, phase, position, cx| {
            let tick =
                (visible.0 + tick_in_bar(area, position.x, length)).min(visible.1 - Ticks(1));
            if let Some(action) =
                view.grid
                    .ruler_gesture
                    .update(phase, position.x, tick, end_of_song, &signatures)
            {
                view.timeline_action(action, visible, area.size.width, cx);
            }
        });
        div()
            .flex()
            .flex_shrink_0()
            .child(
                div()
                    .w(key_width)
                    .flex_shrink_0()
                    .text_size(crate::gpui::rems(12. / 16.))
                    .h(px(30.))
                    .child(super::picker_label::bounded_row_label(
                        Key::InspectorLoop.get(ui_language()),
                        true,
                    )),
            )
            .child(ruler)
    }
}

#[derive(Clone, Copy)]
struct Beat {
    start: Ticks,
    end: Ticks,
    number: u32,
}

fn beat_ruler(
    id: &'static str,
    visible: (Ticks, Ticks),
    beats: &[Beat],
    signatures: &SignatureMap,
    shown: Option<(Ticks, Ticks)>,
    playhead: Option<Ticks>,
    tempo: TempoRow,
) -> crate::gpui::Stateful<Div> {
    let length = (visible.1 - visible.0).max(Ticks(1));
    let fraction =
        |tick: Ticks| ((tick - visible.0).raw() as f32 / length.raw() as f32).clamp(0., 1.);
    let labels = super::ruler_labels::RollLabels::new(
        signatures,
        visible,
        beats.iter().map(|beat| (beat.start, beat.number)),
    );
    div()
        .id(id)
        .relative()
        .flex_1()
        .h(px(30.) + tempo.height())
        .overflow_hidden()
        .bg(rgb(palette().surface))
        .children(beats.iter().map(|beat| {
            let from = fraction(beat.start);
            let to = fraction(beat.end);
            let active = shown.is_some_and(|(a, b)| a < beat.end && b > beat.start);
            div()
                .absolute()
                .left(relative(from))
                .w(relative(to - from))
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .border_l_1()
                .border_color(rgb(palette().border))
                .bg(rgb(if active {
                    palette().selected
                } else {
                    palette().surface
                }))
        }))
        .child(
            canvas(
                |_, _, _| {},
                move |area, (), window, cx| {
                    let beats = tempo.paint(window, cx, area);
                    labels.paint(window, cx, beats, visible);
                },
            )
            .absolute()
            .size_full(),
        )
        .children(
            playhead
                .filter(|tick| (visible.0..visible.1).contains(tick))
                .map(|tick| {
                    div()
                        .absolute()
                        .left(relative(fraction(tick)))
                        .w(px(2.))
                        .h_full()
                        .bg(rgb(palette().playhead))
                }),
        )
}

fn beat_at(signatures: &SignatureMap, tick: Ticks) -> (Ticks, Ticks) {
    let start = signatures.bar_floor(tick);
    let length = signatures.signature_at(start).ticks_per_beat();
    (start + (tick - start).snap_floor(length), length)
}

fn musical_beats(signatures: &SignatureMap, start: Ticks, end: Ticks) -> Rc<[Beat]> {
    let (mut at, _) = beat_at(signatures, start);
    let mut beats = Vec::new();
    while at < end {
        let bar = signatures.bar_floor(at);
        let length = signatures.signature_at(bar).ticks_per_beat();
        beats.push(Beat {
            start: at,
            end: at + length,
            number: ((at - bar).raw() / length.raw()) as u32 + 1,
        });
        at += length;
    }
    beats.into()
}

#[cfg(target_os = "android")]
fn pinch_input(
    surface: crate::gpui::Stateful<Div>,
    clip: ClipId,
    timeline: TimelineView,
    clip_bars: (Ticks, Ticks),
    (rows, total, drum): (RowWindow, usize, bool),
    cx: &Context<PianoRoll>,
) -> crate::gpui::Stateful<Div> {
    use crate::gpui::TouchPhase;

    pinch_surface(surface, cx, move |view, area, event, cx| {
        match event.phase {
            TouchPhase::Started if area.contains(&event.position) => {
                view.grid.pinch_center = Some((
                    event.position,
                    gpui_mobile::android::pinch_span(),
                    timeline.clone(),
                    rows,
                    f32::from(area.size.height).max(1.),
                ));
                view.grid.cancel_grid_gesture();
            }
            TouchPhase::Moved => {
                let Some((origin, span, mut scaled, initial, height)) =
                    view.grid.pinch_center.clone()
                else {
                    return;
                };
                let current = gpui_mobile::android::pinch_span();
                let sx = super::track_viewport::scale(span.0, current.0);
                let sy = super::track_viewport::scale(span.1, current.1);
                let y = f32::from(origin.y - area.origin.y) / height;
                let moved = f32::from(event.position.y - area.origin.y) / height;
                let next = initial.gesture(total, y, moved, sy);
                if next != initial || view.grid.row_window.is_some() {
                    view.grid.row_window = Some((clip, next));
                    if drum {
                        view.lane_page = Some((
                            view.editor.as_ref().expect("open editor").track(),
                            view.grid.drum_zoom.page(next.first),
                        ));
                    } else {
                        view.grid.octave = ((127 - next.first - next.count / 2) / 12) as i8 - 1;
                    }
                }
                if sx != 1. {
                    scaled.zoom_by(sx, origin.x - area.origin.x);
                }
                scaled.scroll_by(origin.x - event.position.x);
                constrain_timeline(&mut scaled, area.size.width, clip_bars);
                view.grid.timeline = Some((clip, scaled));
            }
            TouchPhase::Ended | TouchPhase::Cancelled => view.grid.pinch_center = None,
            _ => return,
        }
        cx.notify();
    })
}

#[cfg(target_os = "android")]
pub(super) fn pinch_surface(
    surface: crate::gpui::Stateful<Div>,
    cx: &Context<PianoRoll>,
    handle: impl Fn(&mut PianoRoll, Bounds<Pixels>, &crate::gpui::PinchEvent, &mut Context<PianoRoll>)
    + 'static,
) -> crate::gpui::Stateful<Div> {
    use crate::gpui::{DispatchPhase, PinchEvent};
    let gesture = Rc::new(cx.listener(
        move |view, &(area, ref event): &(Bounds<Pixels>, PinchEvent), _, cx| {
            handle(view, area, event, cx);
        },
    ));
    surface.child(
        canvas(
            |_, _, _| {},
            move |area, (), window, _| {
                let gesture = gesture.clone();
                window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        gesture(&(area, event.clone()), window, cx);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

fn paint_grid(
    window: &mut Window,
    grid: Grid<'_>,
    shading: &[(bool, bool)],
    beats: &[Beat],
    clip_start: Ticks,
    playhead: Option<Ticks>,
) {
    for (row, &(black_key, period_start)) in shading.iter().enumerate() {
        let y = grid.area.origin.y + grid.row_height() * row as f32;
        let area = Bounds {
            origin: point(grid.area.origin.x, y),
            size: size(
                grid.area.size.width,
                (grid.row_height() - px(1.)).max(px(0.)),
            ),
        };
        window.paint_quad(fill(
            area,
            rgb(if black_key {
                palette().black_row
            } else {
                palette().sunken
            }),
        ));
        if period_start {
            let height = px(2.).min(grid.row_height());
            window.paint_quad(fill(
                Bounds {
                    origin: point(grid.area.origin.x, y + grid.row_height() - height),
                    size: size(grid.area.size.width, height),
                },
                rgb(palette().grid_beat),
            ));
        }
    }
    let start = grid.start;
    let mut line = |position, width, color| {
        let area = Bounds {
            origin: point(grid.x(position), grid.area.origin.y),
            size: size(px(width), grid.area.size.height),
        };
        window.paint_quad(fill(area, rgb(color)));
    };
    // Restart at meter changes. Free editing never paints one line per tick.
    for beat in beats {
        let local = beat.start - clip_start;
        let snap = (grid.snap)(local);
        let step = snap.grid;
        if step > Ticks(1) && grid.x(local + step) - grid.x(local) >= px(1.) {
            let first = snap.origin + (local - snap.origin).snap_floor(step);
            let end = (beat.end - clip_start).min(start + grid.length);
            for at in (first.raw()..end.raw()).step_by(step.raw() as usize) {
                if Ticks(at) > local && Ticks(at) >= start {
                    line(Ticks(at), 1., palette().grid_subdivision);
                }
            }
        }
        if local >= start {
            line(
                local,
                1.,
                if beat.number == 1 {
                    palette().grid_bar
                } else {
                    palette().grid_beat
                },
            );
        }
    }
    if let Some(position) =
        playhead.filter(|position| (start..start + grid.length).contains(position))
    {
        line(position, 2., palette().playhead);
    }
}

fn readout_style() -> super::roll_note::ReadoutStyle {
    super::roll_note::ReadoutStyle {
        background: rgb(palette().raised).into(),
        border: rgb(palette().grid_beat).into(),
        text: rgb(palette().text).into(),
        radius: px(6.),
        clearance: px(18.),
    }
}

fn paint_note(
    window: &mut Window,
    cx: &mut crate::gpui::App,
    grid: Grid<'_>,
    note: RollNote,
    selected: bool,
    outside_scale: bool,
    words: Option<&(String, Vec<String>)>,
) {
    if let Some(bounds) = grid.note_bounds(note)
        && bounds.origin.x < grid.area.origin.x + grid.area.size.width
        && bounds.origin.x + bounds.size.width > grid.area.origin.x
    {
        let color = Hsla {
            h: (0.62 + 0.41 * note.velocity.clamp(0., 1.)) % 1.0,
            s: 0.64,
            l: if selected { 0.72 } else { 0.54 },
            a: 1.0,
        };
        paint_note_body(window, bounds, color);
        if outside_scale {
            let marker = rgb(palette().warning);
            let radius = px(2.5).min(bounds.size.width.min(bounds.size.height) / 2.);
            window.paint_quad(
                fill(
                    bounds,
                    Hsla {
                        a: 0.,
                        ..marker.into()
                    },
                )
                .corner_radii(Corners::all(radius))
                .border_widths(Edges::all(px(1.5)))
                .border_color(marker),
            );
        }
        let labelled = words.is_some_and(|(lyric, phonemes)| {
            let ink = super::canvas_ink(color);
            super::roll_note::paint_lyric(
                window,
                cx,
                bounds,
                lyric,
                phonemes,
                false,
                (rgb(ink).into(), rgb(palette().muted).into()),
            )
        });
        if !labelled {
            paint_velocity_bar(window, bounds, note.velocity, rgb(0x171b24).into());
        }
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;

    #[test]
    fn shelf_fits_whole_button_rows_and_scales_with_the_font() {
        assert_eq!(shelf_height(px(16.), true, None), px(100.));
        assert_eq!(shelf_height(px(16.), true, Some(RollMenu::Edit)), px(152.));
        assert_eq!(shelf_height(px(16.), false, None), px(204.));
        assert_eq!(shelf_height(px(40.), true, None), px(136.));
    }

    #[test]
    fn double_tap_only_edits_the_same_sung_note_without_travel() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        let mut grid = GridState::default();
        let at = std::time::Instant::now();
        let tap = |action| NoteDrag {
            origin: point(px(10.), px(10.)),
            current: point(px(10.), px(10.)),
            action,
            scroll_origin: Ticks::ZERO,
        };
        editor.toggle_roll_note(Ticks(120), Ticks(240), 65).unwrap();
        let ordinary = tap(DragAction::Move(editor.roll_notes().next().unwrap()));
        for _ in 0..2 {
            assert!(grid.lyric_double_tap(&editor, ordinary, at).is_none());
        }
        editor.add_singer_track("Singer").unwrap();
        editor.toggle_roll_note(Ticks(120), Ticks(240), 65).unwrap();
        editor.toggle_roll_note(Ticks(600), Ticks(240), 67).unwrap();
        let notes = editor.roll_notes().collect::<Vec<_>>();
        let first = tap(DragAction::Move(notes[0]));
        let second = tap(DragAction::Resize(notes[1]));
        let moved = NoteDrag {
            current: point(px(18.), px(10.)),
            ..second
        };
        for drag in [first, second, moved, second, tap(DragAction::Band), first] {
            assert!(grid.lyric_double_tap(&editor, drag, at).is_none());
        }
        let later = at + Duration::from_millis(500);
        assert!(grid.lyric_double_tap(&editor, first, later).is_none());
        let revision = editor.session().revision();
        assert_eq!(
            grid.lyric_double_tap(&editor, first, later + Duration::from_millis(150)),
            Some(notes[0])
        );
        assert_eq!(grid.selected, [notes[0]]);
        assert_eq!(editor.session().revision(), revision);
        assert!(grid.lyric_tap.is_none());
    }

    #[test]
    fn zoom_cancels_pending_lyric_gestures_but_preserves_selection_and_left_edge() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_singer_track("Singer").unwrap();
        editor.toggle_roll_note(Ticks(120), Ticks(720), 66).unwrap();
        let note = editor.roll_notes().next().unwrap();
        let at = point(px(80.), px(90.));
        let mut grid = GridState {
            selected: vec![note],
            lyric_tap: Some((
                note,
                editor.session().revision(),
                at,
                std::time::Instant::now(),
            )),
            defer_note_actions: true,
            note_drag: Some(NoteDrag {
                origin: at,
                current: at,
                action: DragAction::Move(note),
                scroll_origin: Ticks::ZERO,
            }),
            ..Default::default()
        };
        grid.cancel_grid_gesture();
        assert!(grid.lyric_tap.is_none() && grid.note_drag.is_none() && !grid.defer_note_actions);
        assert_eq!(grid.selected, [note]);
        let mut axis = TimelineView {
            pixels_per_beat: 80.,
            scroll_ticks: Ticks(960),
        };
        axis.zoom_step(true);
        assert_eq!(axis.pixels_per_beat, 104.);
        assert_eq!(axis.scroll_ticks, Ticks(960));
        axis.zoom_step(false);
        assert_eq!(axis.pixels_per_beat, 80.);
        assert_eq!(axis.scroll_ticks, Ticks(960));
    }

    #[test]
    fn curve_strips_follow_the_layout_across_projects_layers_and_restart() {
        use auris_session::prelude::ClipCurve::{Bend, Controller as C, Tension};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("roll.json");
        std::fs::write(
            &path,
            r#"{"relative_note_snap":true,"controller_lanes":[11,1,11,240]}"#,
        )
        .unwrap();
        let mut grid = GridState::load(&path);
        assert!(!grid.shows_event_list());
        grid.preferences.event_list = true;
        grid.preferences.curves.set(Bend, true);
        grid.preferences.curves.set(Tension, true);
        assert!(grid.source_curves_visible());
        grid.switch_layer(ScoreLayer::Performed);
        assert!(!grid.source_curves_visible());
        assert!(!grid.shows_event_list());
        grid.switch_layer(ScoreLayer::Source);
        assert!(grid.source_curves_visible());
        grid.reset_score();
        grid.save_preferences(&path).unwrap();
        let mut restored = GridState::load(&path);
        assert!(restored.preferences.relative_note_snap);
        assert!(restored.shows_event_list());
        assert_eq!(
            restored.preferences.curves.ordered().collect::<Vec<_>>(),
            [Bend, Tension, C(1), C(11)]
        );
        restored.preferences.curves.set(C(1), false);
        restored.save_preferences(&path).unwrap();
        assert_eq!(
            GridState::load(&path)
                .preferences
                .curves
                .ordered()
                .collect::<Vec<_>>(),
            [Bend, Tension, C(11)]
        );
    }

    #[test]
    fn snap_preferences_survive_score_changes_and_restart_without_gesture_state() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("roll.json");
        let mut grid = GridState::load(&path);
        let desktop = auris_session::Settings::default();
        assert_eq!(grid.preferences.piano_roll_grid, desktop.piano_roll_grid);
        assert_eq!(
            grid.preferences.relative_note_snap,
            desktop.relative_note_snap
        );
        assert_eq!(
            grid.preferences.snap_note_lengths,
            desktop.snap_note_lengths
        );
        assert!(!grid.preferences.note_haptics);
        let old: RollPreferences = serde_json::from_str(r#"{"relative_note_snap":true}"#).unwrap();
        assert!(old.relative_note_snap && !old.note_haptics);
        let expected = RollPreferences {
            curves: CurveLanes::default(),
            event_list: false,
            note_haptics: true,
            piano_roll_grid: PianoRollGrid::SixteenthTriplet,
            relative_note_snap: true,
            snap_note_lengths: false,
            hide_sung_pitch: true,
        };
        grid.preferences = expected.clone();
        grid.bar = 9;
        grid.velocity = true;
        grid.menu = Some(RollMenu::Grid);
        grid.save_preferences(&path).unwrap();
        grid.reset_score();
        assert_eq!(grid.preferences, expected);
        assert_eq!(grid.bar, 0);
        assert!(!grid.velocity && grid.menu.is_none());
        assert_eq!(GridState::load(&path).preferences, expected);
        let data = std::fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 9);
        assert_eq!(json["tension_lane"], false);
        let desktop: auris_session::Settings = serde_json::from_slice(&data).unwrap();
        assert_eq!(desktop.piano_roll_grid, expected.piano_roll_grid);
        assert!(desktop.relative_note_snap && !desktop.snap_note_lengths);
        std::fs::write(&path, r#"{"relative_note_snap":true}"#).unwrap();
        let partial = GridState::load(&path).preferences;
        assert!(partial.relative_note_snap && partial.snap_note_lengths);
        assert!(!partial.hide_sung_pitch);
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(
            GridState::load(&path).preferences,
            RollPreferences::default()
        );
        assert!(grid.save_preferences(temp.path()).is_err());
    }

    #[test]
    fn layer_switch_retains_source_and_refreshes_playback_after_undo() {
        use super::super::performance_dials::{PerformDial, adjusted_stack};
        use auris_session::prelude::PresetFamily;
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let source = editor.roll_notes().next().unwrap();
        let mut grid = GridState::default();
        grid.selected.push(source);
        grid.switch_layer(ScoreLayer::Overlay);
        assert!(grid.playback(&editor, clip).is_none());
        editor
            .update_performance(
                clip,
                adjusted_stack(&[], PerformDial::Gate, 0.25, clip, PresetFamily::Keys),
            )
            .unwrap();
        let played = grid.playback(&editor, clip).unwrap();
        assert_ne!(played[0].length, source.length);
        assert_eq!(grid.selected, vec![source]);
        grid.switch_layer(ScoreLayer::Performed);
        assert!(!grid.layer.editable());
        assert!(grid.selected.is_empty());
        assert!(std::sync::Arc::ptr_eq(
            &played,
            &grid.playback(&editor, clip).unwrap()
        ));
        assert_eq!(editor.roll_notes().next(), Some(source));
        editor.undo();
        assert_eq!(
            grid.playback(&editor, clip).unwrap()[0].length,
            source.length
        );
        grid.switch_layer(ScoreLayer::Source);
        assert!(grid.playback.borrow().is_none());
    }

    #[test]
    fn drag_uses_the_destination_meter_and_respects_relative_and_free_ends() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let mut note = editor.roll_notes().next().unwrap();
        note.start = Ticks(70);
        note.length = Ticks(100);
        let policy = |at: Ticks, relative| NoteSnap {
            grid: if at < Ticks(250) {
                Ticks(240)
            } else {
                Ticks(120)
            },
            origin: if at < Ticks(250) {
                Ticks(-30)
            } else {
                Ticks(250)
            },
            relative,
        };
        let grid = Grid {
            area: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(960.), px(80.)),
            },
            start: Ticks::ZERO,
            length: Ticks(960),
            snap: &|at| policy(at, false),
            snap_ends: true,
            pitches: &[60],
        };
        let relative_policy = |at| policy(at, true);
        let drag = |action, grid| {
            let (_, edit) = NoteDrag {
                origin: point(px(70.), px(10.)),
                current: point(px(320.), px(10.)),
                action,
                scroll_origin: Ticks::ZERO,
            }
            .note_edit(grid)
            .unwrap();
            edit.preview(note, Ticks(960))
        };
        assert_eq!(grid.cell_start(px(181.), Ticks(960)), Ticks(210));
        assert_eq!(grid.cell_start(px(958.), Ticks(960)), Ticks(850));
        assert_eq!(drag(DragAction::Move(note), grid).start, Ticks(370));
        assert_eq!(
            drag(
                DragAction::Move(note),
                Grid {
                    snap: &relative_policy,
                    ..grid
                }
            )
            .start,
            Ticks(310)
        );
        assert_eq!(drag(DragAction::Resize(note), grid).length, Ticks(300));
        assert_eq!(
            drag(
                DragAction::Resize(note),
                Grid {
                    snap_ends: false,
                    ..grid
                }
            )
            .length,
            Ticks(350)
        );
    }

    #[test]
    fn revealing_notes_uses_clip_local_bars_and_keeps_the_score_intact() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(temp.path(), auris_session::SessionOptions::headless()).unwrap();
        let track = editor.track();
        let start = editor.signatures().bar_start(6);
        let end = editor.signatures().bar_start(10);
        editor.add_clip(track, start, end).unwrap();
        let at = editor.signatures().bar_start(8) - start;
        for pitch in [84, 87, 91] {
            editor.toggle_roll_note(at, Ticks::QUARTER, pitch).unwrap();
        }
        let clip = editor.roll_clip().unwrap();
        let before = editor.session().revision();
        let mut grid = GridState {
            timeline: Some((
                clip,
                TimelineView {
                    pixels_per_beat: 30.,
                    scroll_ticks: start,
                },
            )),
            ..Default::default()
        };
        grid.reveal_notes(&editor, &BTreeSet::from([0, 2]), 2);
        assert_eq!((grid.bar, grid.octave), (2, 6));
        assert_eq!(
            grid.selected.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            [84, 91]
        );
        assert!(grid.timeline.is_none());
        assert_eq!(editor.session().revision(), before);
    }

    #[test]
    fn drum_last_half_cell_and_paste_use_the_offset_clip_across_a_meter_change() {
        use auris_session::prelude::TimeSignature;
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let change = editor.signatures().bar_start(6);
        let seven = TimeSignature::new(7, 8);
        editor.set_signature_point(change, seven).unwrap();
        let origin = change - Ticks::QUARTER - Ticks(30);
        editor
            .add_clip(editor.track(), origin, change + seven.ticks_per_bar())
            .unwrap();
        let clip = editor.roll_clip().unwrap();
        let length = editor.length();
        let meter = editor.signatures().clone();
        let pitches = [editor.octave_rows(4)[0].pitch];
        let grid = Grid {
            area: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(length.raw() as f32), px(40.)),
            },
            start: Ticks::ZERO,
            length,
            snap: &|at| NoteSnap {
                grid: Ticks(120),
                origin: meter.change_at(origin + at) - origin,
                relative: false,
            },
            snap_ends: true,
            pitches: &pitches,
        };
        let tap = point(grid.x(length - Ticks(10)), px(20.));
        let last = length - Ticks(120);
        assert_eq!(grid.cell_start(tap.x, length), last);
        let mut stroke = DrumStroke::begin(clip, DrumTool::Paint, grid, tap.x, length);
        stroke.sample(grid, tap, length, &[]);
        assert!(stroke.commit(&mut editor).unwrap());
        let hits = editor.roll_notes().collect::<Vec<_>>();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start, last);
        editor.copy_roll_notes(&hits).unwrap();
        for offset in [Ticks(-120), Ticks(120)] {
            let target = change - origin + offset;
            let at = grid.cell_start(grid.x(target + Ticks(10)), length);
            let pasted = editor.paste_roll_notes(at).unwrap();
            assert_eq!(pasted[0].start + origin, change + offset);
            assert_eq!(pasted[0].pitch, pitches[0]);
            editor.undo();
            assert_eq!(editor.roll_notes().count(), 1);
        }
        editor.undo();
        assert_eq!(editor.roll_notes().count(), 0);

        let boundary = change - origin;
        let from = point(grid.x(boundary - Ticks(120)), px(20.));
        let to = point(grid.x(boundary + Ticks(120)), px(20.));
        let mut stroke = DrumStroke::begin(clip, DrumTool::Paint, grid, from.x, length);
        for position in [from, to, from] {
            stroke.sample(grid, position, length, &[]);
        }
        assert!(stroke.commit(&mut editor).unwrap());
        let starts = editor
            .roll_notes()
            .map(|note| note.start + origin)
            .collect::<Vec<_>>();
        assert_eq!(starts, [change - Ticks(120), change, change + Ticks(120)]);
        editor.undo();
        assert_eq!(editor.roll_notes().count(), 0);
    }

    #[test]
    fn drum_strokes_fill_skipped_cells_switch_lanes_and_undo_once() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(true).unwrap();
        let clip = editor.roll_clip().unwrap();
        let rows = editor.octave_rows(4);
        let pitches = [rows[0].pitch, rows[1].pitch];
        let grid = Grid {
            area: Bounds {
                origin: point(px(10.), px(10.)),
                size: size(px(480.), px(80.)),
            },
            start: Ticks(120),
            length: Ticks(960),
            snap: &|_| NoteSnap {
                grid: Ticks(120),
                origin: Ticks::ZERO,
                relative: false,
            },
            snap_ends: true,
            pitches: &pitches,
        };
        let at = |tick, row| point(grid.x(Ticks(tick)), px(30. + row as f32 * 40.));
        let mut stroke =
            DrumStroke::begin(clip, DrumTool::Paint, grid, at(240, 0).x, editor.length());
        for pos in [at(240, 0), at(720, 0), at(360, 0), at(720, 1)] {
            stroke.sample(grid, pos, editor.length(), &[]);
        }
        assert_eq!(stroke.hits.len(), 6);
        assert!(editor.roll_notes().next().is_none());
        assert!(stroke.clone().commit(&mut editor).unwrap());
        assert!(!stroke.commit(&mut editor).unwrap());
        let notes = editor.roll_notes().collect::<Vec<_>>();
        assert_eq!(notes.len(), 6);
        let mut erase =
            DrumStroke::begin(clip, DrumTool::Erase, grid, at(720, 0).x, editor.length());
        for pos in [at(720, 0), at(240, 0)] {
            erase.sample(grid, pos, editor.length(), &notes);
        }
        assert!(!erase.commit(&mut editor).unwrap());
        assert_eq!(editor.roll_notes().count(), 1);
        assert_eq!(editor.roll_notes().next().unwrap().pitch, pitches[1]);
        editor.undo();
        assert_eq!(editor.roll_notes().count(), 6);
        editor.undo();
        assert_eq!(editor.roll_notes().count(), 0);
    }

    #[test]
    fn glissando_drag_bend_and_erase_use_the_scrolled_grid() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let grid = Grid {
            area: Bounds {
                origin: point(px(42.), px(70.)),
                size: size(px(480.), px(240.)),
            },
            start: Ticks(120),
            length: Ticks(960),
            snap: &|_| NoteSnap {
                grid: Ticks(120),
                origin: Ticks::ZERO,
                relative: false,
            },
            snap_ends: true,
            pitches: &[71, 70, 69, 68, 67, 66, 65, 64, 63, 62, 61, 60],
        };
        let pos = |tick, pitch| point(grid.x(Ticks(tick)), grid.run_y(pitch));
        let mut drag =
            RunDrag::begin(&editor, clip, grid, pos(240, 60.), RunTool::Draw, true).unwrap();
        assert!(is_silent_stub(drag.preview.as_ref().unwrap()));
        drag.update(grid, pos(720, 68.), editor.length());
        assert!(editor.roll_glissandi(clip).is_empty());
        editor.commit_run(clip, None, drag.preview).unwrap();
        let original = editor.roll_glissandi(clip)[0].clone();
        assert_eq!(original.path[0].at, Ticks(240));
        assert_eq!(original.path[1].value, 68.);
        let mut bend =
            RunDrag::begin(&editor, clip, grid, pos(480, 64.), RunTool::Draw, true).unwrap();
        bend.update(grid, pos(480, 69.), editor.length());
        editor
            .commit_run(clip, bend.before.as_ref(), bend.preview)
            .unwrap();
        assert_eq!(editor.roll_glissandi(clip)[0].path[1].value, 69.);
        let erase =
            RunDrag::begin(&editor, clip, grid, pos(480, 69.), RunTool::Erase, true).unwrap();
        assert_eq!(erase.preview, Some(original.clone()));
        editor
            .commit_run(clip, erase.before.as_ref(), erase.preview)
            .unwrap();
        editor.bake_run(clip, &original).unwrap();
        assert!(editor.roll_glissandi(clip).is_empty());
        assert!(editor.roll_notes().count() > 1);
        editor.undo();
        assert_eq!(editor.roll_glissandi(clip), &[original]);
        assert_eq!(editor.roll_notes().count(), 1);
    }
}
