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
    contour: PitchContour,
    spans: Vec<(Ticks, Ticks)>,
}

impl super::GridState {
    pub(super) fn overlay(&self, editor: &Editor, clip: ClipId) -> Option<Rc<Overlay>> {
        if self.preferences.hide_sung_pitch || !editor.is_singer() {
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
