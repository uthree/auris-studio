#[path = "../../auris-gpui/src/ui/arrangement/header_state.rs"]
mod header_state;
use super::roll_grid::{grid_label_for, next_grid};
use crate::gpui;
use crate::gpui_roll::{palette, ui_language};
use auris_i18n::Key;
use std::rc::Rc;

use auris_session::prelude::{ClipId, SignatureMap, Ticks, TrackId, loop_passes};

use crate::{
    editor::{AudioClipEdit, ClipRow},
    gpui::{
        Bounds, ContentMask, Context, Corners, Div, Hsla, Pixels, Point, canvas, div, fill, point,
        prelude::*, px, relative, rgb, size,
    },
};

use super::{
    Panel, PianoRoll,
    arrangement_paint::{clip_fades, clip_notes, clip_title_strip, clip_waveform, region_tint},
    automation::AutomationEditor,
    automation_geometry, button,
    controls::history_controls,
    harmony::{HarmonyWindow, harmony_lanes},
    pointer_input::{Pointer, pointer_input, scrolling_input},
    transport::RulerGesture,
};

#[cfg(target_os = "android")]
use super::transport::RulerAction;
#[cfg(target_os = "android")]
use super::{
    spectrogram::{RenderedSpectrum, Spectrograms},
    spectrogram_ui::paint_texture,
};
#[cfg(any(target_os = "android", test))]
#[path = "../../auris-gpui/src/ui/caption_ui.rs"]
mod caption_ui;
#[cfg(target_os = "android")]
#[path = "gpui_structure.rs"]
mod structure;

const PAGE_BARS: u32 = 4;
const MIN_OVERVIEW_BARS: u32 = 32;
// Keep enough of even the compact lane below the title for the audio handles.
fn clip_title_font(rem: Pixels) -> Pixels {
    (rem * (11. / 16.)).clamp(px(11.), px(16.))
}
const LANE_HEIGHT: Pixels = px(42.);
#[cfg(target_os = "android")]
const SPECTRUM_LANE_HEIGHT: Pixels = px(76.);
const LANE_GAP: Pixels = px(6.);
const CLIP_INSET: Pixels = px(2.);
const AUDIO_HANDLE_MIN_WIDTH: Pixels = px(20.);
const AUDIO_HANDLE_REACH: Pixels = px(9.);
const FADE_HANDLE_BAND: Pixels = px(10.);
pub(super) const RECORD_COLOR: u32 = 0xa53345;

#[derive(Default)]
pub(super) struct ArrangementState {
    pub(super) track_list: bool,
    #[cfg(target_os = "android")]
    reorder: Option<Reorder>,
    viewport: super::track_viewport::Viewport,
    #[cfg(target_os = "android")]
    pinch: Option<super::track_viewport::Pinch>,
    center_requested: bool,
    rows: crate::gpui::ScrollHandle,
    // Split panes leave the view tree below the tablet breakpoint. Keep their
    // offsets separate from the full-width Tracks and Roll layouts.
    split_tracks: crate::gpui::ScrollHandle,
    pub(super) split_roll_tools: crate::gpui::ScrollHandle,
    swipe: Option<(Point<Pixels>, Pixels, Range)>,
    #[cfg(target_os = "android")]
    pub(super) input_picker: Option<TrackId>,
    pub(super) tuning_open: bool,
    pub(super) progression_at: Option<Ticks>,
    page: u32,
    overview: bool,
    more_controls: bool,
    clip_tools: bool,
    #[cfg(target_os = "android")]
    captions: Option<bool>,
    #[cfg(target_os = "android")]
    caption_at: Option<Ticks>,
    #[cfg(target_os = "android")]
    caption_drag: Option<CaptionDrag>,
    #[cfg(target_os = "android")]
    caption_tap: Option<CaptionTap>,
    #[cfg(target_os = "android")]
    pub(super) audio_clip_back: Option<Panel>,
    #[cfg(target_os = "android")]
    comments: bool,
    draw_mode: bool,
    write_mode: bool,
    write_press: Option<(TrackId, Point<Pixels>)>,
    draft: Option<ClipDraft>,
    clip_drag: Option<ClipDrag>,
    audio_drag: Option<AudioDrag>,
    ruler_gesture: RulerGesture,
    #[cfg(target_os = "android")]
    punch_gesture: RulerGesture,
    show_harmony: bool,
    hide_track_harmony: bool,
    pub(super) listen_chords: bool,
    pub(super) chord_sweep: bool,
    pub(super) chord_press: Option<super::ruler_labels::ChordPress>,
    pub(super) automation: AutomationEditor,
    #[cfg(target_os = "android")]
    structure: structure::StructureLane,
}

impl ArrangementState {
    #[cfg(target_os = "android")]
    pub(super) fn close_pin_tools(&mut self) {
        self.more_controls = false;
        self.comments = false;
        self.draw_mode = false;
        self.write_mode = false;
    }

    #[cfg(target_os = "android")]
    pub(super) fn busy(&self) -> bool {
        #[cfg(target_os = "android")]
        if self.reorder.is_some() {
            return true;
        }
        self.clip_drag.is_some() || self.audio_drag.is_some()
    }

    #[cfg(target_os = "android")]
    pub(super) fn cancel_structure_interaction(&mut self) {
        self.structure.cancel_interaction();
    }

    pub(super) fn reveal_bar(&mut self, bar: u32) {
        self.overview = false;
        self.viewport.page();
        self.swipe = None;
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
    group_revision: Option<u64>,
    id: ClipId,
    source: TrackId,
    destination: TrackId,
    start: Ticks,
    at: Pixels,
    target: Ticks,
}

#[derive(Clone, Copy)]
struct AudioDrag {
    id: ClipId,
    track: TrackId,
    handle: AudioHandle,
    pointer_start: Pixels,
    target: Ticks,
}

#[derive(Clone, Copy)]
enum AudioHandle {
    TrimStart(Ticks),
    TrimEnd(Ticks),
    FadeIn(Ticks),
    FadeOut(Ticks),
}

impl AudioHandle {
    fn at(self) -> Ticks {
        match self {
            Self::TrimStart(at) | Self::TrimEnd(at) | Self::FadeIn(at) | Self::FadeOut(at) => at,
        }
    }

