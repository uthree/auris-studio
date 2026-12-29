use super::ui_language;
use crate::gpui_roll::palette;
use auris_i18n::{Key, audio};
fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

use std::{collections::BTreeMap, rc::Rc};

use auris_session::prelude::{
    AutomationCurve, AutomationLane, AutomationPoint, ParamDescriptor, ParamTarget, Ticks, TrackId,
};

use crate::{
    editor::Editor,
    gpui::{
        Bounds, ContentMask, Context, Div, Pixels, Point, Stateful, canvas, div, prelude::*, px,
        rgb,
    },
};

use super::{
    Panel, PianoRoll,
    arrangement::{Range, paint_timeline},
    automation_geometry::{self, ROW_HEIGHT},
    button,
    pointer_input::Pointer,
};

#[derive(Default)]
pub(super) struct AutomationEditor {
    opened: BTreeMap<TrackId, ParamTarget>,
    choices: Vec<(ParamTarget, String)>,
    focus: Option<ParamTarget>,
    selected: Option<(ParamTarget, Ticks)>,
    drag: Option<PointDrag>,
    free_time: bool,
}

#[derive(Clone, Copy)]
struct PointDrag {
    target: ParamTarget,
    from: Option<Ticks>,
    point: AutomationPoint,
    initial: AutomationPoint,
    press: Point<Pixels>,
}

#[derive(Clone)]
pub(super) struct AutomationPlot {
    pub(super) target: ParamTarget,
    parameter: ParamDescriptor,
    lane: Option<AutomationLane>,
    resting: f32,
    selected: Option<Ticks>,
    drag: Option<PointDrag>,
}

impl AutomationPlot {
    fn values(&self) -> (f32, f32) {
        (self.parameter.min, self.parameter.max)
    }

    fn visible_lane(&self) -> Option<AutomationLane> {
        let mut lane = self.lane.clone();
        if let Some(drag) = self.drag {
            if let Some(lane) = &mut lane {
                if let Some(from) = drag.from {
                    lane.move_point(from, drag.point.tick, drag.point.value);
                } else {
                    lane.set_point(drag.point.tick, drag.point.value);
                }
            } else {
                let curve = if self.parameter.steps.is_some() {
                    AutomationCurve::Hold
                } else {
                    AutomationCurve::Linear
                };
                lane = Some(AutomationLane::single(self.target, None, curve, drag.point));
            }
        }
        lane
    }

    pub(super) fn lane_view(
        &self,
        range: Range,
        tint: u32,
        lines: Rc<[(u32, Ticks)]>,
        region: Option<(Ticks, Ticks)>,
        playhead: Option<Ticks>,
    ) -> Div {
        let values = self.values();
        let resting = self.resting;
        let selected = self.drag.map(|drag| drag.point.tick).or(self.selected);
        let lane = self.visible_lane();
        div()
            .relative()
            .w_full()
            .h(ROW_HEIGHT)
            .flex_shrink_0()
            .bg(rgb(palette().sunken))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                            paint_timeline(window, area, range, &lines, region, 0.15);
                            let y = automation_geometry::value_to_y(
                                resting,
                                values.0,
                                values.1,
                                area.origin.y,
                                area.size.height,
                            );
                            super::arrangement_paint::region_tint(
                                window,
                                Bounds {
                                    origin: crate::gpui::point(area.origin.x, y),
                                    size: crate::gpui::size(area.size.width, px(1.)),
                                },
                                area.origin.x,
                                area.origin.x + area.size.width,
                                rgb(palette().border).into(),
                            );
                            if let Some(lane) = &lane {
                                automation_geometry::paint_curve(
                                    window,
                                    lane,
                                    values,
                                    |tick| range.x(area, tick) - area.origin.x,
                                    area,
                                    rgb(tint & 0xffffff).into(),
                                    selected,
                                );
                            }
                        });
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            super::arrangement_paint::region_tint(
                                window,
                                area,
                                x,
                                x + px(2.),
                                rgb(palette().playhead).into(),
                            );
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    pub(super) fn label(&self, cx: &Context<PianoRoll>) -> Div {
        let target = self.target;
        div().h(ROW_HEIGHT).flex_shrink_0().w_full().child(
            super::button_frame((
                "automation-lane-parameter",
                target.track().map_or(0, |id| id.0),
            ))
            .min_h_0()
            .h_full()
            .w_full()
            .overflow_hidden()
            .text_size(crate::gpui::rems(11. / 16.))
            .px(px(4.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(audio::parameter(&self.parameter.name, ui_language()).to_owned()),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                let Some(track) = target.track() else { return };
                view.show_automation_choices(track, cx);
            })),
        )
    }
}

