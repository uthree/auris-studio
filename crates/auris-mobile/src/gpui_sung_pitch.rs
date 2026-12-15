//! Touch interaction for the shared sung-pitch overlay.
use super::super::roll_singing::{self, OrnamentHandle, PitchContour};
use super::{Grid, PianoRoll, button};
use crate::gpui_roll::ui_language;
use crate::{
    editor::{Editor, Result, RollNote},
    gpui::{Bounds, Context, Div, Pixels, Point, Window, fill, point, prelude::*, px, rgb, size},
};
use auris_i18n::Key;
use auris_session::prelude::{ClipId, Note, TempoMap, Ticks, TrackId};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct SungState {
    pub(super) drag: Option<HandleDrag>,
    cached: RefCell<Option<Rc<Overlay>>>,
}

pub(super) struct Overlay {
    clip: ClipId,
    track: TrackId,
    revision: u64,
    start: Ticks,
    notes: Vec<Note>,
    tempo: TempoMap,
    phonemes: Vec<roll_singing::PhonemeSpan>,
    contour: PitchContour,
    spans: Vec<(Ticks, Ticks)>,
}

impl super::GridState {
    #[cfg(test)]
    fn overlay(&self, editor: &Editor, clip: ClipId) -> Option<Rc<Overlay>> {
        self.pitch_overlay(&self.sung_geometry(editor, clip))
    }

    pub(super) fn pitch_overlay(&self, geometry: &Option<Rc<Overlay>>) -> Option<Rc<Overlay>> {
        geometry
            .as_ref()
            .filter(|_| !self.preferences.hide_sung_pitch)
            .cloned()
    }

    pub(super) fn sung_geometry(&self, editor: &Editor, clip: ClipId) -> Option<Rc<Overlay>> {
        if !editor.is_singer() {
            return None;
        }
        let session = editor.session();
        let revision = session.revision();
        let track = editor.track();
        if let Some(overlay) = self
            .sung
            .cached
            .borrow()
            .as_ref()
            .filter(|o| o.revision == revision && o.clip == clip && o.track == track)
        {
            return Some(overlay.clone());
        }
        let target = session.midi_clip(clip)?;
        let frames = session.singer_frames(track).ok()?;
        let overlay = Rc::new(Overlay {
            clip,
            track,
            revision,
            start: target.start,
            notes: target.notes.clone(),
            tempo: session.project().tempo_map.clone(),
            phonemes: roll_singing::phoneme_spans(&frames, &session.project().tempo_map),
            contour: roll_singing::sung_contour(session, track, &frames),
            spans: roll_singing::note_pitch_spans(
                &target.notes,
                target.start,
                target.start + target.length,
            ),
        });
        self.sung.cached.replace(Some(overlay.clone()));
        Some(overlay)
    }
}

impl Overlay {
    pub(super) fn paint_phonemes(
        &self,
        window: &mut Window,
        cx: &mut crate::gpui::App,
        grid: Grid<'_>,
    ) {
        roll_singing::paint_phoneme_spans(
            window,
            cx,
            grid.area,
            &self.phonemes,
            &self.notes,
            self.start,
            f32::from(grid.row_height()),
            |pitch| {
                grid.pitches
                    .iter()
                    .position(|p| *p == pitch)
                    .map(|row| grid.area.origin.y + grid.row_height() * row as f32)
            },
            |tick| grid.x(tick - self.start),
            |_| rgb(0xffffff).into(),
            rgb(0xc7d3e6).into(),
        );
    }

    pub(super) fn paint(&self, window: &mut Window, grid: Grid<'_>, drag: Option<&HandleDrag>) {
        let project = |tick, pitch| point(grid.x(tick - self.start), grid.run_y(pitch));
        roll_singing::paint_curve(
            window,
            &self.contour,
            &self.spans,
            project,
            rgb(0xffce78).into(),
        );
        roll_singing::paint_handles(
            window,
            &self.notes,
            self.start,
            &self.tempo,
            project,
            rgb(0x64c8ff).into(),
            px(8.),
        );
        if let Some(drag) = drag.filter(|d| d.moved()) {
            window.paint_quad(fill(
                Bounds {
                    origin: drag.spot + (drag.current - drag.origin) - point(px(5.), px(5.)),
                    size: size(px(10.), px(10.)),
                },
                rgb(0xffce78),
            ));
        }
    }

