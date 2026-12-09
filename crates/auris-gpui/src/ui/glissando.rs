//! Glissandi in the piano roll: the line over the notes, its handles, and the gestures on it.
//!
//! A run is drawn as what it is — one line through time and pitch, with the keys it strikes laid
//! faintly under it — so the roll shows the text a person wrote rather than a fence of notes they
//! did not. The line is shaped with the glissando tool: a drag on empty grid draws a new one, a
//! drag on a point moves it, a drag on the line bends it with a new point, and the delete gesture
//! takes a point or the line away. The menu on a line sets what it strikes and how.
//!
//! The decisions — what a press lands on, where a dragged point may go — are free functions here,
//! because a view cannot be asked them in a test and these are the ones worth asking.

use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{Bounds, MouseDownEvent, Pixels, Point, Window, point, px, size};

use crate::app::{AurisApp, Drag};
use crate::theme::Theme;
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::paint;
use crate::ui::timeline::{PitchView, TimelineView};

/// How far from a point's centre a press still takes it, and half the side of its square.
const HANDLE_REACH: f32 = 5.0;

/// How far from the line a press still lands on it.
const LINE_REACH: f32 = 4.0;

/// How strong the struck keys are drawn under the line: there, but plainly not written notes.
const STRUCK_ALPHA: f32 = 0.35;

/// What a press in the roll landed on.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum GlissandoHit {
    /// One of a line's points.
    Point {
        /// The line it belongs to.
        id: GlissandoId,
        /// Which point, counted from the start.
        index: usize,
    },
    /// Somewhere along a line, between two of its points.
    Line {
        /// The line.
        id: GlissandoId,
        /// The point the stretch begins at; the press is between it and the next.
        after: usize,
    },
}

impl GlissandoHit {
    /// The line the press landed on.
    pub(crate) fn id(self) -> GlissandoId {
        match self {
            GlissandoHit::Point { id, .. } | GlissandoHit::Line { id, .. } => id,
        }
    }
}

/// Where a point of a line is drawn, from the grid's top-left corner.
///
/// On the middle of its pitch's row, which is where a note of that pitch is read, so a line from
/// one note to another starts and ends on them.
pub(crate) fn point_position(
    at: Ticks,
    pitch: f32,
    clip_start: Ticks,
    view: &TimelineView,
    pitch_view: &PitchView,
) -> Point<Pixels> {
    point(
        view.tick_to_x(clip_start + at),
        px((pitch_view.top_pitch as f32 - pitch + 0.5) * pitch_view.row_height),
    )
}

/// What a press at `at`, measured from the grid's top-left corner, lands on.
///
/// Points before lines, and the nearest of each: a point sits on two stretches of its own line
/// and may sit on another line too, and the press meant to move it should not bend one of them.
pub(crate) fn glissando_hit(
    lines: &[Glissando],
    clip_start: Ticks,
    view: &TimelineView,
    pitch_view: &PitchView,
    at: Point<Pixels>,
) -> Option<GlissandoHit> {
    let drawn = |line: &Glissando| -> Vec<Point<Pixels>> {
        line.path
            .iter()
            .map(|p| point_position(p.at, p.value, clip_start, view, pitch_view))
            .collect()
    };
    let mut nearest: Option<(f32, GlissandoHit)> = None;
    for line in lines {
        for (index, spot) in drawn(line).into_iter().enumerate() {
            let distance = distance(spot, at);
            if distance <= HANDLE_REACH && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, GlissandoHit::Point { id: line.id, index }));
            }
        }
    }
    if let Some((_, hit)) = nearest {
        return Some(hit);
    }
    for line in lines {
        for (after, pair) in drawn(line).windows(2).enumerate() {
            let distance = distance_to_segment(at, pair[0], pair[1]);
            if distance <= LINE_REACH && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, GlissandoHit::Line { id: line.id, after }));
            }
        }
    }
    nearest.map(|(_, hit)| hit)
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(a.x - b.x), f32::from(a.y - b.y));
    (dx * dx + dy * dy).sqrt()
}