impl AutomationEditor {
    pub(super) fn offer(
        &self,
        target: ParamTarget,
        written: bool,
    ) -> super::param_widget::AutomationOffer {
        super::param_widget::automation_offer(target, &self.opened, written)
    }

    pub(super) fn hide_lane(&mut self, track: TrackId) {
        self.opened.remove(&track);
        if self.focus.and_then(|target| target.track()) == Some(track) {
            self.focus = self.opened.values().next().copied();
            self.selected = None;
        }
        self.cancel_drag();
    }

    pub(super) fn opened_target(&self, track: TrackId) -> Option<ParamTarget> {
        self.opened.get(&track).copied()
    }

    pub(super) fn plots(&self, editor: &mut Editor) -> BTreeMap<TrackId, AutomationPlot> {
        self.opened
            .iter()
            .filter_map(|(&track, &target)| {
                let (parameter, resting) = editor.automation_parameter(target)?;
                Some((
                    track,
                    AutomationPlot {
                        target,
                        parameter,
                        resting,
                        lane: editor.project().automation.lane(target).cloned(),
                        selected: self
                            .selected
                            .filter(|(owner, _)| *owner == target)
                            .map(|(_, tick)| tick),
                        drag: self.drag.filter(|drag| drag.target == target),
                    },
                ))
            })
            .collect()
    }

    pub(super) fn dragging(&self) -> Option<ParamTarget> {
        self.drag.map(|drag| drag.target)
    }

    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }
}

impl PianoRoll {
    pub(super) fn show_automation_choices(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        self.arrangement.automation.choices = editor.automation_choices(track, ui_language());
        #[cfg(target_os = "android")]
        self.arrangement
            .automation
            .choices
            .extend(super::routing::output_automation_choices(editor, track));
        self.show_panel(Panel::Automation, cx);
    }

    pub(super) fn show_automation_lane(&mut self, target: ParamTarget, cx: &mut Context<Self>) {
        let Some(track) = target.track() else { return };
        let automation = &mut self.arrangement.automation;
        automation.opened.insert(track, target);
        automation.focus = Some(target);
        automation.selected = None;
        self.show_panel(Panel::Arrangement, cx);
    }

    pub(super) fn automation_action(
        &self,
        track: TrackId,
        cx: &Context<Self>,
    ) -> crate::gpui::Stateful<Div> {
        button("automation-targets", t(Key::HistoryAutomation)).on_click(cx.listener(
            move |view, _, _, cx| {
                view.show_automation_choices(track, cx);
            },
        ))
    }

