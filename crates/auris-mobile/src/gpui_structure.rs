//! Touch controls for the arrangement's section labels.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::prelude::{SectionMap, Ticks};

use crate::gpui::{
    Bounds, Context, Div, Pixels, Point, Stateful, div, prelude::*, px, relative, rgb,
};

use super::super::{
    button,
    structure_ui::{named_boundaries, section_label, structure_spans},
    transport_position::format_position,
};
use super::{PianoRoll, Pointer, Range, pointer_input};

const HANDLE: Pixels = px(6.);

#[derive(Clone, Copy)]
struct BoundaryDrag {
    from: Ticks,
    to: Ticks,
    grab_offset: Ticks,
}

#[derive(Clone, Copy)]
struct SectionPress {
    down: Point<Pixels>,
    drag: Option<BoundaryDrag>,
    moved: bool,
}

#[derive(Default)]
pub(super) struct StructureLane {
    visibility: Option<bool>,
    press: Option<SectionPress>,
    menu: Option<Ticks>,
}

impl StructureLane {
    pub(super) fn visible(&self, sections: &SectionMap) -> bool {
        self.visibility.unwrap_or(!sections.points().is_empty())
    }

    pub(super) fn pressed(&self) -> bool {
        self.press.is_some()
    }

    pub(super) fn cancel_interaction(&mut self) {
        self.press = None;
        self.menu = None;
    }
}

impl PianoRoll {
    pub(super) fn structure_toggle(&self, cx: &Context<Self>) -> Stateful<Div> {
        let visible = self.editor.as_ref().is_ok_and(|editor| {
            self.arrangement
                .structure
                .visible(&editor.project().sections)
        });
        button(
            "show-structure",
            Key::CmdShowStructureLane.get(ui_language()),
        )
        .when(visible, |button| button.bg(rgb(palette().selected)))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.arrangement.structure.visibility = Some(!visible);
            view.arrangement.structure.cancel_interaction();
            cx.notify();
        }))
    }

    pub(super) fn structure_lane(
        &self,
        range: Range,
        label_width: Pixels,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let editor = self.editor.as_ref().ok()?;
        let authored = &editor.project().sections;
        let drag = self
            .arrangement
            .structure
            .press
            .and_then(|press| press.drag);
        let preview = drag.filter(|drag| drag.from != drag.to).map(|drag| {
            let mut sections = authored.clone();
            sections.move_point(drag.from, drag.to);
            sections
        });
        let sections = preview.as_ref().unwrap_or(authored);
        let blocks = structure_spans(sections, range.start, range.end);
        let lane = div()
            .id("structure-lane")
            .relative()
            .flex_1()
            .min_h(px(30.))
            .h(crate::gpui::rems(30. / 16.))
            .bg(rgb(palette().background))
            .overflow_hidden()
            .children(blocks.into_iter().map(|(span, shown)| {
                let movable = span.start == span.change;
                let held = drag.is_some_and(|drag| drag.to == span.change);
                div()
                    .absolute()
                    .top(px(2.))
                    .bottom(px(2.))
                    .left(relative(range.fraction(span.start)))
                    .right(relative(1. - range.fraction(span.end)))
                    .mx(px(1.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .bg(rgb(if held {
                        palette().selected
                    } else {
                        palette().soft
                    }))
                    .children(movable.then(|| {
                        div().w(HANDLE).h_full().flex_shrink_0().bg(rgb(if held {
                            palette().accent
                        } else {
                            palette().border
                        }))
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .px(px(4.))
                            .text_size(crate::gpui::rems(11. / 16.))
                            .truncate()
                            .child(shown),
                    )
            }));
        let lane = pointer_input(lane, cx, move |view, area, phase, point, cx| {
            view.structure_pointer(range, area, phase, point, cx);
        });
        Some(
            div()
                .flex()
                .child(
                    div()
                        .w(label_width)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_size(crate::gpui::rems(0.75))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(Key::CmdShowStructureLane.get(ui_language())),
                        ),
                )
                .child(lane),
        )
    }

    fn structure_pointer(
        &mut self,
        range: Range,
        area: Bounds<Pixels>,
        phase: Pointer,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        let limit = (editor.timeline_end() - Ticks(1)).max_zero();
        let tick = range.tick(area, point.x);
        let bar = editor.signatures().bar_floor(tick.min(limit));
        let state = &mut self.arrangement.structure;
        match phase {
            Pointer::Start => {
                let drag =
                    named_boundaries(editor.project().sections.points(), (range.start, range.end))
                        .map(|at| (at, point.x - range.x(area, at) - px(1.)))
                        .filter(|(_, offset)| (-px(4.)..HANDLE + px(4.)).contains(offset))
                        .min_by(|(_, a), (_, b)| a.abs().as_f32().total_cmp(&b.abs().as_f32()))
                        .map(|(at, _)| BoundaryDrag {
                            from: at,
                            to: at,
                            grab_offset: tick - at,
                        });
                state.press = Some(SectionPress {
                    down: point,
                    drag,
                    moved: false,
                });
            }
            Pointer::Cancel => state.press = None,
            Pointer::Move | Pointer::End => {
                let Some(mut press) = state.press.take() else {
                    return;
                };
                press.moved |= (point.x - press.down.x).abs() >= px(6.)
                    || (point.y - press.down.y).abs() >= px(6.);
                if let Some(drag) = &mut press.drag
                    && press.moved
                {
                    drag.to = editor
                        .signatures()
                        .bar_floor((tick - drag.grab_offset).clamp(Ticks::ZERO, limit));
                }
                if matches!(phase, Pointer::Move) {
                    state.press = Some(press);
                } else if !press.moved {
                    state.menu = Some(bar);
                } else if let Some(drag) = press.drag
                    && drag.from != drag.to
                {
                    self.edit(|editor| editor.move_section(drag.from, drag.to), cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn structure_menu(&self, cx: &Context<Self>) -> Option<Div> {
        let at = self.arrangement.structure.menu?;
        let editor = self.editor.as_ref().ok()?;
        let sections = &editor.project().sections;
        let named = sections.section_at(at);
        let title = named.map_or_else(
            || Key::SetSectionTitle.get(ui_language()).to_owned(),
            |(label, instance)| section_label(sections, label, instance),
        );
        let position = format_position(at, editor.signatures());
        let initial = named.map_or("", |(label, _)| label).to_owned();
        let document = editor.document().to_owned();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(format!("{title} · {position}"))
                .child(
                    button("name-section", Key::MenuSetSectionHere.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.arrangement.structure.menu = None;
                            let document = document.clone();
                            view.request_editor_text(
                                Key::SetSectionTitle,
                                &initial,
                                move |editor, name| {
                                    if editor.document() == document.as_path() {
                                        editor.set_section(at, Some(name.to_owned()))?;
                                    }
                                    Ok(())
                                },
                                cx,
                            );
                            cx.notify();
                        }),
                    ),
                )
                .children(named.is_some().then(|| {
                    button(
                        "remove-section",
                        Key::MenuRemoveSectionHere.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.arrangement.structure.menu = None;
                        view.edit(|editor| editor.remove_section(at), cx);
                    }))
                }))
                .children(named.is_some().then(|| {
                    button("end-sections", Key::MenuEndSectionsHere.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.arrangement.structure.menu = None;
                            view.edit(|editor| editor.set_section(at, None), cx);
                        }),
                    )
                }))
                .child(
                    button("close-structure-menu", Key::Cancel.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.arrangement.structure.menu = None;
                            cx.notify();
                        }),
                    ),
                ),
        )
    }
}