fn distance_to_segment(at: Point<Pixels>, from: Point<Pixels>, to: Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    let length = dx * dx + dy * dy;
    if length <= f32::EPSILON {
        return distance(at, from);
    }
    let through =
        ((f32::from(at.x - from.x) * dx + f32::from(at.y - from.y) * dy) / length).clamp(0.0, 1.0);
    distance(
        at,
        point(from.x + px(dx * through), from.y + px(dy * through)),
    )
}

/// The line with point `index` moved to `at` and `pitch`, and the index the point has now.
///
/// A point may pass its neighbours. A line goes forward in time, so the points are taken in
/// the order of their ticks again and the dragged one changes places: carrying the end of a
/// rising line back past its start makes it the start of a falling one, as the line drawn on
/// screen shows. Two points never share a tick, since a line keeps only one of them, so a
/// point carried onto another's tick stays a tick to the side it came from.
pub(crate) fn moved_point(
    line: &Glissando,
    index: usize,
    at: Ticks,
    pitch: f32,
) -> (Glissando, usize) {
    let mut moved = line.clone();
    if index >= moved.path.len() {
        return (moved, index);
    }
    let was = moved.path.remove(index).at;
    let mut at = at;
    let step = if at < was { Ticks(1) } else { Ticks(-1) };
    while moved.path.iter().any(|p| p.at == at) {
        at += step;
    }
    let index = moved.path.partition_point(|p| p.at < at);
    moved.path.insert(
        index,
        CurvePoint {
            at,
            value: pitch.clamp(0.0, 127.0),
        },
    );
    (moved, index)
}

/// The line with a new point at `at` and `pitch` between point `after` and the next, and the new
/// point's index; `None` when there is no room between them.
pub(crate) fn with_point_inserted(
    line: &Glissando,
    after: usize,
    at: Ticks,
    pitch: f32,
) -> Option<(Glissando, usize)> {
    let (before, next) = (line.path.get(after)?, line.path.get(after + 1)?);
    if next.at - before.at < Ticks(2) {
        return None;
    }
    let at = at.clamp(before.at + Ticks(1), next.at - Ticks(1));
    let mut bent = line.clone();
    bent.path.insert(
        after + 1,
        CurvePoint {
            at,
            value: pitch.clamp(0.0, 127.0),
        },
    );
    Some((bent, after + 1))
}

/// The line without point `index`, or `None` when that would leave fewer than two points — the
/// line is then taken off rather than left as a point that strikes nothing.
pub(crate) fn without_point(line: &Glissando, index: usize) -> Option<Glissando> {
    if line.path.len() <= 2 || index >= line.path.len() {
        return None;
    }
    let mut shorter = line.clone();
    shorter.path.remove(index);
    Some(shorter)
}

/// Whether a line strikes nothing and has nothing to shape: two points at one pitch.
///
/// What a click with the tool leaves behind when it was not dragged anywhere. Kept, it would be a
/// line on the roll that is never heard.
pub(crate) fn is_silent_stub(line: &Glissando) -> bool {
    line.path.len() == 2 && line.path[0].value == line.path[1].value
}

/// The velocities the menu offers, first and last.
pub(crate) const DYNAMICS: [(Key, f32, f32); 5] = [
    (Key::MenuGlissandoSoft, 0.45, 0.45),
    (Key::MenuGlissandoMedium, 0.7, 0.7),
    (Key::MenuGlissandoStrong, 0.95, 0.95),
    (Key::MenuGlissandoCrescendo, 0.4, 0.95),
    (Key::MenuGlissandoDiminuendo, 0.95, 0.4),
];

