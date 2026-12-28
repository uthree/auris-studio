//! Touch adapter for the desktop piano roll's pitch and controller lanes.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::prelude::{CONTROLLER_MAX, ClipCurve, ClipId, CurvePoint, Ticks};

use crate::gpui::{
    Bounds, Context, Corners, Div, PathBuilder, Pixels, Point, Stateful, Window, canvas, div, fill,
    point, prelude::*, px, rgb, size, uniform_list,
};

use super::{
    PianoRoll, button,
    pointer_input::{Pointer, pointer_input},
};

#[path = "../../auris-gpui/src/ui/roll_curve_ui.rs"]
mod shared;
use shared::{
    curve_label, curve_lane_choices_for, curve_line, curve_of_row, curve_point_at, curve_row,
    curve_scale, curve_tag, lane_id,
};

const LANE_HEIGHT: Pixels = px(72.);
const GRAB_RADIUS: Pixels = px(10.);

#[derive(Default)]
pub(super) struct CurveLane {
    pub(super) menu: bool,
    scroll: crate::gpui::ScrollHandle,
    selected: Option<(ClipId, ClipCurve, Ticks)>,
    drag: Option<CurveDrag>,
}

impl CurveLane {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
        self.menu = false;
    }
}

/// The same song-time window as the note grid above the lane.
#[derive(Clone, Copy)]
pub(super) struct LaneWindow {
    pub(super) clip: ClipId,
    pub(super) clip_start: Ticks,
    pub(super) clip_length: Ticks,
    pub(super) start: Ticks,
    pub(super) end: Ticks,
    pub(super) grid: Ticks,
    pub(super) gutter: Pixels,
    pub(super) rem: Pixels,
}

impl LaneWindow {
    fn scale_font(self) -> Pixels {
        (self.rem * 0.625).clamp(px(10.), px(16.))
    }

    fn span(self) -> f32 {
        (self.end - self.start).raw().max(1) as f32
    }

    fn x(self, area: Bounds<Pixels>, at: Ticks) -> Pixels {
        area.origin.x
            + area.size.width * ((self.clip_start + at - self.start).raw() as f32 / self.span())
    }

    fn raw_tick(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        let position = ((x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
        self.start - self.clip_start + Ticks((position * self.span()).round() as i64)
    }

    fn point(self, which: ClipCurve, area: Bounds<Pixels>, position: Point<Pixels>) -> CurvePoint {
        let at = (self.raw_tick(area, position.x) + self.clip_start).snap_nearest(self.grid)
            - self.clip_start;
        let row = (position.y - area.origin.y) / area.size.height.max(px(1.));
        CurvePoint {
            at: at.clamp(Ticks::ZERO, self.clip_length),
            value: curve_of_row(which, row),
        }
    }
}

#[derive(Clone, Copy)]
struct CurveDrag {
    clip: ClipId,
    curve: ClipCurve,
    revision: u64,
    from: Option<Ticks>,
    origin: Point<Pixels>,
    moved: bool,
    point: CurvePoint,
}

impl PianoRoll {
    fn show_strip(&mut self, which: ClipCurve, shown: bool) {
        self.set_curve_visibility(which, shown);
        self.curve_lane.drag = None;
        if shown {
            if let Some(index) = self.grid.curves().ordered().position(|lane| lane == which) {
                self.curve_lane.scroll.scroll_to_item(index);
            }
        } else if self
            .curve_lane
            .selected
            .is_some_and(|(_, lane, _)| lane == which)
        {
            self.curve_lane.selected = None;
        }
    }

    pub(super) fn focus_curve(&mut self, clip: ClipId, which: ClipCurve, at: Ticks) {
        self.show_strip(which, true);
        self.curve_lane.selected = Some((clip, which, at));
    }

    pub(super) fn curve_menu_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        button("roll-curve-lanes", Key::CurveLanes.get(ui_language()))
            .bg(rgb(if self.grid.source_curves_visible() {
                palette().selected
            } else {
                palette().raised
            }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.curve_lane.menu = true;
                view.curve_lane.drag = None;
                cx.notify();
            }))
    }