    pub(super) fn render_automation_choices(&self, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("automation-parameters")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                button("automation-back", t(Key::MenuArrangement)).on_click(
                    cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx)),
                ),
            )
            .child(t(Key::HistoryAutomation))
            .children(self.arrangement.automation.choices.iter().enumerate().map(
                |(index, (target, label))| {
                    let target = *target;
                    super::button_frame(("automation-target", index))
                        .w_full()
                        .h_auto()
                        .min_h(px(44.))
                        .flex_shrink_0()
                        .rounded_lg()
                        .py(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(label.clone()),
                        )
                        .when(
                            target
                                .track()
                                .and_then(|track| self.arrangement.automation.opened_target(track))
                                == Some(target),
                            |b| b.bg(rgb(palette().selected)),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.show_automation_lane(target, cx);
                        }))
                },
            ))
    }

    pub(super) fn automation_lane_actions(
        &self,
        plots: &BTreeMap<TrackId, AutomationPlot>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let automation = &self.arrangement.automation;
        let target = automation.focus?;
        let track = target.track()?;
        let plot = plots.get(&track).filter(|plot| plot.target == target)?;
        let lane = plot.lane.as_ref();
        let selected = plot.selected.filter(|tick| {
            lane.is_some_and(|lane| lane.points().iter().any(|point| point.tick == *tick))
        });
        let curve = lane.map(|lane| match lane.curve {
            AutomationCurve::Linear => (t(Key::MenuCurveLine), AutomationCurve::Hold),
            AutomationCurve::Hold => (t(Key::MenuCurveStep), AutomationCurve::Linear),
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button(
                        "automation-time-snap",
                        format!(
                            "{} {}",
                            t(Key::SnapShort),
                            t(if automation.free_time {
                                Key::ValueOff
                            } else {
                                Key::ValueOn
                            })
                        ),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.arrangement.automation.free_time =
                            !view.arrangement.automation.free_time;
                        cx.notify();
                    })),
                )
                .children(curve.map(|(label, next)| {
                    button("automation-curve", label).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(|editor| editor.change_automation_curve(target, next), cx)
                        },
                    ))
                }))
                .children(selected.map(|tick| {
                    button("automation-delete-point", t(Key::MenuDelete)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.arrangement.automation.selected = None;
                            view.edit(|editor| editor.remove_automation_point(target, tick), cx);
                        },
                    ))
                }))
                .children(lane.map(|_| {
                    button("automation-clear-lane", t(Key::MenuClearAutomation)).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.arrangement.automation.selected = None;
                            view.edit(|editor| editor.clear_automation(target), cx);
                        }),
                    )
                }))
                .child(
                    button("automation-hide-lane", t(Key::ToolbarHide)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let automation = &mut view.arrangement.automation;
                            automation.hide_lane(track);
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    pub(super) fn automation_pointer(
        &mut self,
        plot: &AutomationPlot,
        range: Range,
        area: Bounds<Pixels>,
        phase: Pointer,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        let automation = &mut self.arrangement.automation;
        let raw_tick = range.tick(area, position.x);
        let tick = if automation.free_time {
            raw_tick
        } else {
            raw_tick.snap_nearest(editor.project().grid)
        };
        let values = plot.values();
        let value = plot.parameter.clamp(automation_geometry::y_to_value(
            position.y,
            values.0,
            values.1,
            area.origin.y,
            area.size.height,
        ));
        match phase {
            Pointer::Start => {
                let track_index = plot
                    .target
                    .track()
                    .and_then(|track| editor.track_rows().position(|row| row.id == track));
                let existing = plot.lane.as_ref().and_then(|lane| {
                    let points = automation_geometry::point_positions(
                        lane,
                        values,
                        |tick| range.x(area, tick) - area.origin.x,
                        area,
                    );
                    let grabbed = automation_geometry::point_at(&points, lane, position, px(10.))?;
                    lane.points()
                        .iter()
                        .find(|point| point.tick == grabbed)
                        .copied()
                });
                let initial = existing.unwrap_or(AutomationPoint::new(tick, value));
                automation.drag = Some(PointDrag {
                    target: plot.target,
                    from: existing.map(|point| point.tick),
                    initial,
                    point: initial,
                    press: position,
                });
                if let Some(index) = track_index {
                    self.edit(|editor| editor.select(index as i32), cx);
                }
            }
            Pointer::Move | Pointer::End => {
                let Some(drag) = &mut automation.drag else {
                    return;
                };
                drag.point.tick = if (position.x - drag.press.x).abs() > px(3.0) {
                    tick
                } else {
                    drag.initial.tick
                };
                drag.point.value = if (position.y - drag.press.y).abs() > px(3.0) {
                    value
                } else {
                    drag.initial.value
                };
                if matches!(phase, Pointer::End) {
                    let drag = automation.drag.take().expect("a point is held");
                    automation.focus = Some(drag.target);
                    automation.selected = Some((drag.target, drag.point.tick));
                    self.edit(
                        |editor| {
                            editor.write_automation(
                                drag.target,
                                drag.from,
                                drag.point.tick,
                                drag.point.value,
                            )
                        },
                        cx,
                    );
                }
            }
            Pointer::Cancel => automation.cancel_drag(),
        }
        cx.notify();
    }
}