/// How long each struck key is held, as the menu offers it.
pub(crate) const HOLDS: [(Key, f32); 3] = [
    (Key::MenuGlissandoDetached, 0.5),
    (Key::MenuGlissandoLegato, 1.0),
    (Key::MenuGlissandoRing, 3.0),
];

/// Paints every line of the clip, the keys it strikes under it, and — while the tool is in hand
/// — the points that shape it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_glissandi(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    lines: &[Glissando],
    clip_start: Ticks,
    clip_length: Ticks,
    view: &TimelineView,
    pitch_view: &PitchView,
    theme: &Theme,
    handles: bool,
) {
    let row = pitch_view.row_height;
    let struck_colour = theme.accent.opacity(STRUCK_ALPHA);
    for line in lines {
        for note in line.notes() {
            if note.start < Ticks::ZERO || note.start >= clip_length {
                continue;
            }
            let end = note.end().min(clip_length);
            let x = view.tick_to_x(clip_start + note.start);
            let width = (view.tick_to_x(clip_start + end) - x).max(px(1.0));
            let y = pitch_view.pitch_to_y(note.pitch) + px(row * 0.25);
            paint::rect(
                window,
                Bounds {
                    origin: bounds.origin + point(x, y),
                    size: size(width, px((row * 0.5).max(1.0))),
                },
                struck_colour,
            );
        }
        let drawn: Vec<_> = line
            .path
            .iter()
            .map(|p| bounds.origin + point_position(p.at, p.value, clip_start, view, pitch_view))
            .collect();
        paint::polyline(window, &drawn, px(2.0), theme.accent);
        if handles {
            for spot in &drawn {
                let side = px(HANDLE_REACH * 2.0 - 2.0);
                let square = Bounds {
                    origin: *spot - point(side / 2.0, side / 2.0),
                    size: size(side, side),
                };
                paint::rect(window, square, theme.accent);
                paint::rounded_outline(window, square, px(1.0), px(1.0), theme.surface_sunken);
            }
        }
    }
}

impl AurisApp {
    /// Whether the clip in the roll can hold a glissando: one on an instrument track.
    pub(crate) fn editing_a_glissando_clip(&self) -> bool {
        self.selected_clip
            .and_then(|clip| self.project().midi_clip(clip))
            .and_then(|(track, _)| self.project().track(track))
            .is_some_and(|track| matches!(track.kind, TrackKind::Instrument(_)))
    }

    /// What a press at window position `at` lands on among the selected clip's lines.
    pub(crate) fn roll_glissando_hit(
        &self,
        clip: ClipId,
        at: Point<Pixels>,
    ) -> Option<GlissandoHit> {
        let target = self.session.midi_clip(clip)?;
        glissando_hit(
            &target.glissandi,
            target.start,
            &self.roll_timeline,
            &self.pitch,
            at - self.roll_origin(),
        )
    }