    pub(super) fn render_curve_menu(&self, rem: Pixels, cx: &Context<Self>) -> Div {
        let selected: Vec<_> = self.grid.curves().ordered().collect();
        let carried: Vec<_> = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| editor.session().midi_clip(editor.roll_clip()?))
            .map(|clip| clip.curves().collect())
            .unwrap_or_default();
        let (font, row_height) = super::ruler_labels::event_metrics(rem.into());
        let include_tension = self.editor.as_ref().is_ok_and(|editor| editor.is_singer());
        let mut choices = curve_lane_choices_for(&selected, &carried, include_tension);
        for number in 0..=CONTROLLER_MAX {
            let lane = ClipCurve::Controller(number);
            if !choices.contains(&lane) {
                choices.push(lane);
            }
        }
        let list = uniform_list(
            "midi-lane-picker",
            choices.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let which = choices[row];
                        let shown = selected.contains(&which);
                        let label = shared::curve_menu_label(which, &carried, ui_language());
                        button(
                            ("midi-curve-choice", lane_id(which)),
                            if shown { format!("✓ {label}") } else { label },
                        )
                        .w_full()
                        .text_size(px(font))
                        .h(px(row_height))
                        .bg(rgb(if shown {
                            palette().selected
                        } else {
                            palette().raised
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.show_strip(which, !view.grid.curves().contains(which));
                            view.curve_lane.menu = false;
                            cx.notify();
                        }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button("close-curve-picker", super::Panel::Roll.label())
                            .min_h(px(row_height))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.curve_lane.menu = false;
                                cx.notify();
                            })),
                    )
                    .child(Key::CurveLanes.get(ui_language())),
            )
            .child(list)
    }

    pub(super) fn performed_bend_lane(
        &self,
        view: LaneWindow,
        points: std::sync::Arc<Vec<CurvePoint>>,
    ) -> Div {
        let playhead = self.playhead;
        div()
            .flex()
            .flex_none()
            .h(LANE_HEIGHT)
            .child(
                div()
                    .w(view.gutter)
                    .flex_none()
                    .truncate()
                    .text_size(view.scale_font())
                    .child(curve_tag(ClipCurve::Bend, ui_language())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .bg(rgb(palette().background))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |area, (), window, _| {
                                paint_curve(
                                    window,
                                    area,
                                    view,
                                    ClipCurve::Bend,
                                    &points,
                                    Handles::Hidden,
                                    playhead,
                                );
                            },
                        )
                        .size_full(),
                    ),
            )
    }

    pub(super) fn render_curve_lane(&self, view: LaneWindow, cx: &Context<Self>) -> Option<Div> {
        if !self.grid.source_curves_visible() {
            return None;
        }
        let strips = self
            .grid
            .curves()
            .ordered()
            .filter_map(|which| self.curve_strip(view, which, cx));
        Some(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .flex_shrink_0()
                .max_h(crate::gpui::relative(0.55))
                .child(
                    div()
                        .id("roll-curve-stack")
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .gap(px(4.))
                        .track_scroll(&self.curve_lane.scroll)
                        .overflow_y_scroll()
                        .children(strips),
                ),
        )
    }

    fn curve_strip(&self, view: LaneWindow, which: ClipCurve, cx: &Context<Self>) -> Option<Div> {
        let id = lane_id(which);
        let editor = self.editor.as_ref().ok()?;
        let clip = editor.session().midi_clip(view.clip)?;
        let original = clip.curve(which).to_vec();
        let has_points = !original.is_empty();
        let selected = self
            .curve_lane
            .selected
            .filter(|&(id, curve, at)| {
                id == view.clip && curve == which && original.iter().any(|point| point.at == at)
            })
            .map(|(_, _, at)| at);
        let held = self
            .curve_lane
            .drag
            .filter(|drag| drag.clip == view.clip && drag.curve == which);
        let mut drawn = original.clone();
        if let Some(held) = held {
            drawn.retain(|point| Some(point.at) != held.from && point.at != held.point.at);
            drawn.push(held.point);
            drawn.sort_by_key(|point| point.at);
        }
        let highlight = held.map(|held| held.point.at).or(selected);
        let playhead = self.playhead;
        let surface = div()
            .id(("midi-curve-body", id))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(rgb(palette().background))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        paint_curve(
                            window,
                            area,
                            view,
                            which,
                            &drawn,
                            Handles::Editable(highlight),
                            playhead,
                        );
                    },
                )
                .size_full(),
            );
        let revision = editor.session().revision();
        let surface = pointer_input(surface, cx, move |host, area, phase, position, cx| {
            if host
                .curve_lane
                .drag
                .is_some_and(|drag| drag.curve != which || drag.clip != view.clip)
            {
                return;
            }
            match phase {
                Pointer::Start => {
                    let tick = view.raw_tick(area, position.x);
                    if tick < Ticks::ZERO || tick > view.clip_length {
                        return;
                    }
                    let radius = Ticks(
                        ((GRAB_RADIUS / area.size.width.max(px(1.))) * view.span()).ceil() as i64,
                    );
                    let from = curve_point_at(&original, view.clip_length, tick, radius);
                    let point = from
                        .and_then(|at| original.iter().find(|point| point.at == at).copied())
                        .unwrap_or_else(|| view.point(which, area, position));
                    host.curve_lane.drag = Some(CurveDrag {
                        clip: view.clip,
                        curve: which,
                        revision,
                        from,
                        origin: position,
                        moved: false,
                        point,
                    });
                }
                Pointer::Move => {
                    let Some(drag) = &mut host.curve_lane.drag else {
                        return;
                    };
                    drag.moved |= (position.x - drag.origin.x).abs() >= px(3.)
                        || (position.y - drag.origin.y).abs() >= px(3.);
                    if drag.moved {
                        drag.point = view.point(which, area, position);
                    }
                }
                Pointer::End => {
                    let Some(drag) = host.curve_lane.drag.take() else {
                        return;
                    };
                    let point = if drag.moved
                        || (position.x - drag.origin.x).abs() >= px(3.)
                        || (position.y - drag.origin.y).abs() >= px(3.)
                    {
                        view.point(which, area, position)
                    } else {
                        drag.point
                    };
                    host.edit(
                        |editor| {
                            if editor.roll_clip() != Some(drag.clip)
                                || editor.session().revision() != drag.revision
                            {
                                return Err(Key::MobileCurvePointChanged.get(ui_language()).into());
                            }
                            editor.edit_roll_curve(drag.clip, drag.curve, drag.from, point)
                        },
                        cx,
                    );
                    if host.message.is_none() {
                        host.curve_lane.selected = Some((drag.clip, drag.curve, point.at));
                    }
                }
                Pointer::Cancel => {
                    host.curve_lane.drag = None;
                }
            }
            cx.notify();
        });
        let (high, low) = curve_scale(which);
        let (font, height) = super::ruler_labels::event_metrics(view.rem.into());
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .max_w_full()
                    .child(curve_label(which, ui_language())),
            )
            .children(selected.map(|at| {
                button(
                    ("delete-curve-point", id),
                    Key::MenuDelete.get(ui_language()),
                )
                .min_h(px(height))
                .min_w(px(48.))
                .flex_shrink_0()
                .on_click(cx.listener(move |host, _, _, cx| {
                    host.edit(
                        |editor| editor.erase_roll_curve(view.clip, which, Some(at)),
                        cx,
                    );
                    host.curve_lane.selected = None;
                }))
            }))
            .children(has_points.then(|| {
                button(("clear-curve", id), Key::StraightenCurve.get(ui_language()))
                    .min_h(px(height))
                    .min_w(px(48.))
                    .flex_shrink_0()
                    .on_click(cx.listener(move |host, _, _, cx| {
                        host.edit(|editor| editor.erase_roll_curve(view.clip, which, None), cx);
                        if selected.is_some() {
                            host.curve_lane.selected = None;
                        }
                    }))
            }))
            .child(
                button(("close-curve-lane", id), Key::Close.get(ui_language()))
                    .min_h(px(height))
                    .min_w(px(48.))
                    .flex_shrink_0()
                    .on_click(cx.listener(move |host, _, _, cx| {
                        host.show_strip(which, false);
                        cx.notify();
                    })),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.))
                .text_size(px(font))
                .child(tools)
                .child(
                    div()
                        .flex()
                        .h(LANE_HEIGHT)
                        .child(
                            div()
                                .w(view.gutter)
                                .flex_shrink_0()
                                .px(px(3.))
                                .bg(rgb(palette().surface))
                                .flex()
                                .flex_col()
                                .justify_between()
                                .text_size(view.scale_font())
                                .line_height(px(21.))
                                .child(high)
                                .child(div().truncate().child(curve_tag(which, ui_language())))
                                .child(low),
                        )
                        .child(surface),
                ),
        )
    }
}

