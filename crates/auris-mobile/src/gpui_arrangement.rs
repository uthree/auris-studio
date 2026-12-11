use std::rc::Rc;

use auris_session::prelude::{ClipId, SignatureMap, Ticks, TrackId, loop_passes};

use crate::{
    editor::ClipRow,
    gpui::{
        Bounds, ContentMask, Context, Corners, Div, Hsla, Pixels, Point, canvas, div, fill, point,
        prelude::*, px, relative, rgb, size,
    },
};

use super::{
    Panel, PianoRoll,
    arrangement_paint::{clip_notes, clip_title_strip, clip_waveform, region_tint},
    automation::AutomationEditor,
    automation_geometry, button,
    controls::history_controls,
    harmony::harmony_lanes,
    pointer_input::{Pointer, pointer_input},
    transport::RulerGesture,
};

const PAGE_BARS: u32 = 4;
const MIN_OVERVIEW_BARS: u32 = 32;
const TITLE_HEIGHT: Pixels = px(17.);
const LANE_HEIGHT: Pixels = px(42.);
const LANE_GAP: Pixels = px(6.);

#[derive(Default)]
pub(super) struct ArrangementState {
    page: u32,
    overview: bool,
    draw_mode: bool,
    write_mode: bool,
    write_press: Option<(TrackId, Point<Pixels>)>,
    draft: Option<ClipDraft>,
    clip_drag: Option<ClipDrag>,
    ruler_gesture: RulerGesture,
    show_harmony: bool,
    pub(super) automation: AutomationEditor,
}

impl ArrangementState {
    #[cfg(target_os = "android")]
    pub(super) fn reveal_bar(&mut self, bar: u32) {
        self.overview = false;
        self.page = bar.saturating_sub(1) / PAGE_BARS;
    }

    pub(super) fn first_bar(&self) -> u32 {
        if self.overview {
            1
        } else {
            self.page * PAGE_BARS + 1
        }
    }
}

#[derive(Clone, Copy)]
struct ClipDrag {
    id: ClipId,
    source: TrackId,
    destination: TrackId,
    start: Ticks,
    at: Pixels,
    target: Ticks,
}

#[derive(Clone, Copy)]
struct ClipDraft {
    track: TrackId,
    anchor: Ticks,
    edge: Ticks,
    at: Pixels,
}

impl ClipDraft {
    fn span(self, signatures: &SignatureMap) -> (Ticks, Ticks) {
        let start = self.anchor.min(self.edge);
        let end = if self.anchor == self.edge {
            start + signatures.signature_at(start).ticks_per_bar()
        } else {
            self.anchor.max(self.edge)
        };
        (start, end)
    }

    fn move_edge(
        &mut self,
        range: Range,
        area: Bounds<Pixels>,
        x: Pixels,
        signatures: &SignatureMap,
    ) {
        self.edge = if (x - self.at).abs() < px(3.) {
            self.anchor
        } else {
            range.snapped_tick(area, x, signatures)
        };
    }
}

#[derive(Clone, Copy)]
pub(super) struct Range {
    start: Ticks,
    end: Ticks,
}

impl Range {
    fn fraction(self, tick: Ticks) -> f32 {
        (tick - self.start).raw() as f32 / (self.end - self.start).raw() as f32
    }

    pub(super) fn x(self, area: Bounds<Pixels>, tick: Ticks) -> Pixels {
        area.origin.x + area.size.width * self.fraction(tick)
    }