    /// A press in the roll with the glissando tool in hand.
    ///
    /// On a point: the delete gesture takes it out, anything else drags it. On the line: the
    /// delete gesture takes the line off, anything else bends it with a new point. On empty grid
    /// it draws a new line from the press, whose far end follows the pointer.
    pub(crate) fn begin_glissando_press(
        &mut self,
        clip: ClipId,
        event: &MouseDownEvent,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(clip_start) = self.session.midi_clip(clip).map(|c| c.start) else {
            return;
        };
        let origin = self.roll_origin();
        let tick = self.roll_timeline.x_to_tick(event.position.x - origin.x);
        let at = self.note_snap(tick, event.modifiers, false).position(tick) - clip_start;
        let pitch = f32::from(self.pitch.y_to_pitch(event.position.y - origin.y));
        let deleting = self.pointer.delete.matches(event);
        match self.roll_glissando_hit(clip, event.position) {
            Some(GlissandoHit::Point { id, index }) => {
                let Some(line) = self.session.glissando(clip, id).cloned() else {
                    return;
                };
                if deleting {
                    let _ = match without_point(&line, index) {
                        Some(shorter) => self.session.set_glissando(clip, shorter),
                        None => self.session.remove_glissando(clip, id),
                    };
                } else {
                    self.begin_drag(Drag::GlissandoPoint { clip, id, index });
                }
            }
            Some(GlissandoHit::Line { id, after }) => {
                let Some(line) = self.session.glissando(clip, id).cloned() else {
                    return;
                };
                if deleting {
                    let _ = self.session.remove_glissando(clip, id);
                } else if let Some((bent, index)) = with_point_inserted(&line, after, at, pitch) {
                    self.begin_drag(Drag::GlissandoPoint { clip, id, index });
                    if self.session.set_glissando(clip, bent).is_err() {
                        self.abandon_drag();
                    }
                }
            }
            None if !deleting => {
                // The transaction opens before the line exists, so drawing it and dragging its
                // end out undo as one step. The id is the session's to give, and is put into the
                // gesture once it has been given.
                self.begin_drag(Drag::GlissandoPoint {
                    clip,
                    id: GlissandoId::default(),
                    index: 1,
                });
                let step = self
                    .note_snap(tick, event.modifiers, true)
                    .grid
                    .max(Ticks(1));
                let steps = PitchClasses::of_key(self.project().harmony.key_at(clip_start + at));
                match self
                    .session
                    .add_glissando(clip, (at, pitch), (at + step, pitch), steps)
                {
                    Ok(new) => {
                        if let Some(Drag::GlissandoPoint { id, .. }) = &mut self.drag {
                            *id = new;
                        }
                    }
                    Err(error) => {
                        self.abandon_drag();
                        self.report_session_error(&error);
                    }
                }
            }
            None => {}
        }
        cx.notify();
    }

    /// Carries point `index` of a line to the pointer, on the grid unless the gesture says not.
    pub(crate) fn drag_glissando_point(
        &mut self,
        clip: ClipId,
        id: GlissandoId,
        index: usize,
        event: &gpui::MouseMoveEvent,
    ) {
        let Some(clip_start) = self.session.midi_clip(clip).map(|c| c.start) else {
            return;
        };
        let Some(line) = self.session.glissando(clip, id).cloned() else {
            return;
        };
        let origin = self.roll_origin();
        let tick = self.roll_timeline.x_to_tick(event.position.x - origin.x);
        let at = self.note_snap(tick, event.modifiers, false).position(tick) - clip_start;
        let pitch = f32::from(self.pitch.y_to_pitch(event.position.y - origin.y));
        let (moved, now) = moved_point(&line, index, at, pitch);
        if self.session.set_glissando(clip, moved).is_ok()
            && let Some(Drag::GlissandoPoint { index, .. }) = &mut self.drag
        {
            // The point may have passed a neighbour; the drag follows it, not its old place.
            *index = now;
        }
    }

    /// Takes a line off when a gesture on it has left it striking nothing.
    pub(crate) fn drop_silent_glissando(&mut self, clip: ClipId, id: GlissandoId) {
        if self.session.glissando(clip, id).is_some_and(is_silent_stub) {
            let _ = self.session.remove_glissando(clip, id);
        }
    }

