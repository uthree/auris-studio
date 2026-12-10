use auris_session::prelude::{ClipId, Ticks, loop_passes};

use crate::{
    editor::{BAR, ClipRow, MAX_BARS, STEP_TICKS},
    gpui::{
        Bounds, ContentMask, Context, Corners, Div, Hsla, Pixels, canvas, div, fill, point,
        prelude::*, px, relative, rgb, size,
    },
};

use super::{
    PianoRoll,
    arrangement_paint::{clip_notes, clip_title_strip, region_tint},
    button,
    controls::history_controls,
    pointer_input::{Pointer, pointer_input},
};

const PAGE_BARS: i64 = 4;
const BEAT: Ticks = Ticks::QUARTER;
const TITLE_HEIGHT: Pixels = px(17.);

#[derive(Default)]
pub(super) struct ArrangementState {
    page: i64,
    overview: bool,
    clip_drag: Option<ClipDrag>,
    loop_drag: Option<(Ticks, Ticks)>,
}

#[derive(Clone, Copy)]
struct ClipDrag {
    id: ClipId,
    start: Ticks,
    length: Ticks,
    at: Pixels,
    target: Ticks,
}

#[derive(Clone, Copy)]
struct Range {
    start: Ticks,
    bars: i64,
}

impl Range {
    fn end(self) -> Ticks {
        self.start + BAR * self.bars
    }

    fn fraction(self, tick: Ticks) -> f32 {
        (tick - self.start).raw() as f32 / (self.end() - self.start).raw() as f32
    }

    fn x(self, area: Bounds<Pixels>, tick: Ticks) -> Pixels {
        area.origin.x + area.size.width * self.fraction(tick)
    }