    pub(super) fn tick(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        let at = ((x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
        self.start + Ticks((at * (self.end - self.start).raw() as f32).round() as i64)
    }

    fn beat(self, area: Bounds<Pixels>, x: Pixels, signatures: &SignatureMap) -> Ticks {
        let tick = self.tick(area, x).min(self.end - Ticks(1));
        beat_floor(tick, signatures)
    }

    fn snapped_tick(self, area: Bounds<Pixels>, x: Pixels, signatures: &SignatureMap) -> Ticks {
        snap_beat(self.tick(area, x), signatures)
    }

    fn drag_target(
        self,
        area: Bounds<Pixels>,
        drag: ClipDrag,
        x: Pixels,
        signatures: &SignatureMap,
    ) -> Ticks {
        let delta = self.tick(area, x) - self.tick(area, drag.at);
        if drag.start + delta <= Ticks::ZERO {
            return Ticks::ZERO;
        }
        let origin = beat_floor(drag.start, signatures);
        let offset = drag.start - origin;
        let target = snap_beat((origin + delta).max_zero(), signatures) + offset;
        target.min(self.end.max(drag.start))
    }
}

fn beat_floor(tick: Ticks, signatures: &SignatureMap) -> Ticks {
    let start = signatures.bar_floor(tick);
    start + (tick - start).snap_floor(signatures.signature_at(start).ticks_per_beat())
}

fn snap_beat(tick: Ticks, signatures: &SignatureMap) -> Ticks {
    let start = signatures.bar_floor(tick);
    start + (tick - start).snap_nearest(signatures.signature_at(start).ticks_per_beat())
}

#[derive(Clone, Copy)]
enum TrackLane {
    Clips(TrackId),
    Automation(TrackId),
}

fn track_lane_bounds(
    rows: &[TrackLane],
    area: Bounds<Pixels>,
) -> impl Iterator<Item = (TrackLane, Bounds<Pixels>)> + '_ {
    rows.iter().copied().scan(area.origin.y, move |top, lane| {
        let height = match lane {
            TrackLane::Clips(_) => LANE_HEIGHT,
            TrackLane::Automation(_) => automation_geometry::ROW_HEIGHT,
        };
        let bounds = Bounds {
            origin: point(area.origin.x, *top),
            size: size(area.size.width, height),
        };
        *top += height + LANE_GAP;
        Some((lane, bounds))
    })
}

impl PianoRoll {
    pub(super) fn render_arrangement(&mut self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &mut self.editor else {
            return div();
        };
        let state = &self.arrangement;
        let plots = state.automation.plots(editor);
        let editor = self.editor.as_ref().expect("open editor");
        let signatures = editor.signatures();
        let timeline_end = editor.timeline_end();
        let harmony = editor.harmony();
        let first = state.first_bar();
        let count = if state.overview {
            let last_key = harmony
                .keys
                .points()
                .last()
                .map_or(Ticks::ZERO, |point| point.tick);
            let last_chord = harmony.chords.end();
            signatures
                .bar_of((timeline_end - Ticks(1)).max(last_key).max(last_chord))
                .max(MIN_OVERVIEW_BARS)
        } else {
            PAGE_BARS
        };
        let range = Range {
            start: signatures.bar_start(first),
            end: signatures.bar_start(first.saturating_add(count)),
        };
        let stride = if state.overview {
            count.div_ceil(32).next_power_of_two()
        } else {
            1
        };
        let lines: Rc<[(u32, Ticks)]> = (first..first.saturating_add(count))
            .step_by(stride as usize)
            .map(|bar| (bar, signatures.bar_start(bar)))
            .collect::<Vec<_>>()
            .into();
        let region = state
            .ruler_gesture
            .preview(timeline_end, signatures)
            .or_else(|| editor.loop_region().filter(|_| editor.cycle_enabled()));
        let playhead = self.playhead;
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
            .child(
                button("timing", "Timing")
                    .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Timing, cx))),
            )
            .children((!state.overview && state.page > 0).then(|| {
                button("arrangement-prev", "Prev").on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.page -= 1;
                    cx.notify();
                }))
            }))
            .children(
                (!state.overview && state.page < u32::MAX / PAGE_BARS - 1).then(|| {
                    button("arrangement-next", "Next").on_click(cx.listener(|view, _, _, cx| {
                        view.arrangement.page += 1;
                        cx.notify();
                    }))
                }),
            )
            .child(
                super::part::edit_part_button(Some(editor), Panel::Arrangement, cx).unwrap_or_else(
                    || {
                        button("edit-part", "Part")
                            .bg(rgb(0x262e3d))
                            .text_color(rgb(0x788190))
                    },
                ),
            );

        #[cfg(target_os = "android")]
        let controls = controls.child(button("import-audio", "Import Audio").on_click(
            cx.listener(|view, _, _, cx| view.import_media(super::media::ImportMedia::Audio, cx)),
        ));

        let ruler_lines = lines.clone();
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
                        paint_timeline(window, area, range, &ruler_lines, region, 0.6);
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            region_tint(window, area, x, x + px(2.), rgb(0xffbe63).into());
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(
                lines
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| !state.overview || index % 4 == 0)
                    .map(|(_, (number, tick))| {
                        div()
                            .absolute()
                            .left(relative(range.fraction(*tick)))
                            .pl(px(3.))
                            .pt(px(5.))
                            .text_size(px(12.))
                            .child(number.to_string())
                    }),
            );
        let ruler_signatures = signatures.clone();
        let ruler = pointer_input(ruler, cx, move |view, area, phase, position, cx| {
            let tick = range.tick(area, position.x).min(range.end - Ticks(1));
            if let Some(action) = view.arrangement.ruler_gesture.update(
                phase,
                position.x,
                tick,
                timeline_end,
                &ruler_signatures,
            ) {
                view.apply_ruler_action(action, cx);
            }
        });
        let tracks: Vec<_> = editor.track_rows().collect();
        let lane_rows: Vec<_> = tracks
            .iter()
            .flat_map(|track| {
                let id = track.id;
                std::iter::once(TrackLane::Clips(id))
                    .chain(plots.contains_key(&id).then_some(TrackLane::Automation(id)))
            })
            .collect();
        let labels = div()
            .w(key_width)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(LANE_GAP)
            .children(tracks.iter().enumerate().map(|(index, track)| {
                let label = div()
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
                    }));
                div()
                    .flex()
                    .flex_col()
                    .gap(LANE_GAP)
                    .child(label)
                    .children(plots.get(&track.id).map(|plot| plot.label(cx)))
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
                let clips = Self::arrangement_lane(
                    track.color,
                    existing.chain(moved),
                    range,
                    lines.clone(),
                    region,
                    playhead,
                    state
                        .draft
                        .filter(|draft| draft.track == track.id)
                        .map(|draft| draft.span(signatures)),
                );
                div().flex().flex_col().gap(LANE_GAP).child(clips).children(
                    plots.get(&track.id).map(|plot| {
                        plot.lane_view(range, track.color, lines.clone(), region, playhead)
                    }),
                )
            }));
        let automation_action = self.automation_action(editor.track(), cx);
        let automation_actions = self.automation_lane_actions(&plots, cx);
        let lane_signatures = signatures.clone();
        let lanes = pointer_input(lanes, cx, move |view, area, phase, position, cx| {
            let hovered = track_lane_bounds(&lane_rows, area).find(|(_, row)| {
                position.y >= row.origin.y && position.y < row.origin.y + row.size.height
            });
            if let Some(target) = view.arrangement.automation.dragging() {
                if let Some((plot, row)) =
                    track_lane_bounds(&lane_rows, area).find_map(|(lane, bounds)| match lane {
                        TrackLane::Automation(track) => plots
                            .get(&track)
                            .filter(|plot| plot.target == target)
                            .map(|plot| (plot, bounds)),
                        TrackLane::Clips(_) => None,
                    })
                {
                    view.automation_pointer(plot, range, row, phase, position, cx);
                } else {
                    view.arrangement.automation.cancel_drag();
                }
                return;
            }
            if let (Pointer::Start, Some((TrackLane::Automation(track), row))) = (phase, hovered)
                && let Some(plot) = plots.get(&track)
            {
                view.automation_pointer(plot, range, row, phase, position, cx);
                return;
            }
            let track = hovered.and_then(|(lane, _)| match lane {
                TrackLane::Clips(track) => Some(track),
                TrackLane::Automation(_) => None,
            });
            let state = &mut view.arrangement;
            if state.write_mode {
                match phase {
                    Pointer::Start => state.write_press = track.map(|track| (track, position)),
                    Pointer::End => {
                        if let Some((pressed, origin)) = state.write_press.take()
                            && track == Some(pressed)
                            && (position.x - origin.x).abs() < px(8.)
                            && (position.y - origin.y).abs() < px(8.)
                        {
                            let at = range.tick(area, position.x).min(range.end - Ticks(1));
                            let can_write = view
                                .editor
                                .as_ref()
                                .is_ok_and(|editor| editor.accepts_generated_part(pressed));
                            let occupied = view.editor.as_ref().is_ok_and(|editor| {
                                editor
                                    .clip_rows(pressed)
                                    .any(|clip| clip.start <= at && at < clip.start + clip.length)
                            });
                            if !can_write {
                                view.message = Some("Choose an instrument track".into());
                                cx.notify();
                            } else if occupied {
                                view.message = Some("Tap an empty part of a track".into());
                                cx.notify();
                            } else {
                                state.write_mode = false;
                                view.show_new_part(pressed, at, cx);
                            }
                        }
                    }
                    Pointer::Cancel => state.write_press = None,
                    Pointer::Move => {}
                }
                return;
            }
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
                        .map(|clip| (clip.id, clip.start, clip.selected));
                    if let Some((id, start, selected)) = hit {
                        state.clip_drag = Some(ClipDrag {
                            id,
                            source: track,
                            destination: track,
                            start,
                            at: position.x,
                            target: start,
                        });
                        if !selected {
                            view.grid.bar = 0;
                        }
                        view.edit(|editor| editor.select_clip(id), cx);
                    } else if state.draw_mode && editor.accepts_notes(track) {
                        let anchor = range.beat(area, position.x, &lane_signatures);
                        state.draft = Some(ClipDraft {
                            track,
                            anchor,
                            edge: anchor,
                            at: position.x,
                        });
                    }
                }
                Pointer::Move => {
                    if let Some(draft) = &mut state.draft {
                        draft.move_edge(range, area, position.x, &lane_signatures);
                    } else if let Some(drag) = &mut state.clip_drag {
                        drag.target = range.drag_target(area, *drag, position.x, &lane_signatures);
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
                        draft.move_edge(range, area, position.x, &lane_signatures);
                        let (start, end) = draft.span(&lane_signatures);
                        view.edit(|editor| editor.add_clip(draft.track, start, end), cx);
                        if view.message.is_none() {
                            view.arrangement.draw_mode = false;
                            view.grid.bar = 0;
                        }
                    } else if let (Some(drag), Some(track)) = (state.clip_drag.take(), track) {
                        let target = range.drag_target(area, drag, position.x, &lane_signatures);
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
            .flex_1()
            .bg(rgb(if state.draw_mode { 0x26635f } else { 0x354760 }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.arrangement.draw_mode = !view.arrangement.draw_mode;
                view.arrangement.write_mode = false;
                view.arrangement.write_press = None;
                view.message = None;
                cx.notify();
            }));
        let write = button("write-part", "Write Part")
            .bg(rgb(if state.write_mode { 0x26635f } else { 0x354760 }))
            .on_click(cx.listener(|view, _, _, cx| {
                let state = &mut view.arrangement;
                state.write_mode = !state.write_mode;
                state.draw_mode = false;
                state.write_press = None;
                view.message = state
                    .write_mode
                    .then(|| "Tap an empty part of a track".into());
                cx.notify();
            }));
        #[cfg(target_os = "android")]
        let controls = controls.child(super::music_analysis::analysis_button(cx));
        let content = div()
            .id("arrangement-view")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(LANE_GAP)
            .overflow_y_scroll()
            .child(controls)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(LANE_GAP)
                    .child(draw)
                    .child(write)
                    .child(button("harmony-panel", "Harmony").on_click(cx.listener(
                        |view, _, _, cx| {
                            view.arrangement.show_harmony = true;
                            view.show_panel(Panel::Harmony, cx);
                        },
                    )))
                    .child(automation_action),
            )
            .children(automation_actions)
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
            .children(
                (state.show_harmony || !harmony.keys.is_constant() || !harmony.is_empty())
                    .then(|| harmony_lanes(editor, (range.start, range.end), key_width, cx)),
            )
            .child(div().flex().flex_shrink_0().child(labels).child(lanes));
        div().flex().flex_col().min_h_0().flex_1().child(content)
    }

    fn arrangement_lane<'a>(
        tint: u32,
        clips: impl Iterator<Item = ClipRow<'a>>,
        range: Range,
        lines: Rc<[(u32, Ticks)]>,
        region: Option<(Ticks, Ticks)>,
        playhead: Option<Ticks>,
        draft: Option<(Ticks, Ticks)>,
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
                        paint_timeline(window, area, range, &lines, region, 0.18);
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            region_tint(window, area, x, x + px(1.), rgb(0xffbe63).into());
                        }
                        if let Some((start, end)) = draft {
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
    let unavailable = clip
        .audio
        .as_ref()
        .is_some_and(|audio| audio.peaks.is_none());
    let preview = clip.audio.and_then(|audio| {
        audio
            .peaks
            .map(|peaks| (peaks.clone(), audio.offset_frames, audio.length_frames))
    });
    let title = if unavailable {
        format!("{} (Missing audio)", clip.name)
    } else {
        clip.name.to_owned()
    };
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
                                    if let Some((peaks, offset_frames, length_frames)) = &preview {
                                        clip_waveform(
                                            window,
                                            content,
                                            peaks,
                                            *offset_frames,
                                            *length_frames,
                                            ink,
                                        );
                                    } else {
                                        clip_notes(window, content, &notes, content_length, ink);
                                    }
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

pub(super) fn paint_timeline(
    window: &mut crate::gpui::Window,
    area: Bounds<Pixels>,
    range: Range,
    lines: &[(u32, Ticks)],
    region: Option<(Ticks, Ticks)>,
    alpha: f32,
) {
    if let Some((start, end)) = region {
        let mut tint: Hsla = rgb(0x52c9bc).into();
        tint.a = alpha;
        region_tint(window, area, range.x(area, start), range.x(area, end), tint);
    }
    for &(_, tick) in lines {
        let x = range.x(area, tick);
        region_tint(window, area, x, x + px(1.), rgb(0x566278).into());
    }
}