    /// The menu on a line: what it strikes, how it is held and struck, and the way out of it.
    pub(crate) fn glissando_menu(
        &self,
        anchor: Point<Pixels>,
        clip: ClipId,
        id: GlissandoId,
    ) -> ContextMenu {
        let menu = ContextMenu::new(anchor, self.t(Key::MenuGlissando));
        let Some(line) = self.session.glissando(clip, id) else {
            return menu;
        };
        let key = line
            .path
            .first()
            .map(|p| {
                let start = self
                    .session
                    .midi_clip(clip)
                    .map_or(Ticks::ZERO, |c| c.start);
                PitchClasses::of_key(self.project().harmony.key_at(start + p.at))
            })
            .unwrap_or(PitchClasses::WHITE);
        let sets = [
            (Key::MenuGlissandoKey, key),
            (Key::MenuGlissandoWhiteKeys, PitchClasses::WHITE),
            (Key::MenuGlissandoBlackKeys, PitchClasses::BLACK),
            (Key::MenuGlissandoChromatic, PitchClasses::CHROMATIC),
        ];
        let mut menu = menu;
        for (label, steps) in sets {
            menu = menu.toggle(
                self.t(label),
                MenuCommand::GlissandoSteps { clip, id, steps },
                line.steps == steps,
            );
        }
        menu = menu.separator();
        for (label, legato) in HOLDS {
            menu = menu.toggle(
                self.t(label),
                MenuCommand::GlissandoLegato { clip, id, legato },
                (line.legato - legato).abs() < 1e-3,
            );
        }
        menu = menu.separator();
        for (label, from, to) in DYNAMICS {
            menu = menu.toggle(
                self.t(label),
                MenuCommand::GlissandoVelocity { clip, id, from, to },
                (line.velocity - from).abs() < 1e-3 && (line.velocity_end - to).abs() < 1e-3,
            );
        }
        menu.separator()
            .item(
                self.t(Key::MenuGlissandoBake),
                MenuCommand::BakeGlissando { clip, id },
            )
            .item(
                self.t(Key::MenuGlissandoRemove),
                MenuCommand::RemoveGlissando { clip, id },
            )
    }

