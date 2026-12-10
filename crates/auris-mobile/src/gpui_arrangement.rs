use auris_session::prelude::{ClipId, Ticks, TrackId, loop_passes};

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
const LANE_HEIGHT: Pixels = px(42.);
const LANE_GAP: Pixels = px(6.);

#[derive(Default)]
pub(super) struct ArrangementState {
    page: i64,
    overview: bool,
    draw_mode: bool,
    draft: Option<ClipDraft>,
    clip_drag: Option<ClipDrag>,
    loop_drag: Option<(Ticks, Ticks)>,
}

#[derive(Clone, Copy)]
struct ClipDrag {
    id: ClipId,
    source: TrackId,
    destination: TrackId,
    start: Ticks,
    length: Ticks,
    at: Pixels,
    target: Ticks,
}

#[derive(Clone, Copy)]
struct ClipDraft {
    track: TrackId,
    anchor: Ticks,
    edge: Ticks,
}

impl ClipDraft {
    fn span(self) -> (Ticks, Ticks) {
        let start = self.anchor.min(self.edge);
        let end = if self.anchor == self.edge {
            start + BAR
        } else {
            self.anchor.max(self.edge)
        };
        (start, end.min(BAR * MAX_BARS))
    }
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

    fn snapped_tick(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        let tick = self.tick(area, x);
        Ticks((tick.raw() + BEAT.raw() / 2) / BEAT.raw() * BEAT.raw())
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
        let tracks: Vec<_> = editor.track_rows().collect();
        let lane_tracks: Vec<_> = tracks.iter().map(|track| track.id).collect();
        let labels = div()
            .w(key_width)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(LANE_GAP)
            .children(tracks.iter().enumerate().map(|(index, track)| {
                div()
                    .id(("arrangement-track", index))
                    .h(LANE_HEIGHT)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(4.))
                    .bg(rgb(if track.selected { 0x26635f } else { 0x292e39 }))
                    .child(
                        div()
                            .text_size(px(12.))
                            .min_w_0()
                            .truncate()
                            .child(track.name.to_owned()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(|editor| editor.select(index as i32), cx);
                    }))
            }));
        let lanes = div()
            .id("arrangement-lanes")
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .gap(LANE_GAP)
            .children(tracks.iter().map(|track| {
                let drag = state.clip_drag;
                let existing = editor
                    .clip_rows(track.id)
                    .filter(|clip| drag.is_none_or(|drag| drag.id != clip.id));
                let moved = drag
                    .filter(|drag| drag.destination == track.id)
                    .and_then(|drag| {
                        let mut clip = editor
                            .clip_rows(drag.source)
                            .find(|clip| clip.id == drag.id)?;
                        clip.start = drag.target;
                        Some(clip)
                    });
                self.arrangement_lane(
                    track.color,
                    existing.chain(moved),
                    range,
                    region,
                    playhead,
                    state.draft.filter(|draft| draft.track == track.id),
                )
            }));
        let lanes = pointer_input(lanes, cx, move |view, area, phase, position, cx| {
            let lane = ((position.y - area.origin.y) / (LANE_HEIGHT + LANE_GAP)).floor();
            let track = if lane >= 0. {
                lane_tracks.get(lane as usize).copied()
            } else {
                None
            };
            let state = &mut view.arrangement;
            match phase {
                Pointer::Start => {
                    let (Some(track), Ok(editor)) = (track, &view.editor) else {
                        return;
                    };
                    let tick = range.tick(area, position.x);
                    let hit = editor
                        .clip_rows(track)
                        .rev()
                        .find(|clip| tick >= clip.start && tick < clip.start + clip.length)
                        .map(|clip| (clip.id, clip.start, clip.length, clip.selected));
                    if let Some((id, start, length, selected)) = hit {
                        state.clip_drag = Some(ClipDrag {
                            id,
                            source: track,
                            destination: track,
                            start,
                            length,
                            at: position.x,
                            target: start,
                        });
                        if !selected {
                            view.grid.bar = 0;
                        }
                        view.edit(|editor| editor.select_clip(id), cx);
                    } else if state.draw_mode {
                        let anchor = range.beat(area, position.x);
                        state.draft = Some(ClipDraft {
                            track,
                            anchor,
                            edge: anchor,
                        });
                    }
                }
                Pointer::Move => {
                    if let Some(draft) = &mut state.draft {
                        draft.edge = range.snapped_tick(area, position.x);
                    } else if let Some(drag) = &mut state.clip_drag {
                        drag.target = range.drag_target(area, *drag, position.x);
                        if let (Some(track), Ok(editor)) = (track, &view.editor)
                            && editor.clip_fits_track(drag.id, track)
                        {
                            drag.destination = track;
                        }
                    } else {
                        return;
                    }
                }
                Pointer::End => {
                    if let Some(mut draft) = state.draft.take() {
                        draft.edge = range.snapped_tick(area, position.x);
                        let (start, end) = draft.span();
                        view.edit(|editor| editor.add_clip(draft.track, start, end), cx);
                        if view.message.is_none() {
                            view.arrangement.draw_mode = false;
                            view.grid.bar = 0;
                        }
                    } else if let (Some(drag), Some(track)) = (state.clip_drag.take(), track) {
                        let target = range.drag_target(area, drag, position.x);
                        view.edit(
                            |editor| editor.move_clip(drag.id, drag.start, track, target),
                            cx,
                        );
                    }
                }
                Pointer::Cancel => {
                    state.clip_drag = None;
                    state.draft = None;
                }
            }
            cx.notify();
        });
        let draw = button("draw-clip", "Draw Clip")
            .bg(rgb(if state.draw_mode { 0x26635f } else { 0x354760 }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.arrangement.draw_mode = !view.arrangement.draw_mode;
                cx.notify();
            }));
        let content = div()
            .id("arrangement-view")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(LANE_GAP)
            .overflow_y_scroll()
            .child(controls)
            .child(draw)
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
            .child(div().flex().flex_shrink_0().child(labels).child(lanes));
        div().flex().flex_col().min_h_0().flex_1().child(content)
    }

    fn arrangement_lane<'a>(
        &self,
        tint: u32,
        clips: impl Iterator<Item = ClipRow<'a>>,
        range: Range,
        region: Option<(Ticks, Ticks)>,
        playhead: Option<Ticks>,
        draft: Option<ClipDraft>,
    ) -> Div {
        let color: Hsla = rgb(tint & 0xffffff).into();
        div()
            .relative()
            .h(LANE_HEIGHT)
            .flex_shrink_0()
            .w_full()
            .bg(rgb(0x232936))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        paint_timeline(window, area, range, region, 0.18);
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            region_tint(window, area, x, x + px(1.), rgb(0xffbe63).into());
                        }
                        if let Some(draft) = draft {
                            let (start, end) = draft.span();
                            region_tint(
                                window,
                                area,
                                range.x(area, start),
                                range.x(area, end),
                                Hsla { a: 0.55, ..color },
                            );
                        }
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
            .children(clips.filter_map(|clip| clip_element(clip, range, color)))
    }
}