    fn edit(self, at: Ticks) -> AudioClipEdit {
        match self {
            Self::TrimStart(_) => AudioClipEdit::TrimStart(at),
            Self::TrimEnd(_) => AudioClipEdit::TrimEnd(at),
            Self::FadeIn(_) => AudioClipEdit::FadeIn(at),
            Self::FadeOut(_) => AudioClipEdit::FadeOut(at),
        }
    }
}

impl AudioDrag {
    fn target(self, range: Range, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        if (x - self.pointer_start).abs() < px(3.) {
            return self.handle.at();
        }
        let delta = range.tick(area, x) - range.tick(area, self.pointer_start);
        let at = (self.handle.at() + delta).max_zero();
        match self.handle {
            AudioHandle::TrimStart(_) | AudioHandle::TrimEnd(_) => at.snap_nearest(range.grid),
            AudioHandle::FadeIn(_) | AudioHandle::FadeOut(_) => at,
        }
    }
}

fn audio_handle_at(
    clip: &ClipRow<'_>,
    range: Range,
    row: Bounds<Pixels>,
    position: Point<Pixels>,
) -> Option<AudioHandle> {
    let audio = clip.audio.as_ref().filter(|_| clip.selected)?;
    let start = clip.start;
    let end = start + clip.content_length;
    let sounding_end = start + clip.length;
    if range.x(row, end) - range.x(row, start) <= AUDIO_HANDLE_MIN_WIDTH {
        return None;
    }

    let y = position.y - row.origin.y - CLIP_INSET - range.title_height();
    if y < px(0.) {
        return None;
    }
    let handles = if y <= FADE_HANDLE_BAND {
        let fade_ticks = |frames| {
            Ticks(
                (clip.content_length.raw() as f64 * frames as f64
                    / audio.length_frames.max(1) as f64)
                    .round() as i64,
            )
        };
        [
            AudioHandle::FadeIn(start + fade_ticks(audio.fades.0)),
            AudioHandle::FadeOut(sounding_end - fade_ticks(audio.fades.1)),
        ]
    } else {
        [AudioHandle::TrimStart(start), AudioHandle::TrimEnd(end)]
    };

    handles
        .into_iter()
        .filter(|handle| (range.start..=range.end).contains(&handle.at()))
        .map(|handle| (handle, (position.x - range.x(row, handle.at())).abs()))
        .filter(|(_, distance)| *distance <= AUDIO_HANDLE_REACH)
        .min_by(|(_, a), (_, b)| f32::from(*a).total_cmp(&f32::from(*b)))
        .map(|(handle, _)| handle)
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

    fn move_edge(&mut self, range: Range, area: Bounds<Pixels>, x: Pixels) {
        self.edge = if (x - self.at).abs() < px(3.) {
            self.anchor
        } else {
            range.snapped_tick(area, x)
        };
    }
}

#[cfg(target_os = "android")]
struct CaptionDrag {
    pressed: Ticks,
    origin: Point<Pixels>,
    revision: u64,
    range: Range,
    moved: bool,
    preview: Option<(Ticks, Ticks)>,
}

#[cfg(any(target_os = "android", test))]
struct CaptionTap {
    start: Ticks,
    position: Point<Pixels>,
    revision: u64,
    range: Range,
    time: std::time::Instant,
}

#[cfg(any(target_os = "android", test))]
impl CaptionTap {
    fn follows(&self, first: &Self) -> bool {
        self.start == first.start
            && self.range == first.range
            && self.revision == first.revision
            && self.time.duration_since(first.time) <= super::note_grid::LYRIC_TAP_INTERVAL
            && (self.position.x - first.position.x).abs() <= px(20.)
            && (self.position.y - first.position.y).abs() <= px(20.)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Range {
    start: Ticks,
    end: Ticks,
    grid: Ticks,
    title_font: Pixels,
}

impl Range {
    // Keep song labels inside the shortest ruler (24 px), even with large system text.
    fn song_font(self) -> Pixels {
        (self.title_font + px(1.)).min(px(16.))
    }

    // The canvas and the gesture hit test must agree on the top of the waveform.
    fn title_height(self) -> Pixels {
        self.title_font + px(6.)
    }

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

    fn snapped_tick(self, area: Bounds<Pixels>, x: Pixels) -> Ticks {
        self.tick(area, x).snap_nearest(self.grid)
    }

    fn drag_target(self, area: Bounds<Pixels>, drag: ClipDrag, x: Pixels) -> Ticks {
        // A tap only selects. A drag aligns the grabbed clip's start as on desktop.
        if (x - drag.at).abs() < px(3.) {
            return drag.start;
        }
        let delta = self.tick(area, x) - self.tick(area, drag.at);
        (drag.start + delta)
            .snap_nearest(self.grid)
            .max_zero()
            .min(self.end.max(drag.start))
    }
}

#[derive(Clone, Copy)]
enum TrackLane {
    Clips(TrackId, Pixels),
    Automation(TrackId),
}

#[cfg(target_os = "android")]
struct Reorder {
    id: TrackId,
    origin: Point<Pixels>,
    y: Pixels,
    last_frame: std::time::Instant,
    revision: u64,
    document: std::path::PathBuf,
    target: Option<usize>,
}

#[cfg(target_os = "android")]
struct HeaderLayout {
    grips: std::cell::RefCell<Vec<(TrackId, Bounds<Pixels>)>>,
    blocks: Vec<(TrackId, Pixels, Pixels)>,
}

#[cfg(target_os = "android")]
impl HeaderLayout {
    fn grip(self: &Rc<Self>, id: TrackId) -> gpui::AnyElement {
        let layout = self.clone();
        canvas(
            move |area, window, _| {
                let visible = area.intersect(&window.content_mask().bounds);
                layout.grips.borrow_mut().push((id, visible));
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .into_any_element()
    }

    // Keep capture on the column: the originating title can scroll entirely out of view.
    fn input(
        self: Rc<Self>,
        active: Option<(TrackId, Point<Pixels>)>,
        cx: &Context<PianoRoll>,
    ) -> gpui::AnyElement {
        use gpui::{DispatchPhase, TouchDragEvent, TouchPhase};
        let layout = self.clone();
        let dispatch = cx.listener(
            move |view, (id, event, top): &(TrackId, TouchDragEvent, Pixels), _, cx| {
                let Ok(editor) = &view.editor else { return };
                let state = &mut view.arrangement;
                match event.phase {
                    TouchPhase::Started => {
                        state.reorder = Some(Reorder {
                            id: *id,
                            origin: event.start_position,
                            y: event.position.y,
                            last_frame: std::time::Instant::now(),
                            revision: editor.session().revision(),
                            document: editor.document().to_owned(),
                            target: None,
                        });
                    }
                    TouchPhase::Cancelled => state.reorder = None,
                    TouchPhase::Moved | TouchPhase::Ended => {
                        let Some(mut drag) = state.reorder.take() else {
                            return;
                        };
                        if drag.origin == event.start_position
                            && editor.session().revision() == drag.revision
                            && editor.document() == drag.document
                        {
                            drag.y = event.position.y;
                            drag.target = automation_geometry::reorder_target(
                                &layout.blocks,
                                drag.id,
                                drag.y - *top,
                            );
                            if event.phase == TouchPhase::Moved {
                                state.reorder = Some(drag);
                            } else if let Some(to) = drag.target {
                                view.edit(|editor| editor.move_track(drag.id, to), cx);
                            }
                        }
                    }
                }
                cx.notify();
            },
        );
        let layout = self.clone();
        let scroll = cx.listener(move |view, top: &Pixels, _, cx| {
            let state = &mut view.arrangement;
            let Some(drag) = &mut state.reorder else {
                return;
            };
            if view.panel != Panel::Tracks
                || !view.editor.as_ref().is_ok_and(|editor| {
                    editor.session().revision() == drag.revision
                        && editor.document() == drag.document
                })
            {
                state.reorder = None;
                cx.notify();
                return;
            }
            let now = std::time::Instant::now();
            let elapsed = now.duration_since(drag.last_frame).as_secs_f32();
            drag.last_frame = now;
            let bounds = state.rows.bounds();
            let offset = state.rows.offset();
            let next = px(super::track_viewport::reorder_scroll(
                (drag.y - bounds.origin.y).into(),
                bounds.size.height.into(),
                offset.y.into(),
                state.rows.max_offset().y.into(),
                elapsed,
            ));
            if next != offset.y {
                state.rows.set_offset(point(offset.x, next));
                drag.target = automation_geometry::reorder_target(
                    &layout.blocks,
                    drag.id,
                    drag.y - *top - (next - offset.y),
                );
                cx.notify();
            }
        });
        canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                let top = area.origin.y;
                if active.is_some() {
                    window.on_next_frame(move |window, cx| scroll(&top, window, cx));
                }
                let mut captured = active;
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if event.phase == TouchPhase::Started {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        let Some((id, _)) = self
                            .grips
                            .borrow()
                            .iter()
                            .find(|(_, bounds)| bounds.contains(&event.start_position))
                            .copied()
                        else {
                            return;
                        };
                        captured = Some((id, event.start_position));
                        dispatch(&(id, event.clone(), top), window, cx);
                    } else {
                        let Some((id, origin)) = captured else { return };
                        if phase != DispatchPhase::Capture || origin != event.start_position {
                            return;
                        }
                        if matches!(event.phase, TouchPhase::Cancelled | TouchPhase::Ended) {
                            captured = None;
                        }
                        dispatch(&(id, event.clone(), top), window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .into_any_element()
    }
}

fn track_lane_bounds(
    rows: &[TrackLane],
    area: Bounds<Pixels>,
) -> impl Iterator<Item = (TrackLane, Bounds<Pixels>)> + '_ {
    rows.iter().copied().scan(area.origin.y, move |top, lane| {
        let height = match lane {
            TrackLane::Clips(_, height) => height,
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
    #[cfg(target_os = "android")]
    fn edit_caption(&mut self, at: Ticks, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let document = editor.document().to_owned();
        let revision = editor.session().revision();
        let (start, initial) = caption_ui::edit_point(editor.project(), at);
        let initial = initial.to_owned();
        self.arrangement.caption_tap = None;
        self.request_editor_text(
            Key::SetLyricLineTitle,
            &initial,
            move |editor, text| {
                if editor.document() != document || editor.session().revision() != revision {
                    return Err(Key::MobileLyricsChanged.get(ui_language()).into());
                }
                editor
                    .singer_session()
                    .edit_caption_at(start, text.to_owned());
                Ok(())
            },
            cx,
        );
    }

    #[cfg(target_os = "android")]
    fn caption_lane(
        &self,
        editor: &crate::editor::Editor,
        range: Range,
        rem: Pixels,
        key_width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let lang = ui_language();
        let revision = editor.session().revision();
        let compact = self.panel == Panel::Tracks;
        let lyrics = &editor.project().lyrics;
        // Preview a move without writing intermediate positions to the song or undo history.
        let preview = self
            .arrangement
            .caption_drag
            .as_ref()
            .filter(|drag| drag.revision == revision && drag.range == range)
            .and_then(|drag| drag.preview)
            .map(|(from, to)| {
                let mut preview = lyrics.clone();
                preview.move_line(from, to);
                preview
            });
        let lyrics = preview.as_ref().unwrap_or(lyrics);
        let cursor = if compact && self.audio.playing && self.arrangement.caption_drag.is_none() {
            self.playhead
        } else {
            self.arrangement
                .caption_at
                .filter(|&t| t >= range.start && t < range.end)
                .or(self.playhead)
        }
        .filter(|&t| t >= range.start && t < range.end);
        let at = cursor.unwrap_or(range.start);
        let current = lyrics.text_at(at);
        let line = px(super::ruler_labels::caption_line(rem.into()));
        let lane = div()
            .id("caption-lane")
            .relative()
            .flex_1()
            .h(if compact { px(28.) } else { line + px(18.) })
            .when(!compact, |lane| lane.line_height(line))
            .overflow_hidden()
            .bg(rgb(palette().sunken))
            .children(
                lyrics
                    .spans_in(range.start, range.end)
                    .into_iter()
                    .map(|span| {
                        div()
                            .absolute()
                            .left(relative(range.fraction(span.start)))
                            .w(relative(
                                range.fraction(span.end) - range.fraction(span.start),
                            ))
                            .h_full()
                            .bg(rgb(
                                if (!compact || cursor.is_some())
                                    && span.start <= at
                                    && at < span.end
                                {
                                    palette().selected
                                } else {
                                    palette().raised
                                },
                            ))
                            .px(px(4.))
                            .when(compact, |b| {
                                b.text_size(range.song_font()).line_height(px(20.))
                            })
                            .pt(px(if compact { 4. } else { 9. }))
                            .truncate()
                            .child(span.text)
                    }),
            )
            .children((!compact || cursor.is_some()).then(|| {
                div()
                    .absolute()
                    .left(relative(range.fraction(at)))
                    .w(px(2.))
                    .h_full()
                    .bg(rgb(palette().playhead))
            }));
        let lane = pointer_input(lane, cx, move |view, area, phase, pos, cx| {
            let Ok(editor) = &view.editor else { return };
            let raw = range.tick(area, pos.x).min(range.end - Ticks(1));
            let snap = |t: Ticks| t.snap_nearest(range.grid);
            let mut tick = caption_ui::target(editor.project(), raw, snap)
                .max(range.start)
                .min(range.end - Ticks(1));
            match phase {
                Pointer::Start => {
                    view.arrangement.caption_drag = Some(CaptionDrag {
                        pressed: raw,
                        origin: pos,
                        revision,
                        range,
                        moved: false,
                        preview: None,
                    })
                }
                Pointer::Cancel => {
                    view.arrangement.caption_drag = None;
                    view.arrangement.caption_tap = None;
                    cx.notify();
                    return;
                }
                Pointer::Move | Pointer::End => {
                    let mut drag = match view.arrangement.caption_drag.take() {
                        Some(drag) => drag,
                        None => return,
                    };
                    if editor.session().revision() != drag.revision || range != drag.range {
                        view.arrangement.caption_tap = None;
                        cx.notify();
                        return;
                    }
                    let pressed = drag.pressed;
                    let ending = matches!(phase, Pointer::End);
                    let lines = &editor.project().lyrics;
                    drag.moved |= (pos.x - drag.origin.x).abs() >= px(5.)
                        || (pos.y - drag.origin.y).abs() >= px(8.);
                    if drag.moved {
                        view.arrangement.caption_tap = None;
                    }
                    if (pos.x - drag.origin.x).abs() < px(5.) {
                        drag.preview = None;
                        tick = caption_ui::target(editor.project(), pressed, snap)
                            .max(range.start)
                            .min(range.end - Ticks(1));
                    } else if lines.text_at(pressed).is_some()
                        && let Some(from) = lines.change_at(pressed)
                        && from >= range.start
                    {
                        tick = caption_ui::destination(raw, pressed - from, snap)
                            .max(range.start)
                            .min(range.end - Ticks(1));
                        drag.preview = (tick != from).then_some((from, tick));
                    }
                    if !ending {
                        view.arrangement.caption_drag = Some(drag);
                    } else if let Some((from, to)) = drag.preview {
                        view.edit(
                            |editor| {
                                editor.singer_session().move_lyric_line(from, to);
                                Ok(())
                            },
                            cx,
                        );
                    } else if !drag.moved {
                        let tap = CaptionTap {
                            start: caption_ui::edit_point(editor.project(), tick).0,
                            position: pos,
                            revision,
                            range,
                            time: std::time::Instant::now(),
                        };
                        if view
                            .arrangement
                            .caption_tap
                            .take()
                            .is_some_and(|last| tap.follows(&last))
                        {
                            view.edit_caption(tick, cx);
                        } else {
                            view.arrangement.caption_tap = Some(tap);
                        }
                    }
                }
            }
            view.arrangement.caption_at = Some(tick);
            cx.notify();
        });
        if compact {
            return div()
                .flex()
                .flex_shrink_0()
                .child(
                    div()
                        .w(key_width)
                        .flex_shrink_0()
                        .pt(px(4.))
                        .text_size(range.song_font())
                        .line_height(px(20.))
                        .truncate()
                        .child(Key::CmdShowLyricsLane.get(lang)),
                )
                .child(lane);
        }
        let (bar, beat, sub) = editor.signatures().bar_beat_at(at);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .child(div().w(key_width).child(format!(
                        "{}\n{bar}.{beat}.{sub}",
                        Key::CmdShowLyricsLane.get(lang)
                    )))
                    .child(lane),
            )
            .children(current.map(|text| div().w_full().truncate().child(text.to_owned())))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button(
                            "caption-edit",
                            if current.is_some() {
                                Key::MenuEditLyricLine
                            } else {
                                Key::MenuSetLyricLineHere
                            }
                            .get(lang),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_caption(at, cx);
                        })),
                    )
                    .when(current.is_some(), |row| {
                        row.child(
                            button("caption-end", Key::MenuEndLyricLineHere.get(lang)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(
                                        |editor| {
                                            editor.singer_session().set_lyric_line(at, None);
                                            Ok(())
                                        },
                                        cx,
                                    )
                                }),
                            ),
                        )
                        .child(
                            button("caption-remove", Key::MenuRemoveLyricLine.get(lang)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(
                                        |editor| {
                                            editor.singer_session().remove_lyric_line(at);
                                            Ok(())
                                        },
                                        cx,
                                    )
                                }),
                            ),
                        )
                    })
                    .when(
                        editor.project().tracks.iter().any(|t| t.kind.is_singer()),
                        |row| {
                            row.child(
                                button("caption-fill", Key::MenuLyricsFromVocals.get(lang))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.edit(
                                            |editor| {
                                                if editor
                                                    .singer_session()
                                                    .annotate_lyrics_from_vocals(None)
                                                    == 0
                                                {
                                                    return Err(Key::AgentNoSungLines
                                                        .get(lang)
                                                        .into());
                                                }
                                                Ok(())
                                            },
                                            cx,
                                        )
                                    })),
                            )
                        },
                    ),
            )
    }

    pub(super) fn arrangement_selection_action(
        &mut self,
        action: super::SelectionAction,
        cx: &mut Context<Self>,
    ) {
        use super::SelectionAction;
        use crate::editor::ClipAction;
        let state = &self.arrangement;
        if state.clip_drag.is_some()
            || state.audio_drag.is_some()
            || state.draft.is_some()
            || state.write_press.is_some()
        {
            return;
        }
        #[cfg(target_os = "android")]
        if self.pins.active || state.caption_drag.is_some() {
            return;
        }
        let Ok(editor) = &self.editor else { return };
        if action == SelectionAction::Cancel {
            self.edit(crate::editor::Editor::cancel_clip_selection, cx);
            return;
        }
        if editor.joining_clips() && action != SelectionAction::Join {
            return;
        }
        if action == SelectionAction::Paste {
            if editor.session().can_paste_clips(editor.track()) {
                let at = self.playhead.unwrap_or_else(|| editor.initial_cue());
                self.edit(|editor| editor.paste_clip(at), cx);
            }
            return;
        }
        let Some(id) = editor
            .clip_rows(editor.track())
            .find(|clip| clip.selected)
            .map(|clip| clip.id)
        else {
            return;
        };
        let selection = editor.clip_selection(id);
        let group = selection.is_some();
        let at = self.playhead.unwrap_or_else(|| editor.initial_cue());
        if action == SelectionAction::Join {
            if let Some(ids) = selection {
                if super::track_edits::show_join(editor.project(), id, ids.len()) {
                    self.apply_clip_join(id, cx);
                }
            } else if editor.session().join_partner(id).is_some() {
                self.arrangement.clip_tools = true;
                self.edit(|editor| editor.begin_join(id), cx);
            }
            return;
        }
        if action == SelectionAction::Split
            && !super::track_edits::can_split(editor.project(), selection.unwrap_or(&[id]), at)
        {
            return;
        }
        if action == SelectionAction::SelectAll {
            self.arrangement.clip_tools = true;
        }
        self.edit(
            |editor| match action {
                SelectionAction::Split if group => {
                    editor.edit_selected_clips(id, crate::editor::BatchClipEdit::Split(at))
                }
                SelectionAction::Split => editor.split_clip(id, at),
                SelectionAction::Loop if group => {
                    editor.edit_selected_clips(id, crate::editor::BatchClipEdit::Loop)
                }
                SelectionAction::Loop => editor.toggle_clip_loop(id),
                SelectionAction::Nudge(right) if group => editor.nudge_selected_clips(id, right),
                SelectionAction::Nudge(right) => {
                    editor.begin_clip_selection(id)?;
                    let result = editor.nudge_selected_clips(id, right);
                    editor.cancel_clip_selection()?;
                    result
                }
                SelectionAction::Join
                | SelectionAction::Transpose(_)
                | SelectionAction::Quantize => Ok(()),
                SelectionAction::SelectAll => {
                    editor.begin_clip_selection(id)?;
                    editor.select_all_clips(id)
                }
                SelectionAction::Copy if group => editor.apply_clip_selection(id, ClipAction::Copy),
                SelectionAction::Cut if group => editor.apply_clip_selection(id, ClipAction::Cut),
                SelectionAction::Delete if group => {
                    editor.apply_clip_selection(id, ClipAction::Delete)
                }
                SelectionAction::Duplicate if group => editor.duplicate_selected_clips(id),
                SelectionAction::Copy => editor.copy_clip(id),
                SelectionAction::Cut => editor.cut_clip(id),
                SelectionAction::Delete => editor.remove_clip(id),
                SelectionAction::Duplicate => editor.duplicate_clip(id),
                SelectionAction::Cancel | SelectionAction::Paste => unreachable!(),
            },
            cx,
        );
    }

    pub(super) fn render_arrangement(
        &mut self,
        pane_width: Pixels,
        available_height: Pixels,
        window: &crate::gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        #[cfg(target_os = "android")]
        if let Some(menu) = self.structure_menu(cx) {
            return menu;
        }
        let Ok(editor) = &mut self.editor else {
            return div();
        };
        editor.refresh_tuning_warnings();
        let editor = &*editor;
        let signatures = editor.signatures();
        let timeline_end = editor.timeline_end();
        let track_view = self.panel == Panel::Tracks;
        let first = self.arrangement.first_bar();
        let count = if self.arrangement.overview {
            let harmony = editor.harmony();
            let last_key = harmony
                .keys
                .points()
                .last()
                .map_or(Ticks::ZERO, |point| point.tick);
            let last_chord = harmony.chords.end();
            let last_section = editor
                .project()
                .sections
                .points()
                .last()
                .map_or(Ticks::ZERO, |point| point.tick);
            signatures
                .bar_of(
                    (timeline_end - Ticks(1))
                        .max(last_key)
                        .max(last_chord)
                        .max(last_section)
                        .max(editor.project().lyrics.end()),
                )
                .max(MIN_OVERVIEW_BARS)
        } else {
            PAGE_BARS
        };
        let mut start = signatures.bar_start(first);
        let mut end = signatures.bar_start(first.saturating_add(count));
        if track_view && !self.arrangement.overview {
            let state = &mut self.arrangement;
            let editing = state.clip_drag.is_some()
                || state.audio_drag.is_some()
                || state.draft.is_some()
                || state.automation.dragging().is_some();
            #[cfg(target_os = "android")]
            let editing = editing
                || state.reorder.is_some()
                || state.caption_drag.is_some()
                || state.structure.pressed();
            let head = if !editing && std::mem::take(&mut state.center_requested) {
                Some(self.playhead.unwrap_or(Ticks::ZERO))
            } else if self.audio.playing && !editing {
                self.playhead
            } else {
                None
            };
            (start, end) = state.viewport.visible(start, end, head);
            state.page = signatures.bar_of(start).saturating_sub(1) / PAGE_BARS;
        }
        let first = signatures.bar_of(start);
        let count = signatures
            .bar_of(end - Ticks(1))
            .saturating_sub(first)
            .saturating_add(1);
        let range = Range {
            grid: editor.project().grid.max(Ticks(1)),
            title_font: clip_title_font(window.rem_size()),
            start,
            end,
        };
        #[cfg(target_os = "android")]
        self.poll_spectrograms(range.start, range.end, cx);
        #[cfg(target_os = "android")]
        let inputs = if self.panel == Panel::Tracks
            && let Some(id) = self.arrangement.input_picker
        {
            let choices = super::recording::track_input_picker(
                self.editor.as_mut().expect("open editor"),
                id,
                cx,
            );
            if choices.is_none() {
                self.arrangement.input_picker = None;
            }
            choices
        } else {
            None
        };
        #[cfg(not(target_os = "android"))]
        let inputs: Option<Div> = None;
        let state = &self.arrangement;
        let harmony_window = HarmonyWindow {
            from: range.start,
            to: range.end,
            sounding: self.audio.sounding_chord(),
            preview: state.chord_press.and_then(|press| press.preview),
        };
        let plots = state
            .automation
            .plots(self.editor.as_mut().expect("open editor"));
        let editor = self.editor.as_ref().expect("open editor");
        let signatures = editor.signatures();
        let harmony = editor.harmony();
        let stride = if state.overview || count > 32 {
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
        #[cfg(target_os = "android")]
        let punch = editor.session().punch_enabled().then(|| {
            state
                .punch_gesture
                .preview(timeline_end, signatures)
                .or_else(|| editor.session().punch_region())
        });
        #[cfg(not(target_os = "android"))]
        let punch = None::<Option<(Ticks, Ticks)>>;
        let punch_region = punch.flatten();
        let playhead = self.playhead;
        let key_width = px(super::ruler_labels::track_gutter(
            f32::from(pane_width),
            f32::from(window.rem_size()),
        ));

        let (header_width, header_height, stacked) =
            super::ruler_labels::track_layout(f32::from(pane_width), f32::from(window.rem_size()));
        let key_width = if track_view {
            px(header_width)
        } else {
            key_width
        };
        let label_font = (window.rem_size() * 0.75).min(px(15.));
        #[cfg(target_os = "android")]
        let structure_lane = self
            .arrangement
            .structure
            .visible(&editor.project().sections)
            .then(|| self.structure_lane(range, key_width, cx))
            .flatten();
        #[cfg(target_os = "android")]
        let captions = state
            .captions
            .unwrap_or(track_view && !editor.project().lyrics.is_empty());
        #[cfg(target_os = "android")]
        let caption_toggle = button("caption-toggle", Key::CmdShowLyricsLane.get(ui_language()))
            .when(captions, |b| b.bg(rgb(palette().selected)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.arrangement.captions = Some(!captions);
                view.arrangement.caption_at = None;
                view.arrangement.caption_tap = None;
                view.arrangement.caption_drag = None;
                cx.notify();
            }));
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button(
                    "arrangement-zoom",
                    if state.overview {
                        Key::MobileFourBars.get(ui_language())
                    } else {
                        Key::MobileOverview.get(ui_language())
                    },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.overview = !view.arrangement.overview;
                    view.arrangement.viewport.follow = false;
                    cx.notify();
                })),
            )
            .child(
                button(
                    "project-grid",
                    format!(
                        "{} {}",
                        Key::Grid.get(ui_language()),
                        grid_label_for(range.grid.raw(), Key::GridFree.get(ui_language()))
                    ),
                )
                .px(px(7.))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor.set_project_grid(Ticks(next_grid(range.grid.raw())));
                            Ok(())
                        },
                        cx,
                    );
                })),
            )
            .child(history_controls(cx))
            .children((!state.overview && state.page > 0).then(|| {
                button("arrangement-prev", Key::MobilePrevious.get(ui_language())).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.arrangement.viewport.page();
                        view.arrangement.page -= 1;
                        cx.notify();
                    }),
                )
            }))
            .children(
                (!state.overview && state.page < u32::MAX / PAGE_BARS - 1).then(|| {
                    button("arrangement-next", Key::MobileNext.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.arrangement.viewport.page();
                            view.arrangement.page += 1;
                            cx.notify();
                        }),
                    )
                }),
            );
        let extra = div()
            .flex()
            .flex_wrap()
            .gap(LANE_GAP)
            .child(super::history::open_button(cx))
            .child(super::problems::open_button(cx))
            .child(
                button("timing", Key::MobileTiming.get(ui_language()))
                    .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Timing, cx))),
            )
            .child(
                super::part::edit_part_button(Some(editor), Panel::Arrangement, cx).unwrap_or_else(
                    || {
                        button("edit-part", Key::PartHeading.get(ui_language()))
                            .bg(rgb(palette().raised))
                            .text_color(rgb(palette().muted))
                    },
                ),
            );

        #[cfg(target_os = "android")]
        let extra = extra
            .child(
                button("import-audio", Key::CmdImportAudio.get(ui_language())).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.import_media(super::media::ImportMedia::Audio, cx)
                    }),
                ),
            )
            .child(self.punch_toggle("arrangement-punch", cx));

        let short = track_view && available_height < px(420.);
        let mut ruler_clip = None;
        let clip_actions = editor
            .clip_rows(editor.track())
            .find(|clip| clip.selected)
            .and_then(|clip| {
                let track_color = editor
                    .project()
                    .track(editor.track())
                    .map_or(0, |track| track.color.0);
                let label = format!(
                    "{} · {}  ⋯",
                    Key::InspectorClip.get(ui_language()),
                    clip.name
                );
                let toggle = super::controls::track_clip_row(
                    "arrangement-clip-tools",
                    &label,
                    track_color,
                    state.clip_tools,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.arrangement.clip_tools = !view.arrangement.clip_tools;
                    cx.notify();
                }));
                let actions = state
                    .clip_tools
                    .then(|| super::controls::clip_actions(editor, clip, playhead, cx));
                if short {
                    ruler_clip = Some(toggle);
                    actions
                } else {
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(LANE_GAP)
                            .child(toggle)
                            .children(actions),
                    )
                }
            });
        // The song strips may sit above the scroll view or inside it. Measure the
        // actual timeline edge so a pinch can cross either layout without a jump.
        #[cfg(target_os = "android")]
        let timeline_top = Rc::new(std::cell::Cell::new(None));
        #[cfg(target_os = "android")]
        let ruler_top = timeline_top.clone();
        let ruler_lines = lines.clone();
        let ruler_spans = signatures.spans();
        let tempo = super::ruler_labels::TempoRow::new(
            editor.tempo_map().points(),
            (range.start, range.end),
            window.rem_size(),
        );
        let ruler = div()
            .id("arrangement-ruler")
            .relative()
            .flex_1()
            .h(px(30.) + tempo.height())
            .bg(rgb(palette().surface))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, cx| {
                        #[cfg(target_os = "android")]
                        ruler_top.set(Some(area.origin.y));
                        paint_bars_and_loop(window, area, range, &ruler_lines, region, 0.30);
                        let bars = tempo.paint(window, cx, area);
                        super::ruler_labels::paint_bars(
                            window,
                            cx,
                            bars,
                            &ruler_spans,
                            range.start,
                            range.end,
                        );
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            region_tint(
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
                view.timeline_action(action, (range.start, range.end), area.size.width, cx);
            }
        });
        #[cfg(target_os = "android")]
        let punch_ruler = punch.map(|region| {
            Self::punch_ruler(
                range,
                region,
                timeline_end,
                signatures.clone(),
                key_width,
                cx,
            )
        });
        let tracks: Vec<_> = editor.track_rows().collect();
        let project = editor.session().project();
        let has_solo = project.has_solo();
        #[cfg(target_os = "android")]
        let audio_track = |id| {
            editor
                .project()
                .track(id)
                .is_some_and(|track| track.kind.as_audio().is_some())
        };
        let zoom = if track_view {
            state.viewport.height
        } else {
            1.
        };
        let header_layout = super::controls::TrackHeaderLayout::timeline(
            stacked,
            f32::from(window.viewport_size().height),
            header_height,
        );
        let header_height = if header_layout == super::controls::TrackHeaderLayout::Short {
            // Three touch rows and space for the singer badge.
            header_height.max(3. * super::TOUCH_TARGET + 16.)
        } else {
            header_height
        };
        let lane_height = |_track: TrackId| {
            let height = if track_view {
                #[cfg(target_os = "android")]
                if audio_track(_track) {
                    return px((header_height + if stacked { 96. } else { 48. }) * zoom);
                }
                px(header_height * zoom)
            } else {
                LANE_HEIGHT
            };
            #[cfg(target_os = "android")]
            if self.spectrograms.enabled(_track) {
                return SPECTRUM_LANE_HEIGHT.max(height);
            }
            height
        };
        let lane_rows: Vec<_> = tracks
            .iter()
            .flat_map(|track| {
                let id = track.id;
                std::iter::once(TrackLane::Clips(id, lane_height(id)))
                    .chain(plots.contains_key(&id).then_some(TrackLane::Automation(id)))
            })
            .collect();
        #[cfg(target_os = "android")]
        let layout = Rc::new(HeaderLayout {
            grips: Default::default(),
            blocks: tracks
                .iter()
                .scan(px(0.), |top, track| {
                    let mut height = lane_height(track.id);
                    if plots.contains_key(&track.id) {
                        height += LANE_GAP + automation_geometry::ROW_HEIGHT;
                    }
                    let block = (track.id, *top, height);
                    *top += height + LANE_GAP;
                    Some(block)
                })
                .collect(),
        });
        let labels = div()
            .w(key_width)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(LANE_GAP)
            .children(tracks.iter().enumerate().map(|(index, track)| {
                // track_rows follows project order, including collapsed headers.
                let mixer = &project.tracks[index].mixer;
                let dimmed = header_state::dimmed(has_solo, mixer.solo);
                #[cfg(target_os = "android")]
                let grip = track_view.then(|| layout.grip(track.id));
                #[cfg(not(target_os = "android"))]
                let grip: Option<gpui::AnyElement> = None;
                if track_view && zoom >= 1. {
                    let header = super::controls::track_header(
                        editor,
                        track,
                        header_layout,
                        index,
                        cx,
                        #[cfg(target_os = "android")]
                        self.singer.header_badge(editor, track.id),
                        grip,
                    );
                    #[cfg(target_os = "android")]
                    let header = if audio_track(track.id) {
                        div()
                            .flex()
                            .flex_col()
                            .child(header.flex_1().min_h_0())
                            .child(super::recording::track_input_buttons(
                                editor, track.id, index, stacked, cx,
                            ))
                    } else {
                        header
                    };
                    let color = rgb(if track.selected {
                        palette().soft
                    } else {
                        palette().surface
                    });
                    let strip = div()
                        .when(dimmed, |row| row.opacity(header_state::SOLO_DIM))
                        .flex()
                        .h(lane_height(track.id))
                        .flex_shrink_0()
                        .rounded(px(8.))
                        .bg(color)
                        .overflow_hidden()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(header.flex_1().min_h_0())
                                .children((!stacked).then(|| {
                                    super::mixer::track_faders(
                                        editor,
                                        track.id,
                                        self.parameter_preview,
                                        cx,
                                    )
                                })),
                        );
                    #[cfg(target_os = "android")]
                    let strip = strip.children(self.recording.track_meter(editor, track.id));
                    let strip = strip.child(super::mixer::track_meter(
                        editor,
                        track.id,
                        self.audio.active(),
                    ));
                    return div()
                        .flex()
                        .flex_col()
                        .gap(LANE_GAP)
                        .flex_shrink_0()
                        .child(strip)
                        .children(plots.get(&track.id).map(|plot| plot.label(cx)));
                }
                let id = track.id;
                let status = header_state::Switches {
                    muted: mixer.mute,
                    soloed: mixer.solo,
                    armed: editor.session().track_arm(track.id).is_some(),
                    // The separate monitor button stays interactive on narrow screens.
                    monitored: false,
                }
                .strip(|key| key.get(ui_language()));
                let label = div()
                    .id(("arrangement-track", index))
                    .when(dimmed, |row| row.opacity(header_state::SOLO_DIM))
                    .h(lane_height(track.id))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(4.))
                    .bg(rgb(if track.selected {
                        palette().selected
                    } else {
                        palette().surface
                    }))
                    .child(
                        div()
                            .id(("arrangement-select-track", index))
                            .relative()
                            .children(grip)
                            .flex()
                            .flex_col()
                            .justify_center()
                            .flex_1()
                            .text_size(label_font)
                            .min_w_0()
                            .truncate()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().flex_1().min_w_0().truncate().child(format!(
                                        "{}   {}",
                                        index + 1,
                                        track.name
                                    )))
                                    .children(super::controls::tuning_badge(track))
                                    .children(status),
                            )
                            .children({
                                #[cfg(target_os = "android")]
                                let badge = self.singer.header_badge(editor, track.id);
                                #[cfg(not(target_os = "android"))]
                                let badge: Option<Div> = None;
                                badge
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if view.panel == Panel::Mixer {
                                    view.master_mixer = false;
                                    view.parameter_preview = None;
                                }
                                view.edit(|editor| editor.select_header(id), cx);
                            })),
                    );
                #[cfg(target_os = "android")]
                let label = label
                    .children(self.recording.track_meter(editor, track.id))
                    .children(
                        editor
                            .session()
                            .project()
                            .track(track.id)
                            .filter(|entry| entry.kind.as_audio().is_some())
                            .map(|_| {
                                super::recording::monitor_button(
                                    ("arrangement-monitor", index),
                                    track.id,
                                    editor.session().is_monitored(track.id),
                                    auris_i18n::Key::MonitorInitial.get(ui_language()),
                                    cx,
                                )
                                .h(px(30.))
                                .px(px(6.))
                            }),
                    );
                div()
                    .flex()
                    .flex_col()
                    .gap(LANE_GAP)
                    .child(label)
                    .children(plots.get(&track.id).map(|plot| plot.label(cx)))
            }));
        let group: std::collections::BTreeSet<_> =
            editor.drag_selection().iter().copied().collect();
        let preview = state
            .clip_drag
            .and_then(|drag| {
                if drag.group_revision != Some(editor.session().revision()) {
                    return None;
                }
                editor.group_drop(drag.id, drag.destination, drag.target)
            })
            .unwrap_or_default();
        let mut placements = std::collections::BTreeMap::new();
        for (id, lane, at) in preview {
            placements.insert(id, (lane, at));
        }
        let mut by_lane = std::collections::BTreeMap::<TrackId, Vec<ClipRow<'_>>>::new();
        if !placements.is_empty() {
            for track in &tracks {
                for mut clip in editor.clip_rows(track.id) {
                    if let Some(&(lane, at)) = placements.get(&clip.id) {
                        clip.start = at;
                        clip.selected = true;
                        by_lane.entry(lane).or_default().push(clip);
                    }
                }
            }
        }
        #[cfg(target_os = "android")]
        let labels = labels.relative().when(track_view, |labels| {
            let marker = state.reorder.as_ref().and_then(|drag| {
                let from = layout.blocks.iter().position(|b| b.0 == drag.id)?;
                let to = drag.target?;
                let (_, top, height) = *layout.blocks.get(to)?;
                Some(if from < to {
                    top + height - px(3.)
                } else {
                    top
                })
            });
            labels
                .child(layout.input(
                    state.reorder.as_ref().map(|drag| (drag.id, drag.origin)),
                    cx,
                ))
                .when_some(marker, |labels, y| {
                    labels.child(
                        div()
                            .absolute()
                            .top(y)
                            .left_0()
                            .w_full()
                            .h(px(3.))
                            .bg(rgb(palette().accent)),
                    )
                })
        });
        let lanes = div()
            .id("arrangement-lanes")
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .gap(LANE_GAP)
            .children(tracks.iter().map(|track| {
                #[cfg(target_os = "android")]
                let spectrum = self
                    .spectrograms
                    .enabled(track.id)
                    .then_some(&self.spectrograms);
                #[cfg(target_os = "android")]
                let rendered = spectrum
                    .filter(|_| {
                        editor
                            .project()
                            .track(track.id)
                            .is_some_and(|entry| entry.kind.as_audio().is_none())
                    })
                    .map(|cache| cache.rendered(Some(track.id)));
                let drag = state.clip_drag.filter(|drag| drag.group_revision.is_none());
                let existing = editor
                    .clip_rows(track.id)
                    .filter(|clip| {
                        !placements.contains_key(&clip.id)
                            && drag.is_none_or(|drag| drag.id != clip.id)
                    })
                    .map(|mut clip| {
                        clip.selected |= group.contains(&clip.id);
                        clip
                    })
                    .chain(by_lane.remove(&track.id).unwrap_or_default());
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
                    lane_height(track.id),
                    existing.chain(moved),
                    range,
                    lines.clone(),
                    region,
                    punch_region,
                    playhead,
                    state
                        .draft
                        .filter(|draft| draft.track == track.id)
                        .map(|draft| draft.span(signatures)),
                    state
                        .audio_drag
                        .filter(|drag| drag.track == track.id && drag.target != drag.handle.at())
                        .map(|drag| drag.target),
                    #[cfg(target_os = "android")]
                    spectrum,
                    #[cfg(target_os = "android")]
                    rendered,
                );
                #[cfg(target_os = "android")]
                let clips = clips.children(self.pins.tags(
                    editor.session(),
                    auris_session::prelude::CommentHost::Track(track.id),
                    range.start,
                    range.end - range.start,
                    &[],
                ));
                div().flex().flex_col().gap(LANE_GAP).child(clips).children(
                    plots.get(&track.id).map(|plot| {
                        plot.lane_view(range, track.color, lines.clone(), region, playhead)
                    }),
                )
            }));
        let automation_action = self.automation_action(editor.track(), cx);
        let automation_actions = self.automation_lane_actions(&plots, cx);
        let lane_signatures = signatures.clone();
        #[cfg(target_os = "android")]
        let lanes = if track_view {
            let page_width = signatures.bar_start(1 + PAGE_BARS) - signatures.bar_start(1);
            super::note_grid::pinch_surface(lanes, cx, move |view, area, event, cx| {
                use crate::gpui::TouchPhase;
                let state = &mut view.arrangement;
                let bounds = state.rows.bounds();
                let center = (
                    f32::from(event.position.x - area.origin.x),
                    f32::from(event.position.y - bounds.origin.y),
                );
                let span = gpui_mobile::android::pinch_span();
                match event.phase {
                    TouchPhase::Started => {
                        state.pinch = None;
                        let top = timeline_top.get().unwrap_or(bounds.origin.y);
                        if !(area.origin.x..area.right()).contains(&event.position.x)
                            || !(top..bounds.bottom()).contains(&event.position.y)
                        {
                            return;
                        }
                        state.chord_press = None;
                        state.ruler_gesture = RulerGesture::default();
                        state.swipe = None;
                        state.clip_drag = None;
                        state.audio_drag = None;
                        state.draft = None;
                        state.automation.cancel_drag();
                        state.write_press = None;
                        state.pinch = Some(super::track_viewport::Pinch {
                            center,
                            span,
                            top: f32::from(state.rows.offset().y),
                            prefix: f32::from(
                                area.origin.y - bounds.origin.y - state.rows.offset().y,
                            )
                            .max(0.),
                            height: state.viewport.height,
                            start: range.start,
                            width: range.end - range.start,
                        });
                    }
                    TouchPhase::Moved => {
                        let Some(initial) = state.pinch else {
                            return;
                        };
                        state.overview = false;
                        let y = state.viewport.pinch(
                            initial,
                            center,
                            span,
                            f32::from(area.size.width),
                            page_width,
                        );
                        state.rows.set_offset(point(px(0.), px(y)));
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => state.pinch = None,
                }
                cx.notify();
            })
        } else {
            lanes
        };
        let origin = state.swipe.filter(|_| track_view).map(|(from, _, _)| from);
        let lanes = scrolling_input(lanes, cx, origin, move |view, area, phase, position, cx| {
            let hovered = track_lane_bounds(&lane_rows, area).find(|(_, row)| {
                position.y >= row.origin.y && position.y < row.origin.y + row.size.height
            });
            #[cfg(target_os = "android")]
            if view.pins.active {
                if let Some((TrackLane::Clips(track, _), row)) = hovered {
                    view.pin_pointer(
                        auris_session::prelude::CommentHost::Track(track),
                        phase,
                        position,
                        row,
                        range.tick(row, position.x),
                        range.start,
                        range.end - range.start,
                        None,
                        |at| at.max_zero().snap_nearest(range.grid),
                        cx,
                    );
                } else if !matches!(phase, Pointer::Move) {
                    view.pins.cancel();
                    cx.notify();
                }
                return;
            }
            if track_view {
                let state = &mut view.arrangement;
                if matches!(phase, Pointer::Start) {
                    state.swipe = None;
                    let empty = match hovered {
                        None => true,
                        Some((TrackLane::Automation(_), _)) => false,
                        Some((TrackLane::Clips(track, _), row)) => {
                            let tick = range.tick(area, position.x);
                            view.editor.as_ref().is_ok_and(|editor| {
                                !editor.clip_rows(track).any(|clip| {
                                    (tick >= clip.start && tick < clip.start + clip.length)
                                        || audio_handle_at(&clip, range, row, position).is_some()
                                })
                            })
                        }
                    };
                    if empty && !state.draw_mode && !state.write_mode {
                        state.swipe = Some((position, state.rows.offset().y, range));
                    }
                }
                if let Some((origin, top, initial)) = state.swipe {
                    if matches!(phase, Pointer::Move | Pointer::End) {
                        let dx = position.x - origin.x;
                        let dy = position.y - origin.y;
                        if !state.overview {
                            state.viewport.drag(
                                initial.start,
                                initial.end - initial.start,
                                dx.into(),
                                dy.into(),
                                area.size.width.into(),
                            );
                        }
                        if dy.abs() >= px(4.) && dy.abs() * 2. >= dx.abs() {
                            // Mobile GPUI returns a point, desktop GPUI a size.
                            #[cfg(target_os = "android")]
                            let limit = state.rows.max_offset().y;
                            #[cfg(not(target_os = "android"))]
                            let limit = state.rows.max_offset().height;
                            state
                                .rows
                                .set_offset(point(px(0.), (top + dy).clamp(-limit, px(0.))));
                        }
                        cx.notify();
                    }
                    if matches!(phase, Pointer::End | Pointer::Cancel) {
                        state.swipe = None;
                    }
                    return;
                }
            }
            if let Some(target) = view.arrangement.automation.dragging() {
                if let Some((plot, row)) =
                    track_lane_bounds(&lane_rows, area).find_map(|(lane, bounds)| match lane {
                        TrackLane::Automation(track) => plots
                            .get(&track)
                            .filter(|plot| plot.target == target)
                            .map(|plot| (plot, bounds)),
                        TrackLane::Clips(..) => None,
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
            if let Some(mut drag) = view.arrangement.audio_drag {
                match phase {
                    Pointer::Start => {}
                    Pointer::Move => {
                        drag.target = drag.target(range, area, position.x);
                        view.arrangement.audio_drag = Some(drag);
                    }
                    Pointer::End => {
                        view.arrangement.audio_drag = None;
                        let target = drag.target(range, area, position.x);
                        if target != drag.handle.at() {
                            view.edit(
                                |editor| editor.edit_audio_clip(drag.id, drag.handle.edit(target)),
                                cx,
                            );
                        }
                    }
                    Pointer::Cancel => view.arrangement.audio_drag = None,
                }
                cx.notify();
                return;
            }
            let track = hovered.and_then(|(lane, _)| match lane {
                TrackLane::Clips(track, _) => Some(track),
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
                                view.message =
                                    Some(Key::MobilePickInstrumentTrack.get(ui_language()).into());
                                cx.notify();
                            } else if occupied {
                                view.message =
                                    Some(Key::MobileTapEmptyTrack.get(ui_language()).into());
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
                    let (Some(track), Some((_, row)), Ok(editor)) = (track, hovered, &view.editor)
                    else {
                        return;
                    };
                    let handle = editor.clip_rows(track).rev().find_map(|clip| {
                        if editor.drag_selection().contains(&clip.id) {
                            return None;
                        }
                        audio_handle_at(&clip, range, row, position).map(|handle| (clip.id, handle))
                    });
                    if let Some((id, handle)) = handle {
                        state.audio_drag = Some(AudioDrag {
                            id,
                            track,
                            handle,
                            pointer_start: position.x,
                            target: handle.at(),
                        });
                        return;
                    }
                    let tick = range.tick(area, position.x);
                    let hit = editor
                        .clip_rows(track)
                        .rev()
                        .find(|clip| tick >= clip.start && tick < clip.start + clip.length)
                        .map(|clip| (clip.id, clip.start, clip.selected));
                    if let Some((id, start, selected)) = hit {
                        let group_revision = editor
                            .drag_selection()
                            .contains(&id)
                            .then(|| editor.session().revision());
                        state.clip_drag = Some(ClipDrag {
                            group_revision,
                            id,
                            source: track,
                            destination: track,
                            start,
                            at: position.x,
                            target: start,
                        });
                        if group_revision.is_none() {
                            if !selected {
                                view.grid.bar = 0;
                            }
                            if view.panel == Panel::Mixer {
                                view.master_mixer = false;
                                view.parameter_preview = None;
                            }
                            view.edit(|editor| editor.select_clip(id), cx);
                        }
                    } else if state.draw_mode && editor.accepts_notes(track) {
                        let anchor = range.snapped_tick(area, position.x);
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
                        draft.move_edge(range, area, position.x);
                    } else if let Some(drag) = &mut state.clip_drag {
                        drag.target = range.drag_target(area, *drag, position.x);
                        if let (Some(track), Ok(editor)) = (track, &view.editor)
                            && (drag.group_revision.is_some()
                                || editor.clip_fits_track(drag.id, track))
                        {
                            drag.destination = track;
                        }
                    } else {
                        return;
                    }
                }
                Pointer::End => {
                    if let Some(mut draft) = state.draft.take() {
                        draft.move_edge(range, area, position.x);
                        let (start, end) = draft.span(&lane_signatures);
                        view.edit(|editor| editor.add_clip(draft.track, start, end), cx);
                        if view.message.is_none() {
                            view.arrangement.draw_mode = false;
                            view.grid.bar = 0;
                        }
                    } else if let (Some(drag), Some(track)) = (state.clip_drag.take(), track) {
                        let target = range.drag_target(area, drag, position.x);
                        view.edit_with_status(
                            |editor| {
                                let joins = match drag.group_revision {
                                    Some(revision) => {
                                        editor.drop_selection(drag.id, track, target, revision)
                                    }
                                    None => editor.move_clip(drag.id, drag.start, track, target),
                                }?;
                                Ok((joins > 0).then(|| {
                                    auris_i18n::messages::crossfaded_landings(ui_language(), joins)
                                }))
                            },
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
        let draw = button("draw-clip", Key::MobileDrawClip.get(ui_language()))
            .flex_1()
            .bg(rgb(if state.draw_mode {
                palette().selected
            } else {
                palette().raised
            }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.arrangement.draw_mode = !view.arrangement.draw_mode;
                view.arrangement.write_mode = false;
                view.arrangement.write_press = None;
                view.message = None;
                cx.notify();
            }));
        let write = button("write-part", Key::MobileWritePart.get(ui_language()))
            .bg(rgb(if state.write_mode {
                palette().selected
            } else {
                palette().raised
            }))
            .on_click(cx.listener(|view, _, _, cx| {
                let state = &mut view.arrangement;
                state.write_mode = !state.write_mode;
                state.draw_mode = false;
                state.write_press = None;
                view.message = state
                    .write_mode
                    .then(|| Key::MobileTapEmptyTrack.get(ui_language()).into());
                cx.notify();
            }));
        if track_view {
            #[cfg(target_os = "android")]
            let (lyrics_button, lyrics_lane) = (
                Some(caption_toggle.flex_shrink_0()),
                captions
                    .then(|| self.caption_lane(editor, range, window.rem_size(), key_width, cx)),
            );
            #[cfg(not(target_os = "android"))]
            let (lyrics_button, lyrics_lane) = (None::<Div>, None::<Div>);
            let toolbar = super::controls::track_toolbar(editor, false, cx);
            let has_harmony = !harmony.keys.is_constant() || !harmony.is_empty();
            let show_harmony = has_harmony && !state.hide_track_harmony;
            #[cfg(target_os = "android")]
            let structure_button = Some(self.structure_toggle(cx));
            #[cfg(not(target_os = "android"))]
            let (structure_button, structure_lane) = (None::<Div>, None::<Div>);
            let ruler_row = div()
                .flex()
                .flex_shrink_0()
                .child(
                    div()
                        .w(key_width)
                        .flex_shrink_0()
                        .text_size(label_font)
                        .truncate()
                        .when(ruler_clip.is_none(), |b| {
                            b.child(Key::HistoryTracks.get(ui_language()))
                        })
                        .children(
                            ruler_clip.map(|button| button.h(px(30.)).py_0().text_size(label_font)),
                        ),
                )
                .child(ruler);
            // On short windows the song lanes can scroll out of the way without
            // hiding the ruler or changing the user's visibility settings.
            let context =
                (structure_lane.is_some() || show_harmony || lyrics_lane.is_some()).then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .children(structure_lane.map(|lane| lane.flex_shrink_0()))
                        .children(show_harmony.then(|| {
                            harmony_lanes(
                                editor,
                                harmony_window,
                                key_width,
                                state.listen_chords,
                                !harmony.keys.is_constant(),
                                cx,
                            )
                        }))
                        .children(lyrics_lane)
                });
            let (fixed, scrolling) = if short {
                (None, context)
            } else {
                (context, None)
            };
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(4.))
                .child(
                    div()
                        .id("track-tools")
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .overflow_x_scroll()
                        .gap(px(6.))
                        .child(
                            button(
                                "follow-tracks",
                                Key::MobileFollowPlayhead.get(ui_language()),
                            )
                            .flex_shrink_0()
                            .when(state.viewport.follow, |b| b.bg(rgb(palette().selected)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                let state = &mut view.arrangement;
                                state.viewport.follow = !state.viewport.follow;
                                if state.viewport.follow {
                                    state.overview = false;
                                    state.center_requested = true;
                                }
                                cx.notify();
                            })),
                        )
                        .children(structure_button.map(|button| button.flex_shrink_0()))
                        .child(
                            button("track-harmony", Key::MenuHarmony.get(ui_language()))
                                .flex_shrink_0()
                                .when(show_harmony, |b| b.bg(rgb(palette().selected)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.release_audition();
                                    view.arrangement.chord_sweep = false;
                                    view.arrangement.chord_press = None;
                                    if has_harmony {
                                        view.arrangement.hide_track_harmony = show_harmony;
                                    } else {
                                        view.arrangement.hide_track_harmony = false;
                                        view.show_panel(Panel::Harmony, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                        .children(lyrics_button)
                        .child(toolbar.flex_nowrap().flex_shrink_0())
                        .child(controls.flex_nowrap().flex_shrink_0())
                        .child(draw.flex_none())
                        .child(write.flex_none()),
                )
                .children(inputs.map(|choices| {
                    div()
                        .id("track-input-options")
                        .max_h(relative(0.35))
                        .overflow_y_scroll()
                        .child(choices)
                }))
                .child(ruler_row)
                .children(fixed)
                .child(
                    div()
                        .id("track-rows")
                        .track_scroll(&state.rows)
                        .children(scrolling.map(|lanes| lanes.mb(px(4.))))
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .flex()
                                .min_h(relative(1.))
                                .flex_shrink_0()
                                .child(labels)
                                .child(lanes),
                        ),
                )
                .children(clip_actions.map(|actions| {
                    div()
                        .id("track-clip-actions")
                        .max_h(relative(0.35))
                        .overflow_y_scroll()
                        .child(actions)
                }));
        }
        #[cfg(target_os = "android")]
        let extra = extra
            .child(super::music_analysis::analysis_button(cx))
            .child(self.arrangement_spectrum_controls(editor.track(), pane_width, window, cx));
        let extra = extra
            .child(
                button("harmony-panel", Key::MenuHarmony.get(ui_language())).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.arrangement.show_harmony = true;
                        view.show_panel(Panel::Harmony, cx);
                    },
                )),
            )
            .child(automation_action)
            .children({
                #[cfg(target_os = "android")]
                let toggle = Some(self.structure_toggle(cx));
                #[cfg(not(target_os = "android"))]
                let toggle = None::<crate::gpui::Stateful<Div>>;
                toggle
            });
        #[cfg(target_os = "android")]
        let extra = extra.child(caption_toggle).child(
            button(
                "arrangement-comments",
                auris_i18n::Key::MenuComment.get(ui_language()),
            )
            .bg(rgb(if state.comments {
                palette().selected
            } else {
                palette().raised
            }))
            .on_click(cx.listener(|view, _, _, cx| {
                view.arrangement.comments = !view.arrangement.comments;
                cx.notify();
            })),
        );
        #[cfg(target_os = "android")]
        let extra = extra.when(!self.pins.active, |row| row.child(self.pin_toggle(cx)));
        #[cfg(target_os = "android")]
        let controls = controls.when(self.pins.active, |row| row.child(self.pin_toggle(cx)));
        #[cfg(target_os = "android")]
        let comments =
            (state.more_controls && state.comments).then(|| self.arrangement_comments(cx));
        #[cfg(not(target_os = "android"))]
        let comments = None::<Div>;
        #[cfg(target_os = "android")]
        let placing = self.pins.active;
        #[cfg(not(target_os = "android"))]
        let placing = false;
        let content = div()
            .id("arrangement-view")
            .track_scroll(&state.split_tracks)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(LANE_GAP)
            .overflow_y_scroll()
            .child(controls)
            .children((!placing).then(|| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap(LANE_GAP)
                    .child(
                        button(
                            "arrangement-more",
                            if state.more_controls {
                                Key::MobileLess.get(ui_language())
                            } else {
                                Key::MobileMore.get(ui_language())
                            },
                        )
                        .bg(rgb(if state.more_controls {
                            palette().selected
                        } else {
                            palette().raised
                        }))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.arrangement.more_controls = !view.arrangement.more_controls;
                            cx.notify();
                        })),
                    )
                    .child(draw)
                    .child(write)
                    .children(
                        editor
                            .roll_clip()
                            .filter(|&clip| {
                                super::part_recipe::can_accompany(editor.project(), clip)
                            })
                            .map(|clip| {
                                button(
                                    "accompany-melody",
                                    auris_i18n::Key::MenuAccompany.get(ui_language()),
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        let Ok(editor) = &mut view.editor else { return };
                                        view.message = Some(
                                            editor
                                                .accompany_selection(clip)
                                                .unwrap_or_else(|error| error.to_string())
                                                .into(),
                                        );
                                        cx.notify();
                                    },
                                ))
                            }),
                    )
            }))
            .children(state.more_controls.then_some(extra))
            .children(comments)
            .children({
                #[cfg(target_os = "android")]
                let lane = (!placing && captions)
                    .then(|| self.caption_lane(editor, range, window.rem_size(), key_width, cx));
                #[cfg(not(target_os = "android"))]
                let lane = None::<Div>;
                lane
            })
            .children((!placing).then_some(clip_actions).flatten())
            .children(
                (!placing)
                    .then(|| super::controls::paste_clip_button(editor, playhead, cx))
                    .flatten(),
            )
            .children(automation_actions)
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .w(key_width)
                            .flex_shrink_0()
                            .text_size(label_font)
                            .pt(px(5.))
                            .truncate()
                            .child(Key::InspectorLoop.get(ui_language())),
                    )
                    .child(ruler),
            )
            .children({
                #[cfg(target_os = "android")]
                let ruler = punch_ruler;
                #[cfg(not(target_os = "android"))]
                let ruler = None::<Div>;
                ruler
            })
            .children({
                #[cfg(target_os = "android")]
                let lane = structure_lane;
                #[cfg(not(target_os = "android"))]
                let lane = None::<Div>;
                lane
            })
            .children({
                #[cfg(target_os = "android")]
                let lane = self.project_spectrum_lane(range, key_width, window);
                #[cfg(not(target_os = "android"))]
                let lane = None::<Div>;
                lane
            })
            .children(
                (state.show_harmony || !harmony.keys.is_constant() || !harmony.is_empty()).then(
                    || {
                        harmony_lanes(
                            editor,
                            harmony_window,
                            key_width,
                            state.listen_chords,
                            true,
                            cx,
                        )
                    },
                ),
            )
            .child(div().flex().flex_shrink_0().child(labels).child(lanes));
        div().flex().flex_col().min_h_0().flex_1().child(content)
    }

    #[cfg(target_os = "android")]
    fn punch_ruler(
        range: Range,
        punch: Option<(Ticks, Ticks)>,
        limit: Ticks,
        signatures: SignatureMap,
        label_width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        use auris_i18n::Key;

        let ruler = div()
            .id("punch-ruler")
            .relative()
            .flex_1()
            .h(px(24.))
            .bg(rgb(palette().surface))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| paint_punch(window, area, range, punch, 0.8),
                )
                .absolute()
                .size_full(),
            );
        div()
            .flex()
            .child(
                div()
                    .w(label_width)
                    .flex_shrink_0()
                    .text_size(range.song_font())
                    .line_height(px(20.))
                    .pt(px(2.))
                    .truncate()
                    .child(Key::MenuPunchTitle.get(ui_language())),
            )
            .child(pointer_input(
                ruler,
                cx,
                move |view, area, phase, position, cx| {
                    if view.is_recording() {
                        return;
                    }
                    let tick = range.tick(area, position.x).min(range.end - Ticks(1));
                    let Some(action) = view.arrangement.punch_gesture.update(
                        phase,
                        position.x,
                        tick,
                        limit,
                        &signatures,
                    ) else {
                        return;
                    };
                    match action {
                        RulerAction::Cycle(start, end) if start < end => {
                            view.edit(
                                |editor| editor.edit_punch(|s| s.set_punch_region(start, end)),
                                cx,
                            );
                        }
                        RulerAction::Cycle(_, _) => cx.notify(),
                        action => view.apply_ruler_action(action, cx),
                    }
                },
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn arrangement_lane<'a>(
        tint: u32,
        height: Pixels,
        clips: impl Iterator<Item = ClipRow<'a>>,
        range: Range,
        lines: Rc<[(u32, Ticks)]>,
        region: Option<(Ticks, Ticks)>,
        punch: Option<(Ticks, Ticks)>,
        playhead: Option<Ticks>,
        draft: Option<(Ticks, Ticks)>,
        audio_guide: Option<Ticks>,
        #[cfg(target_os = "android")] spectrum: Option<&Spectrograms>,
        #[cfg(target_os = "android")] rendered: Option<RenderedSpectrum>,
    ) -> Div {
        let color: Hsla = rgb(tint & 0xffffff).into();
        #[cfg(target_os = "android")]
        let status = rendered.as_ref().and_then(RenderedSpectrum::status);
        let lane = div()
            .relative()
            .h(height)
            .flex_shrink_0()
            .w_full()
            .bg(rgb(palette().sunken))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, (), window, _| {
                        paint_timeline(window, area, range, &lines, region, 0.18);
                        #[cfg(target_os = "android")]
                        if let Some(rendered) = &rendered {
                            rendered.paint(
                                window,
                                Bounds {
                                    origin: point(
                                        area.origin.x,
                                        area.origin.y + range.title_height() + CLIP_INSET,
                                    ),
                                    size: size(
                                        area.size.width,
                                        area.size.height - range.title_height() - CLIP_INSET,
                                    ),
                                },
                                range,
                            );
                        }
                        paint_punch(window, area, range, punch, 0.16);
                        if let Some(tick) = playhead {
                            let x = range.x(area, tick);
                            region_tint(
                                window,
                                area,
                                x,
                                x + px(1.),
                                rgb(palette().playhead).into(),
                            );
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
            .children(clips.filter_map(|clip| {
                clip_element(
                    clip,
                    range,
                    color,
                    height,
                    #[cfg(target_os = "android")]
                    spectrum,
                )
            }))
            .children(
                audio_guide
                    .filter(|tick| (range.start..=range.end).contains(tick))
                    .map(|tick| {
                        div()
                            .absolute()
                            .left(relative(range.fraction(tick)))
                            .h_full()
                            .w(px(2.))
                            .bg(rgb(palette().accent))
                    }),
            );
        #[cfg(target_os = "android")]
        let lane = lane.children(status.map(|label| {
            div()
                .absolute()
                .top(range.title_height() + CLIP_INSET)
                .px(px(5.0))
                .text_size(range.title_font)
                .line_height(range.title_height())
                .w_full()
                .truncate()
                .child(label)
        }));
        lane
    }
}

fn clip_element(
    clip: ClipRow<'_>,
    range: Range,
    color: Hsla,
    height: Pixels,
    #[cfg(target_os = "android")] spectrum: Option<&Spectrograms>,
) -> Option<Div> {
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
        rgb(palette().accent).into()
    } else {
        color
    };
    let title_ink = if selected {
        palette().on_accent
    } else {
        super::canvas_ink(title_color)
    };
    let notes = clip.notes.to_vec();
    let glissandi = clip.glissandi.to_vec();
    #[cfg(target_os = "android")]
    let spectrum_enabled = spectrum.is_some();
    #[cfg(not(target_os = "android"))]
    let spectrum_enabled = false;
    #[cfg(target_os = "android")]
    let spectrum_image = spectrum
        .zip(clip.audio.as_ref())
        .and_then(|(cache, audio)| {
            cache
                .source(audio.source)
                .cloned()
                .map(|image| (image, audio.offset_frames, audio.length_frames))
        });
    #[cfg(target_os = "android")]
    let spectrum_loading = spectrum
        .zip(clip.audio.as_ref())
        .is_some_and(|(cache, audio)| audio.peaks.is_some() && cache.source_pending(audio.source));
    let unavailable = clip
        .audio
        .as_ref()
        .is_some_and(|audio| audio.peaks.is_none());
    let preview = clip.audio.as_ref().and_then(|audio| {
        audio
            .peaks
            .map(|peaks| (peaks.clone(), audio.offset_frames, audio.length_frames))
    });
    let fades = clip
        .audio
        .as_ref()
        .map(|audio| (audio.length_frames, audio.fades, audio.curves));
    let mut title = if unavailable {
        format!(
            "{} ({})",
            clip.name,
            Key::MobileMissingAudio.get(ui_language())
        )
    } else {
        clip.name.to_owned()
    };
    if let Some(audio) = &clip.audio
        && audio.gain_db != 0.0
    {
        title.push_str(&format!(" \u{00b7} {:+.1} dB", audio.gain_db));
    }
    let leading = range.fraction(start);
    let drawn_width = range.fraction(start + length) - leading;
    let visible_width = right - left;
    Some(
        div()
            .absolute()
            .left(relative(left))
            .w(relative(visible_width))
            .top(CLIP_INSET)
            .h(height - CLIP_INSET * 2.)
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
                                    a: if muted || spectrum_enabled {
                                        0.08
                                    } else {
                                        0.30
                                    },
                                    ..color
                                },
                            )
                            .corner_radii(Corners::all(radius)),
                        );
                        clip_title_strip(window, full, radius, range.title_height(), title_color);
                        let unit = full.size.width / length.raw() as f32;
                        for (index, (offset, span)) in
                            loop_passes(content_length, length).enumerate()
                        {
                            let visible = Bounds {
                                origin: point(
                                    full.origin.x + unit * offset.raw() as f32,
                                    full.origin.y + range.title_height(),
                                ),
                                size: size(
                                    unit * span.raw() as f32,
                                    full.size.height - range.title_height(),
                                ),
                            };
                            let content = Bounds {
                                origin: visible.origin,
                                size: size(unit * content_length.raw() as f32, visible.size.height),
                            };
                            let mut ink: Hsla = rgb(palette().text).into();
                            ink.a = if index == 0 { 0.90 } else { 0.43 };
                            window.with_content_mask(
                                Some(ContentMask { bounds: visible }),
                                |window| {
                                    #[cfg(target_os = "android")]
                                    if spectrum_enabled {
                                        if let Some((image, offset, frames)) = &spectrum_image {
                                            paint_texture(
                                                window, content, image, *offset, *frames, muted,
                                            );
                                        }
                                        return;
                                    }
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
                                        clip_notes(
                                            window,
                                            content,
                                            &notes,
                                            &glissandi,
                                            content_length,
                                            ink,
                                        );
                                    }
                                },
                            );
                        }
                        if let Some((frames, fade, curves)) = fades {
                            let content_width = unit * content_length.raw() as f32;
                            if frames > 0 {
                                let show_handles =
                                    selected && content_width > AUDIO_HANDLE_MIN_WIDTH;
                                let waveform = Bounds {
                                    origin: point(
                                        full.origin.x,
                                        full.origin.y + range.title_height(),
                                    ),
                                    size: size(
                                        full.size.width,
                                        full.size.height - range.title_height(),
                                    ),
                                };
                                let width = |count| {
                                    f32::from(content_width) * (count as f64 / frames as f64) as f32
                                };
                                clip_fades(
                                    window,
                                    waveform,
                                    (Some(width(fade.0)), Some(width(fade.1))),
                                    curves,
                                    (
                                        Hsla {
                                            a: 0.55,
                                            ..rgb(palette().sunken).into()
                                        },
                                        rgb(palette().text).into(),
                                        show_handles.then(|| rgb(palette().accent).into()),
                                    ),
                                );
                                if !show_handles {
                                    return;
                                }
                                for edge in [waveform.origin.x, waveform.origin.x + content_width] {
                                    let handle_width = px(3.);
                                    let left = edge.clamp(
                                        waveform.origin.x,
                                        waveform.origin.x + waveform.size.width - handle_width,
                                    );
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(
                                                left,
                                                full.origin.y + full.size.height - px(7.),
                                            ),
                                            size: size(handle_width, px(7.)),
                                        },
                                        rgb(palette().accent_text),
                                    ));
                                }
                            }
                        }
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
            .children({
                #[cfg(target_os = "android")]
                let label = spectrum_loading.then(|| {
                    div()
                        .absolute()
                        .top(range.title_height())
                        .px(px(4.))
                        .text_size(range.title_font)
                        .line_height(range.title_height())
                        .w_full()
                        .truncate()
                        .child(auris_i18n::Key::SpectrogramLoading.get(ui_language()))
                });
                #[cfg(not(target_os = "android"))]
                let label = None::<Div>;
                label
            })
            .child(
                div()
                    .relative()
                    .px(px(4.))
                    .text_size(range.title_font)
                    .line_height(range.title_height())
                    .text_color(rgb(title_ink))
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
    // Skip dense subdivisions before iterating, especially in free mode and overview.
    if range.grid > Ticks(1) && range.x(area, range.start + range.grid) - area.origin.x >= px(4.) {
        let mut at = range.start.snap_floor(range.grid);
        while at < range.end {
            if at >= range.start {
                let x = range.x(area, at);
                region_tint(
                    window,
                    area,
                    x,
                    x + px(1.),
                    rgb(palette().grid_subdivision).into(),
                );
            }
            at += range.grid;
        }
    }
    paint_bars_and_loop(window, area, range, lines, region, alpha);
}