    fn tick(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        let at = ((x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
        self.start + Ticks((at * (self.end() - self.start).raw() as f32).round() as i64)
    }

    fn beat(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        let tick = self.tick(area, x).min(self.end() - Ticks(1));
        Ticks(tick.raw() / BEAT.raw() * BEAT.raw())
    }

    fn drag_target(self, area: Bounds<Pixels>, drag: ClipDrag, x: Pixels) -> Ticks {
        let delta = self.tick(area, x) - self.tick(area, drag.at);
        let beats = (delta.raw() as f32 / BEAT.raw() as f32).round() as i64;
        (drag.start + BEAT * beats).clamp(Ticks::ZERO, (BAR * MAX_BARS - drag.length).max_zero())
    }
}

fn loop_span(a: Ticks, b: Ticks, end: Ticks) -> (Ticks, Ticks) {
    (a.min(b), (a.max(b) + BEAT).min(end))
}

impl PianoRoll {
    pub(super) fn render_arrangement(&self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let state = &self.arrangement;
        let range = if state.overview {
            Range {
                start: Ticks::ZERO,
                bars: MAX_BARS,
            }
        } else {
            Range {
                start: BAR * (state.page * PAGE_BARS),
                bars: PAGE_BARS,
            }
        };
        let timeline_end = editor.timeline_end();
        let region = state
            .loop_drag
            .map(|(a, b)| loop_span(a, b, timeline_end))
            .or(editor.loop_region());
        let key_width = px(76.);
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button(
                    "arrangement-zoom",
                    if state.overview { "4 bars" } else { "Overview" },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.overview = !view.arrangement.overview;
                    cx.notify();
                })),
            )
            .child(history_controls(cx))
            .children((!state.overview && state.page > 0).then(|| {
                button("arrangement-prev", "Prev").on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.page -= 1;
                    cx.notify();
                }))
            }))
            .children((!state.overview && range.end() < BAR * MAX_BARS).then(|| {
                button("arrangement-next", "Next").on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.page += 1;
                    cx.notify();
                }))
            }));

        let ruler = div()
            .id("arrangement-ruler")
            .relative()
            .flex_1()
            .h(px(30.))
            .bg(rgb(0x292e39))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        paint_timeline(window, area, range, region, 0.6);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(
                (0..range.bars)
                    .filter(|bar| range.bars <= PAGE_BARS || bar % 4 == 0)
                    .map(|bar| {
                        let number = range.start.raw() / BAR.raw() + bar + 1;
                        div()
                            .absolute()
                            .left(relative(bar as f32 / range.bars as f32))
                            .pl(px(3.))
                            .pt(px(5.))
                            .text_size(px(12.))
                            .child(number.to_string())
                    }),
            );
        let ruler = pointer_input(ruler, cx, move |view, area, phase, position, cx| {
            let beat = range.beat(area, position.x);
            let state = &mut view.arrangement;
            match phase {
                Pointer::Start if beat < timeline_end => state.loop_drag = Some((beat, beat)),
                Pointer::Move => {
                    let Some((_, end)) = &mut state.loop_drag else {
                        return;
                    };
                    *end = beat;
                }
                Pointer::End => {
                    let Some((start, _)) = state.loop_drag.take() else {
                        return;
                    };
                    let (start, end) = loop_span(start, beat, timeline_end);
                    view.edit(|editor| editor.set_roll_loop(start, end), cx);
                }
                Pointer::Cancel => state.loop_drag = None,
                _ => return,
            }
            cx.notify();
        });
        let playhead = self.playhead.map(|step| Ticks(step * STEP_TICKS));

        let content = div()
            .id("arrangement-view")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .overflow_y_scroll()
            .child(controls)
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .w(key_width)
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .pt(px(5.))
                            .child("Loop"),
                    )
                    .child(ruler),
            )
            .children(editor.clip_rows().enumerate().map(|(index, row)| {
                let label = div()
                    .w(key_width)
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .bg(rgb(if row.track.selected {
                        0x26635f
                    } else {
                        0x292e39
                    }))
                    .px(px(4.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .min_w_0()
                            .truncate()
                            .child(row.track.name.to_owned()),
                    );
                div()
                    .flex()
                    .h(px(42.))
                    .flex_shrink_0()
                    .child(label)
                    .child(self.arrangement_lane(index, row, range, region, playhead, cx))
            }));
        div().flex().flex_col().min_h_0().flex_1().child(content)
    }

    #[allow(clippy::too_many_arguments)]
    fn arrangement_lane(
        &self,
        index: usize,
        row: ClipRow<'_>,
        range: Range,
        region: Option<(Ticks, Ticks)>,
        playhead: Option<Ticks>,
        cx: &Context<Self>,
    ) -> crate::gpui::Stateful<Div> {
        let ClipRow {
            id,
            start,
            length,
            content_length,
            muted,
            ..
        } = row;
        let notes = row.notes.to_vec();
        let shown = self
            .arrangement
            .clip_drag
            .filter(|drag| drag.id == id)
            .map_or(start, |drag| drag.target);
        let end = shown + length;
        let left = range.fraction(shown).clamp(0., 1.);
        let right = range.fraction(end).clamp(0., 1.);
        let color: Hsla = rgb(row.track.color & 0xffffff).into();
        let title_color = if row.track.selected {
            rgb(0xafd9d4).into()
        } else {
            color
        };
        let title = row.name.to_owned();
        let lane = div()
            .id(("arrangement-lane", index))
            .relative()
            .flex_1()
            .h_full()
            .bg(rgb(0x232936))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        paint_timeline(window, area, range, region, 0.18);
                        if let Some(tick) = playhead
                            && tick >= range.start
                            && tick < range.end()
                        {
                            region_tint(
                                window,
                                area,
                                range.x(area, tick),
                                range.x(area, tick) + px(1.),
                                rgb(0xffbe63).into(),
                            );
                        }
                        if left < right {
                            let full = Bounds {
                                origin: point(range.x(area, shown), area.origin.y + px(2.)),
                                size: size(
                                    range.x(area, end) - range.x(area, shown),
                                    area.size.height - px(4.),
                                ),
                            };
                            let radius = px(4.).min(full.size.width / 2.);
                            window.paint_quad(
                                fill(
                                    full,
                                    Hsla {
                                        a: if muted { 0.08 } else { 0.30 },
                                        ..color
                                    },
                                )
                                .corner_radii(Corners::all(radius)),
                            );
                            clip_title_strip(window, full, radius, TITLE_HEIGHT, title_color);
                            for (index, (offset, span)) in
                                loop_passes(content_length, length).enumerate()
                            {
                                let x = range.x(area, shown + offset);
                                let visible = Bounds {
                                    origin: point(x, full.origin.y + TITLE_HEIGHT),
                                    size: size(
                                        range.x(area, shown + offset + span) - x,
                                        full.size.height - TITLE_HEIGHT,
                                    ),
                                };
                                let content = Bounds {
                                    origin: visible.origin,
                                    size: size(
                                        range.x(area, shown + offset + content_length) - x,
                                        visible.size.height,
                                    ),
                                };
                                let mut ink: Hsla = rgb(0xe0e8f5).into();
                                ink.a = if index == 0 { 0.9 } else { 0.43 };
                                window.with_content_mask(
                                    Some(ContentMask { bounds: visible }),
                                    |window| {
                                        clip_notes(window, content, &notes, content_length, ink);
                                    },
                                );
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children((left < right).then(|| {
                div()
                    .absolute()
                    .left(relative(left))
                    .w(relative(right - left))
                    .top(px(2.))
                    .px(px(4.))
                    .text_size(px(11.))
                    .text_color(rgb(0x151a23))
                    .truncate()
                    .child(title)
            }));
        pointer_input(lane, cx, move |view, area, phase, position, cx| {
            let state = &mut view.arrangement;
            match phase {
                Pointer::Start => {
                    let at = range.tick(area, position.x);
                    if at < start || at >= start + length {
                        return;
                    }
                    state.clip_drag = Some(ClipDrag {
                        id,
                        start,
                        length,
                        at: position.x,
                        target: start,
                    });
                    view.edit(|editor| editor.select(index as i32), cx);
                }
                Pointer::Move => {
                    let Some(drag) = state.clip_drag.as_mut().filter(|drag| drag.id == id) else {
                        return;
                    };
                    drag.target = range.drag_target(area, *drag, position.x);
                }
                Pointer::End => {
                    let Some(drag) = state.clip_drag.filter(|drag| drag.id == id) else {
                        return;
                    };
                    state.clip_drag = None;
                    let target = range.drag_target(area, drag, position.x);
                    view.edit(|editor| editor.move_clip(id, start, target), cx);
                }
                Pointer::Cancel => {
                    if state.clip_drag.is_some_and(|drag| drag.id == id) {
                        state.clip_drag = None;
                    }
                }
            }
            cx.notify();
        })
    }
}

fn paint_timeline(
    window: &mut crate::gpui::Window,
    area: Bounds<Pixels>,
    range: Range,
    region: Option<(Ticks, Ticks)>,
    alpha: f32,
) {
    if let Some((start, end)) = region {
        let mut tint: Hsla = rgb(0x52c9bc).into();
        tint.a = alpha;
        region_tint(window, area, range.x(area, start), range.x(area, end), tint);
    }
    for bar in 0..range.bars {
        let x = range.x(area, range.start + BAR * bar);
        region_tint(window, area, x, x + px(1.), rgb(0x566278).into());
    }
}