fn clip_element(clip: ClipRow<'_>, range: Range, color: Hsla) -> Option<Div> {
    let ClipRow {
        start,
        length,
        content_length,
        muted,
        selected,
        ..
    } = clip;
    let left = range.fraction(start).clamp(0., 1.);
    let right = range.fraction(start + length).clamp(0., 1.);
    if left >= right {
        return None;
    }
    let title_color = if selected {
        rgb(0xafd9d4).into()
    } else {
        color
    };
    let notes = clip.notes.to_vec();
    let title = clip.name.to_owned();
    let leading = range.fraction(start);
    let drawn_width = range.fraction(start + length) - leading;
    let visible_width = right - left;
    Some(
        div()
            .absolute()
            .left(relative(left))
            .w(relative(visible_width))
            .top(px(2.))
            .h(LANE_HEIGHT - px(4.))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        let scale = area.size.width / visible_width;
                        let full = Bounds {
                            origin: point(area.origin.x + scale * (leading - left), area.origin.y),
                            size: size(scale * drawn_width, area.size.height),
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
                        let unit = full.size.width / length.raw() as f32;
                        for (index, (offset, span)) in
                            loop_passes(content_length, length).enumerate()
                        {
                            let visible = Bounds {
                                origin: point(
                                    full.origin.x + unit * offset.raw() as f32,
                                    full.origin.y + TITLE_HEIGHT,
                                ),
                                size: size(
                                    unit * span.raw() as f32,
                                    full.size.height - TITLE_HEIGHT,
                                ),
                            };
                            let content = Bounds {
                                origin: visible.origin,
                                size: size(unit * content_length.raw() as f32, visible.size.height),
                            };
                            let mut ink: Hsla = rgb(0xe0e8f5).into();
                            ink.a = if index == 0 { 0.90 } else { 0.43 };
                            window.with_content_mask(
                                Some(ContentMask { bounds: visible }),
                                |window| {
                                    clip_notes(window, content, &notes, content_length, ink);
                                },
                            );
                        }
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
            .child(
                div()
                    .relative()
                    .px(px(4.))
                    .text_size(px(11.))
                    .text_color(rgb(0x151a23))
                    .truncate()
                    .child(title),
            ),
    )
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