enum Handles {
    Hidden,
    Editable(Option<Ticks>),
}

fn paint_curve(
    window: &mut Window,
    area: Bounds<Pixels>,
    view: LaneWindow,
    which: ClipCurve,
    points: &[CurvePoint],
    handles: Handles,
    playhead: Option<Ticks>,
) {
    let at = |tick, value| {
        point(
            view.x(area, tick),
            area.origin.y + area.size.height * curve_row(which, value),
        )
    };
    let left = view.x(area, Ticks::ZERO).max(area.left());
    let right = view.x(area, view.clip_length).min(area.right());
    if right > left {
        window.paint_quad(fill(
            Bounds::new(
                point(left, area.top()),
                size(right - left, area.size.height),
            ),
            rgb(palette().grid_beat),
        ));
    }
    let zero =
        (area.origin.y + area.size.height * curve_row(which, 0.)).min(area.bottom() - px(1.));
    window.paint_quad(fill(
        Bounds::new(point(area.left(), zero), size(area.size.width, px(1.))),
        rgb(palette().grid_bar),
    ));
    let mut line = curve_line(points, view.clip_length);
    if let Some(first) = line.next() {
        let mut path = PathBuilder::stroke(px(1.5));
        path.move_to(at(first.at, first.value));
        for point in line {
            path.line_to(at(point.at, point.value));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(palette().accent));
        }
    }
    if let Handles::Editable(selected) = handles {
        for point in points.iter().filter(|point| point.at <= view.clip_length) {
            let centre = at(point.at, point.value);
            if centre.x < area.left() || centre.x > area.right() {
                continue;
            }
            let selected = Some(point.at) == selected;
            let r = px(if selected { 5. } else { 3.5 });
            let dot = Bounds::new(centre - crate::gpui::point(r, r), size(r * 2., r * 2.));
            window.paint_quad(
                fill(
                    dot,
                    rgb(if selected {
                        palette().warning
                    } else {
                        palette().accent
                    }),
                )
                .corner_radii(Corners::all(r)),
            );
        }
    }
    if let Some(tick) = playhead {
        let x = view.x(area, tick - view.clip_start);
        window.paint_quad(fill(
            Bounds::new(point(x, area.top()), size(px(1.), area.size.height)),
            rgb(palette().playhead),
        ));
    }
}
