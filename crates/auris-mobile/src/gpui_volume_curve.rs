//! Long-note volume editing with a touch selection in place of right-click.
use super::{
    PianoRoll, button,
    contour_graph::{self, Colors, preset_key},
    controls::Panel,
    performance_dials::{pitch_settings, with_pitch_settings},
    pointer_input::{Pointer, pointer_input},
    ui_language,
};
use crate::{
    editor::{Editor, Result},
    gpui::{Bounds, Context, Div, Pixels, Point, canvas, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::prelude::*;

pub(super) struct Edit {
    clip: ClipId,
    revision: u64,
    index: usize,
    points: Vec<CurvePoint>,
    dragging: bool,
}

impl Edit {
    fn start(
        clip: ClipId,
        revision: u64,
        contour: &VolumeContour,
        area: Bounds<Pixels>,
        pos: Point<Pixels>,
    ) -> Self {
        let mut points = contour.points().to_vec();
        let index = contour_graph::nearest(&points, area, pos, 15.).unwrap_or_else(|| {
            let point = contour_graph::point_at(area, pos);
            let index = points.partition_point(|p| p.at < point.at);
            if points.get(index).is_some_and(|p| p.at == point.at) {
                points[index] = point;
            } else {
                points.insert(index, point);
            }
            index
        });
        Self {
            clip,
            revision,
            index,
            points,
            dragging: true,
        }
    }

    fn removable(&self) -> bool {
        !self.dragging && self.index > 0 && self.index + 1 < self.points.len()
    }
}

fn commit(editor: &mut Editor, clip: ClipId, contour: VolumeContour) -> Result<()> {
    let stack = editor.session().clip_transforms(clip)?;
    let mut settings = pitch_settings(stack);
    settings.volume_contour = contour;
    editor.update_performance(clip, with_pitch_settings(stack, settings))
}

pub(super) fn panel(editor: &Editor, edit: Option<&Edit>, cx: &Context<PianoRoll>) -> Div {
    let lang = ui_language();
    let mut rows = div().flex().flex_col().gap_2().child(
        button("curve-back", Panel::Performance.label())
            .flex_shrink_0()
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Performance, cx))),
    );
    let Some(clip) = editor.roll_clip() else {
        return rows.child(Key::MobileSelectClip.get(lang));
    };
    let revision = editor.session().revision();
    let current =
        pitch_settings(editor.session().clip_transforms(clip).unwrap_or_default()).volume_contour;
    let selected = current.preset();
    let edit = edit.filter(|e| e.clip == clip && e.revision == revision);
    let shown = edit.map_or_else(|| current.clone(), |e| VolumeContour::new(e.points.clone()));
    let active = edit.map(|e| e.index);
    let graph = div()
        .id("volume-contour-graph")
        .relative()
        .w_full()
        .h(px(150.))
        .flex_shrink_0()
        .bg(rgb(0x242b38))
        .child(
            canvas(
                |_, _, _| (),
                move |area, _, window, _| {
                    contour_graph::paint(
                        window,
                        area.dilate(px(-14.)),
                        &shown,
                        active,
                        Colors {
                            grid: rgb(0x354760).into(),
                            accent: rgb(0x64c8ff).into(),
                            active: rgb(0xffffff).into(),
                        },
                        5.,
                    );
                },
            )
            .size_full(),
        );
    rows = rows
        .child(Panel::VolumeContour.label())
        .child(pointer_input(
            graph,
            cx,
            move |view, area, phase, pos, cx| {
                let area = area.dilate(px(-14.));
                if matches!(phase, Pointer::Start) {
                    view.contour_edit = Some(Edit::start(clip, revision, &current, area, pos));
                } else if matches!(phase, Pointer::Cancel) {
                    view.contour_edit = None;
                } else if let Some(mut edit) = view.contour_edit.take() {
                    if edit.clip != clip || edit.revision != revision || !edit.dragging {
                        return;
                    }
                    if matches!(phase, Pointer::Move) {
                        contour_graph::move_point(&mut edit.points, edit.index, area, pos);
                    } else {
                        edit.dragging = false;
                        view.edit(
                            |editor| commit(editor, clip, VolumeContour::new(edit.points.clone())),
                            cx,
                        );
                        if view.message.is_some() {
                            return;
                        }
                        if let Ok(editor) = &view.editor {
                            edit.revision = editor.session().revision();
                        }
                    }
                    view.contour_edit = Some(edit);
                }
                cx.notify();
            },
        ))
        .child(
            div()
                .flex()
                .justify_between()
                .child(Key::VolumeContourStart.get(lang))
                .child(Key::VolumeContourEnd.get(lang)),
        )
        .child(Key::MobileContourHint.get(lang));
    if edit.is_some_and(Edit::removable) {
        rows = rows.child(
            button("curve-remove", Key::MenuDelete.get(lang))
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(mut state) = view
                        .contour_edit
                        .take()
                        .filter(|e| e.removable() && e.clip == clip && e.revision == revision)
                    {
                        state.points.remove(state.index);
                        view.edit(
                            |editor| commit(editor, clip, VolumeContour::new(state.points)),
                            cx,
                        );
                    }
                })),
        );
    }
    for (i, preset) in VolumeContourPreset::ALL.into_iter().enumerate() {
        rows = rows.child(
            button(("volume-preset", i), preset_key(preset).get(lang))
                .flex_shrink_0()
                .when(selected == Some(preset), |row| row.bg(rgb(0x246662)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.contour_edit = None;
                    view.edit(|editor| commit(editor, clip, preset.contour()), cx);
                })),
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpui::{point, size};

    #[test]
    fn curve_uses_locked_endpoints_and_keeps_source_notes() {
        let root = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::open(root.path(), auris_session::SessionOptions::headless()).unwrap();
        editor.add_track(false).unwrap();
        editor.toggle(0, 60).unwrap();
        let clip = editor.roll_clip().unwrap();
        let before = editor.project().clone();
        let area = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
        let flat = VolumeContourPreset::Flat.contour();
        let mut first = Edit::start(clip, 0, &flat, area, point(px(0.), px(0.)));
        first.dragging = false;
        assert!(!first.removable());
        let mut edit = Edit::start(clip, 0, &flat, area, point(px(100.), px(50.)));
        assert_eq!(edit.points[edit.index].at, Ticks(5000));
        contour_graph::move_point(&mut edit.points, edit.index, area, point(px(220.), px(75.)));
        assert_eq!(edit.points[edit.index].at, VolumeContour::END - Ticks(1));
        edit.dragging = false;
        assert!(edit.removable());
        let curve = VolumeContour::new(edit.points);
        commit(&mut editor, clip, curve.clone()).unwrap();
        assert_eq!(
            pitch_settings(editor.session().clip_transforms(clip).unwrap()).volume_contour,
            curve
        );
        assert_eq!(
            editor.session().midi_clip(clip).unwrap().notes,
            before.midi_clip(clip).unwrap().1.notes
        );
        editor.undo();
        assert_eq!(editor.project(), &before);
    }
}