    pub(super) fn grab(
        &self,
        grid: Grid<'_>,
        pos: Point<Pixels>,
        touch: bool,
    ) -> Option<HandleDrag> {
        let mut nearest = None;
        let mut reach = if touch { 12. } else { 4. };
        for (index, note) in self.notes.iter().enumerate() {
            for (handle, tick, pitch) in
                roll_singing::handle_positions(note, self.start, &self.tempo)
            {
                let spot = point(grid.x(tick - self.start), grid.run_y(pitch));
                let distance = f32::from((pos.x - spot.x).abs().max((pos.y - spot.y).abs()));
                if distance <= reach && grid.area.contains(&spot) {
                    reach = distance;
                    nearest = Some(HandleDrag {
                        clip: self.clip,
                        index,
                        handle,
                        revision: self.revision,
                        origin: pos,
                        current: pos,
                        spot,
                    });
                }
            }
        }
        nearest
    }
}

/// A pending boundary pin. Only release writes the session.
#[derive(Clone, Copy)]
pub(super) struct Boundary {
    revision: u64,
    index: usize,
    from: f64,
    limit: f64,
}

impl Boundary {
    pub(super) fn grab(
        editor: &Editor,
        note: RollNote,
        grid: Grid<'_>,
        x: Pixels,
        touch: bool,
    ) -> Option<Self> {
        let session = editor.session();
        let clip = session.midi_clip(note.clip)?;
        let target = clip.notes.get(note.index)?;
        let reach = px(if touch { 7. } else { 2.5 });
        // Leave room to move even a densely segmented note by its head.
        if x - grid.x(note.start) <= reach || grid.x(note.start + note.length) - x <= reach {
            return None;
        }
        let widths = session
            .project()
            .track(editor.track())?
            .kind
            .as_singer()?
            .voice
            .as_ref()
            .and_then(|v| v.consonants.as_ref());
        let seconds = |tick| {
            session
                .project()
                .tempo_map
                .ticks_to_seconds(clip.start + tick)
                .0
        };
        let at = seconds(grid.tick(x));
        let end = seconds(target.end());
        let slack = (seconds(grid.tick(x + reach)) - at)
            .abs()
            .max((at - seconds(grid.tick(x - reach))).abs());
        let (index, from) = roll_singing::grabbed_phoneme_boundary(
            target,
            seconds(note.start),
            end,
            at,
            slack,
            widths,
        )?;
        Some(Self {
            revision: session.revision(),
            index,
            from,
            limit: auris_session::Session::phoneme_duration_limit(end - from),
        })
    }

    fn duration(self, tempo: &TempoMap, tick: Ticks) -> f64 {
        (tempo.ticks_to_seconds(tick).0 - self.from)
            .clamp(auris_session::MIN_PHONEME_SECONDS, self.limit)
    }

    pub(super) fn paint(
        self,
        window: &mut Window,
        cx: &mut crate::gpui::App,
        grid: Grid<'_>,
        geometry: &Overlay,
        note: RollNote,
        x: Pixels,
    ) {
        let Some(bounds) = grid.note_bounds(note) else {
            return;
        };
        let duration = self.duration(&geometry.tempo, geometry.start + grid.tick(x));
        let tick = geometry
            .tempo
            .seconds_to_ticks(auris_session::prelude::Seconds(self.from + duration));
        window.paint_quad(fill(
            Bounds {
                origin: point(grid.x(tick - geometry.start) - px(1.), bounds.origin.y),
                size: size(px(2.), bounds.size.height),
            },
            rgb(0xffce78),
        ));
        super::super::roll_note::paint_readout(
            window,
            cx,
            grid.area,
            bounds,
            &[format!("{:.0} ms", duration * 1000.)],
            super::readout_style(),
        );
    }