// Keep the ruler readable even when the edit grid is much finer than a beat.
fn paint_bars_and_loop(
    window: &mut crate::gpui::Window,
    area: Bounds<Pixels>,
    range: Range,
    lines: &[(u32, Ticks)],
    region: Option<(Ticks, Ticks)>,
    alpha: f32,
) {
    if let Some((start, end)) = region {
        let mut tint: Hsla = rgb(palette().accent).into();
        tint.a = alpha;
        region_tint(window, area, range.x(area, start), range.x(area, end), tint);
    }
    for &(_, tick) in lines {
        let x = range.x(area, tick);
        region_tint(window, area, x, x + px(1.), rgb(palette().grid_bar).into());
    }
}

fn paint_punch(
    window: &mut crate::gpui::Window,
    area: Bounds<Pixels>,
    range: Range,
    punch: Option<(Ticks, Ticks)>,
    alpha: f32,
) {
    if let Some((start, end)) = punch {
        let tint = Hsla {
            a: alpha,
            ..rgb(RECORD_COLOR).into()
        };
        region_tint(window, area, range.x(area, start), range.x(area, end), tint);
    }
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    #[test]
    fn title_scales_without_covering_the_compact_audio_handle_band() {
        for (rem, font) in [(16., 11.), (20., 13.75), (24., 16.), (32., 16.)] {
            let range = Range {
                start: Ticks::ZERO,
                end: Ticks(1920),
                grid: Ticks(120),
                title_font: clip_title_font(px(rem)),
            };
            assert_eq!(range.title_font, px(font));
            assert_eq!(range.song_font(), px((font + 1.).min(16.)));
            assert!(range.song_font() + px(4.) <= px(20.));
            assert!(range.title_height() + CLIP_INSET * 2. + FADE_HANDLE_BAND < LANE_HEIGHT);
        }
    }

    #[test]
    fn caption_double_tap_needs_the_same_line_page_revision_and_nearby_position() {
        let now = std::time::Instant::now();
        let first = CaptionTap {
            start: Ticks(90),
            revision: 1,
            position: point(px(40.), px(20.)),
            time: now,
            range: Range {
                start: Ticks::ZERO,
                end: Ticks(1920),
                grid: Ticks(120),
                title_font: clip_title_font(px(16.)),
            },
        };
        let mut next = CaptionTap {
            time: now + std::time::Duration::from_millis(160),
            ..first
        };
        assert!(next.follows(&first));
        next.start = Ticks(120);
        assert!(!next.follows(&first));
        next.start = first.start;
        next.position.x += px(22.);
        assert!(!next.follows(&first));
        next.position = first.position;
        next.revision += 1;
        assert!(!next.follows(&first));
        next.revision = first.revision;
        next.range.start = Ticks(480);
        assert!(!next.follows(&first));
        next.range = first.range;
        next.time = now + std::time::Duration::from_millis(500);
        assert!(!next.follows(&first));
    }

    #[test]
    fn project_grid_aligns_clip_starts_and_trims_but_not_taps_or_fades() {
        let range = Range {
            start: Ticks(960),
            end: Ticks(1920),
            grid: Ticks(120),
            title_font: clip_title_font(px(16.)),
        };
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(960.), px(80.)),
        };
        let drag = ClipDrag {
            group_revision: None,
            id: ClipId(1),
            source: TrackId(1),
            destination: TrackId(1),
            start: Ticks(1010),
            at: px(100.),
            target: Ticks(1010),
        };
        assert_eq!(range.drag_target(area, drag, px(102.)), Ticks(1010));
        assert_eq!(range.drag_target(area, drag, px(210.)), Ticks(1080));
        assert_eq!(range.snapped_tick(area, px(160.)), Ticks(1080));
        let free = Range {
            grid: Ticks(1),
            ..range
        };
        assert_eq!(free.drag_target(area, drag, px(210.)), Ticks(1120));
        let trim = AudioDrag {
            id: drag.id,
            track: drag.source,
            handle: AudioHandle::TrimStart(drag.start),
            pointer_start: drag.at,
            target: drag.start,
        };
        assert_eq!(trim.target(range, area, px(210.)), Ticks(1080));
        let fade = AudioDrag {
            handle: AudioHandle::FadeIn(drag.start),
            ..trim
        };
        assert_eq!(fade.target(range, area, px(210.)), Ticks(1120));
    }
}