    /// Rewrites one line with `change` applied, as a menu row asks.
    pub(crate) fn reshape_glissando(
        &mut self,
        clip: ClipId,
        id: GlissandoId,
        change: impl FnOnce(&mut Glissando),
    ) {
        let Some(mut line) = self.session.glissando(clip, id).cloned() else {
            return;
        };
        change(&mut line);
        if let Err(error) = self.session.set_glissando(clip, line) {
            self.report_session_error(&error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> (TimelineView, PitchView) {
        (
            TimelineView {
                pixels_per_beat: 96.0,
                scroll_ticks: Ticks::ZERO,
            },
            PitchView {
                row_height: 10.0,
                top_pitch: 80,
            },
        )
    }

    fn line(points: &[(i64, f32)]) -> Glissando {
        let mut line = Glissando::new(
            GlissandoId(1),
            (Ticks(0), 60.0),
            (Ticks(1), 60.0),
            PitchClasses::WHITE,
        );
        line.path = points
            .iter()
            .map(|&(at, value)| CurvePoint {
                at: Ticks(at),
                value,
            })
            .collect();
        line
    }

    #[test]
    fn a_press_on_a_point_takes_the_point_and_one_on_the_line_bends_it() {
        let (timeline, pitches) = view();
        let run = line(&[(0, 60.0), (Ticks::QUARTER.raw() * 2, 72.0)]);
        let start = point_position(Ticks(0), 60.0, Ticks::ZERO, &timeline, &pitches);
        let hit = glissando_hit(
            std::slice::from_ref(&run),
            Ticks::ZERO,
            &timeline,
            &pitches,
            start,
        );
        assert_eq!(
            hit,
            Some(GlissandoHit::Point {
                id: GlissandoId(1),
                index: 0
            })
        );
        let middle = point_position(Ticks::QUARTER, 66.0, Ticks::ZERO, &timeline, &pitches);
        let hit = glissando_hit(
            std::slice::from_ref(&run),
            Ticks::ZERO,
            &timeline,
            &pitches,
            middle,
        );
        assert_eq!(
            hit,
            Some(GlissandoHit::Line {
                id: GlissandoId(1),
                after: 0
            })
        );
        let away = middle + point(px(0.0), px(30.0));
        assert_eq!(
            glissando_hit(&[run], Ticks::ZERO, &timeline, &pitches, away),
            None
        );
    }

    #[test]
    fn a_line_in_a_later_clip_is_found_where_the_clip_puts_it() {
        let (timeline, pitches) = view();
        let run = line(&[(0, 60.0), (480, 72.0)]);
        let bar = Ticks::from_beats(4.0);
        let start = point_position(Ticks(0), 60.0, bar, &timeline, &pitches);
        assert!(
            glissando_hit(std::slice::from_ref(&run), bar, &timeline, &pitches, start).is_some()
        );
        assert!(glissando_hit(&[run], Ticks::ZERO, &timeline, &pitches, start).is_none());
    }

    #[test]
    fn a_dragged_point_passes_its_neighbours_and_changes_places() {
        let run = line(&[(0, 60.0), (480, 66.0), (960, 72.0)]);
        let (pushed, index) = moved_point(&run, 1, Ticks(2000), 70.0);
        assert_eq!(index, 2);
        let ticks: Vec<_> = pushed.path.iter().map(|p| p.at.0).collect();
        assert_eq!(ticks, [0, 960, 2000]);
        assert_eq!(pushed.path[2].value, 70.0);
        let (pulled, index) = moved_point(&run, 1, Ticks(-50), 50.0);
        assert_eq!(index, 0);
        assert_eq!(pulled.path[0].at, Ticks(-50));
        let (end, index) = moved_point(&run, 2, Ticks(5000), 200.0);
        assert_eq!(
            (index, end.path[2].at, end.path[2].value),
            (2, Ticks(5000), 127.0)
        );
    }

    #[test]
    fn carrying_a_rising_lines_end_back_past_its_start_makes_it_fall() {
        let run = line(&[(480, 60.0), (960, 72.0)]);
        let (turned, index) = moved_point(&run, 1, Ticks(0), 72.0);
        assert_eq!(index, 0);
        assert_eq!(turned.start(), Ticks(0));
        let pitches: Vec<u8> = turned.notes().iter().map(|n| n.pitch).collect();
        assert!(pitches.first() > pitches.last(), "{pitches:?}");
    }

    #[test]
    fn a_point_carried_onto_anothers_tick_stays_on_its_own_side() {
        let run = line(&[(0, 60.0), (480, 66.0), (960, 72.0)]);
        let (from_before, index) = moved_point(&run, 1, Ticks(960), 70.0);
        assert_eq!((index, from_before.path[1].at), (1, Ticks(959)));
        let (from_after, index) = moved_point(&run, 1, Ticks(0), 70.0);
        assert_eq!((index, from_after.path[1].at), (1, Ticks(1)));
        assert_eq!(from_after.path.len(), 3);
    }

    #[test]
    fn a_point_is_inserted_between_its_neighbours_or_not_at_all() {
        let run = line(&[(0, 60.0), (960, 72.0)]);
        let (bent, index) = with_point_inserted(&run, 0, Ticks(240), 70.0).unwrap();
        assert_eq!(index, 1);
        assert_eq!(bent.path.len(), 3);
        assert_eq!(bent.path[1].at, Ticks(240));
        let tight = line(&[(0, 60.0), (1, 72.0)]);
        assert!(with_point_inserted(&tight, 0, Ticks(0), 66.0).is_none());
    }

    #[test]
    fn removing_one_of_two_points_takes_the_line_instead() {
        let run = line(&[(0, 60.0), (960, 72.0)]);
        assert!(without_point(&run, 0).is_none());
        let bent = line(&[(0, 60.0), (480, 70.0), (960, 72.0)]);
        assert_eq!(without_point(&bent, 1).unwrap().path.len(), 2);
    }

    #[test]
    fn only_a_flat_two_point_line_is_a_stub() {
        assert!(is_silent_stub(&line(&[(0, 60.0), (120, 60.0)])));
        assert!(!is_silent_stub(&line(&[(0, 60.0), (120, 61.0)])));
        assert!(!is_silent_stub(&line(&[
            (0, 60.0),
            (60, 64.0),
            (120, 60.0)
        ])));
    }
}