    pub(super) fn commit(self, editor: &mut Editor, note: RollNote, tick: Ticks) -> Result<()> {
        if editor.session().revision() != self.revision
            || editor.roll_notes().nth(note.index) != Some(note)
        {
            return Err("The singer clip changed".into());
        }
        let duration = self.duration(
            &editor.session().project().tempo_map,
            editor.clip_start() + tick,
        );
        editor.singer_session().set_phoneme_duration(
            note.clip,
            note.index,
            self.index,
            Some(duration),
        )?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct HandleDrag {
    clip: ClipId,
    index: usize,
    handle: OrnamentHandle,
    revision: u64,
    origin: Point<Pixels>,
    pub(super) current: Point<Pixels>,
    spot: Point<Pixels>,
}

impl HandleDrag {
    pub(super) fn moved(&self) -> bool {
        (self.origin.x - self.current.x)
            .abs()
            .max((self.origin.y - self.current.y).abs())
            >= px(3.)
    }
    pub(super) fn commit(self, editor: &mut Editor, grid: Grid<'_>) -> Result<()> {
        if editor.roll_clip() != Some(self.clip) || editor.session().revision() != self.revision {
            return Err("The singer clip changed".into());
        }
        let note = editor
            .session()
            .midi_clip(self.clip)
            .and_then(|c| c.notes.get(self.index))
            .cloned()
            .ok_or("The note changed")?;
        let target = self.spot + (self.current - self.origin);
        let top = *grid.pitches.first().ok_or("No pitch rows")?;
        let pitch = top as f32 + 0.5 - (target.y - grid.area.origin.y) / grid.row_height();
        let start = editor.clip_start();
        roll_singing::shape_ornament(
            editor.singer_session(),
            self.clip,
            self.index,
            &note,
            start,
            self.handle,
            start + grid.tick(target.x),
            pitch,
        )?;
        Ok(())
    }
}

pub(super) fn ornament_buttons(
    mut row: Div,
    view: &PianoRoll,
    selected: RollNote,
    cx: &Context<PianoRoll>,
) -> Div {
    let Ok(editor) = &view.editor else { return row };
    let Some(note) = editor
        .session()
        .midi_clip(selected.clip)
        .and_then(|c| c.notes.get(selected.index))
    else {
        return row;
    };
    let revision = editor.session().revision();
    let clip = selected.clip;
    let index = selected.index;
    for (id, key) in [
        (
            "scoop",
            if note.scoop.is_some() {
                Key::MenuRemoveScoop
            } else {
                Key::MenuAddScoop
            },
        ),
        (
            "fall",
            if note.fall.is_some() {
                Key::MenuRemoveFall
            } else {
                Key::MenuAddFall
            },
        ),
        (
            "vibrato",
            if note.vibrato.is_some() {
                Key::MenuRemoveVibrato
            } else {
                Key::MenuAddVibrato
            },
        ),
        ("reset-ornaments", Key::MenuResetOrnaments),
    ] {
        row = row.child(button(id, key.get(ui_language())).on_click(cx.listener(
            move |view, _, _, cx| {
                view.edit(
                    |editor| {
                        if editor.roll_clip() != Some(clip)
                            || editor.session().revision() != revision
                        {
                            return Err("The singer clip changed".into());
                        }
                        let session = editor.singer_session();
                        match key {
                            Key::MenuAddScoop | Key::MenuRemoveScoop => session.set_note_scoop(
                                clip,
                                index,
                                (key == Key::MenuAddScoop).then(Default::default),
                            )?,
                            Key::MenuAddFall | Key::MenuRemoveFall => session.set_note_fall(
                                clip,
                                index,
                                (key == Key::MenuAddFall).then(Default::default),
                            )?,
                            Key::MenuAddVibrato | Key::MenuRemoveVibrato => session
                                .set_note_vibrato(
                                    clip,
                                    index,
                                    (key == Key::MenuAddVibrato).then(Default::default),
                                )?,
                            _ => session.clear_note_ornaments(clip, index)?,
                        }
                        Ok(())
                    },
                    cx,
                );
                if view.message.is_none() {
                    view.grid.menu = None;
                }
            },
        )));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_drag_preserves_note_edges_and_undo_and_rejects_stale_pins() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_singer_track("Singer").unwrap();
        let clip = editor.roll_clip().unwrap();
        editor.toggle_roll_note(Ticks(120), Ticks(720), 66).unwrap();
        editor
            .singer_session()
            .set_note_lyric(clip, 0, "か")
            .unwrap();
        let note = editor.roll_notes().next().unwrap();
        let grid = Grid {
            area: Bounds {
                origin: point(px(42.), px(70.)),
                size: size(px(480.), px(240.)),
            },
            start: Ticks(0),
            length: Ticks(960),
            snap: &|_| crate::gpui_roll::roll_grid::NoteSnap {
                grid: Ticks(120),
                origin: Ticks::ZERO,
                relative: false,
            },
            snap_ends: true,
            pitches: &[71, 70, 69, 68, 67, 66, 65, 64, 63, 62, 61, 60],
        };
        let session = editor.session();
        let tempo = &session.project().tempo_map;
        let start = tempo.ticks_to_seconds(note.start).0;
        let cut = session.phoneme_boundaries(clip, 0)[0].0;
        let tick =
            |seconds| tempo.seconds_to_ticks(auris_session::prelude::Seconds(start + seconds));
        let target = tick(0.150);
        let grab = |x| Boundary::grab(&editor, note, grid, x, true);
        assert!(grab(grid.x(note.start)).is_none());
        assert!(grab(grid.x(note.start + note.length)).is_none());
        let boundary = grab(grid.x(tick(cut)) + px(1.)).unwrap();
        boundary.commit(&mut editor, note, target).unwrap();
        assert!((editor.session().phoneme_boundaries(clip, 0)[0].0 - 0.150).abs() < 0.002);
        assert_eq!(editor.roll_notes().next(), Some(note));
        assert!(boundary.commit(&mut editor, note, target).is_err());
        editor.undo();
        assert_eq!(editor.session().phoneme_boundaries(clip, 0)[0].0, cut);
    }

    #[test]
    fn hidden_pitch_keeps_timed_phonemes_and_tracks_edits() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_singer_track("Singer").unwrap();
        let clip = editor.roll_clip().unwrap();
        editor.toggle_roll_note(Ticks(120), Ticks(960), 66).unwrap();
        editor
            .singer_session()
            .set_note_lyric(clip, 0, "か")
            .unwrap();
        let mut state = super::super::GridState::default();
        let first = state.sung_geometry(&editor, clip).unwrap();
        assert_eq!(first.phonemes.len(), 2);
        assert_eq!(first.phonemes[0].to, first.phonemes[1].from);
        state.toggle_sung_pitch();
        let hidden = state.sung_geometry(&editor, clip);
        assert!(state.pitch_overlay(&hidden).is_none());
        assert!(Rc::ptr_eq(&first, hidden.as_ref().unwrap()));
        editor
            .singer_session()
            .set_phoneme_duration(clip, 0, 0, Some(0.150))
            .unwrap();
        let pinned = state.sung_geometry(&editor, clip).unwrap();
        let consonant = &pinned.phonemes[0];
        assert_eq!(consonant.symbol, "k");
        let duration = pinned.tempo.ticks_to_seconds(consonant.to).0
            - pinned.tempo.ticks_to_seconds(consonant.from).0;
        assert!((duration - 0.150).abs() < 0.002, "{duration}");
        assert_eq!(consonant.to, pinned.phonemes[1].from);
        editor
            .singer_session()
            .set_note_lyric(clip, 0, "あ")
            .unwrap();
        let updated = state.sung_geometry(&editor, clip).unwrap();
        assert_eq!(updated.phonemes.len(), 1);
        assert_eq!(updated.phonemes[0].symbol, "a");
    }

    #[test]
    fn singer_overlay_refreshes_after_a_handle_drag_and_can_be_hidden() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_singer_track("Singer").unwrap();
        let clip = editor.roll_clip().unwrap();
        editor.toggle_roll_note(Ticks(120), Ticks(720), 66).unwrap();
        editor
            .singer_session()
            .set_note_scoop(clip, 0, Some(Default::default()))
            .unwrap();
        let mut state = super::super::GridState::default();
        let overlay = state.overlay(&editor, clip).unwrap();
        assert!(Rc::ptr_eq(&overlay, &state.overlay(&editor, clip).unwrap()));
        assert_eq!(overlay.spans, vec![(Ticks(120), Ticks(840))]);
        let grid = Grid {
            area: Bounds {
                origin: point(px(42.), px(70.)),
                size: size(px(480.), px(240.)),
            },
            start: Ticks(0),
            length: Ticks(960),
            snap: &|_| crate::gpui_roll::roll_grid::NoteSnap {
                grid: Ticks(120),
                origin: Ticks::ZERO,
                relative: false,
            },
            snap_ends: true,
            pitches: &[71, 70, 69, 68, 67, 66, 65, 64, 63, 62, 61, 60],
        };
        let (_, tick, pitch) =
            roll_singing::handle_positions(&overlay.notes[0], overlay.start, &overlay.tempo)
                .next()
                .unwrap();
        let spot = point(grid.x(tick), grid.run_y(pitch));
        let mut drag = overlay.grab(grid, spot, true).unwrap();
        drag.current = point(grid.x(Ticks(300)), grid.run_y(63.));
        drag.clone().commit(&mut editor, grid).unwrap();
        assert!(drag.commit(&mut editor, grid).is_err());
        let updated = state.overlay(&editor, clip).unwrap();
        assert_eq!(updated.notes[0].scoop.unwrap().depth, 3.);
        assert!(!Rc::ptr_eq(&updated, &overlay));
        editor
            .singer_session()
            .set_note_fall(clip, 0, Some(Default::default()))
            .unwrap();
        editor
            .singer_session()
            .set_note_vibrato(clip, 0, Some(Default::default()))
            .unwrap();
        for (handle, to, depth) in [
            (OrnamentHandle::Fall, 660, 64.),
            (OrnamentHandle::Vibrato, 420, 67.),
        ] {
            let overlay = state.overlay(&editor, clip).unwrap();
            let (_, tick, pitch) =
                roll_singing::handle_positions(&overlay.notes[0], overlay.start, &overlay.tempo)
                    .find(|(h, _, _)| *h == handle)
                    .unwrap();
            let offset = point(px(3.), px(2.));
            let mut drag = overlay
                .grab(grid, point(grid.x(tick), grid.run_y(pitch)) + offset, true)
                .unwrap();
            assert_eq!(drag.handle, handle);
            drag.current = point(grid.x(Ticks(to)), grid.run_y(depth)) + offset;
            drag.commit(&mut editor, grid).unwrap();
        }
        let final_state = state.overlay(&editor, clip).unwrap();
        assert_eq!(final_state.notes[0].fall.unwrap().depth, 2.);
        assert_eq!(final_state.notes[0].vibrato.unwrap().depth, 1.);
        state.toggle_sung_pitch();
        assert!(state.overlay(&editor, clip).is_none());
        let path = root.path().join("roll.json");
        state.save_preferences(&path).unwrap();
        state.reset_score();
        assert!(state.overlay(&editor, clip).is_none());
        let mut restored = super::super::GridState::load(&path);
        assert!(restored.overlay(&editor, clip).is_none());
        restored.toggle_sung_pitch();
        assert!(restored.overlay(&editor, clip).is_some());
    }
}
