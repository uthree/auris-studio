//! The right-hand column — ruler, strips, clip lanes — and the snapshots its paint closures are
//! handed.
//!
//! A gpui paint closure captures `'static` and so cannot borrow the app. Everything a frame
//! draws is therefore copied out first, while `self` is still borrowable, into the plain structs
//! at the foot of this file; `super::lane_paint` is what turns one of them into pixels. The
//! element and the snapshot it takes are together here because they are read together: what the
//! closure can see is exactly what was copied out for it a few lines above.
//!
//! The cursor hitboxes are here too, for the same reason — they are built from the same lane
//! list the painter walks, so an arrow promising a grab the button does not deliver would have
//! to be a mistake made twice.

use auris_i18n::Key;
use auris_session::prelude::*;

use gpui::{
    Bounds, IntoElement, MouseButton, MouseDownEvent, Pixels, canvas, div, point, prelude::*, px,
    size,
};

use crate::app::AurisApp;
use crate::theme::Metrics;
use crate::ui::automation;
use crate::ui::paint;
use crate::ui::scrollbars::ScrollPanel;

use super::geometry::{CLIP_INSET, FADE_HANDLE_MIN_WIDTH, edge_zone_rows, loop_band, resize_grab};
use super::lane_paint::{paint_automation, paint_lane};

impl AurisApp {
    /// The right side: ruler plus the clip lanes, all painted on one canvas.
    pub(super) fn render_timeline(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement + use<> {
        self.prune_invalid_automation_lanes();
        let theme = self.theme.clone();
        let view = self.timeline.clone();
        // The bar lines, as stretches of one meter each. Both painters walk them, and a song that
        // never changes meter is one stretch, which is the arithmetic they always did. Two
        // copies because the ruler and the lanes are two canvases, each capturing `'static`.
        let signatures = self.project().signatures.spans();
        let lane_signatures = signatures.clone();
        let playhead = self.playhead_ticks();
        // The whole map, cheaply: the painter draws nothing for a constant-tempo song. Empty when
        // the marks are turned off, which is the whole of hiding them — a painter given nothing
        // draws nothing, and there is no second code path to keep in step with the first.
        let tempo: Vec<TempoPoint> = match self.panels.lanes.tempo {
            true => self.project().tempo_map.points().to_vec(),
            false => Vec::new(),
        };
        let loop_region = self
            .project()
            .loop_region
            .filter(|_| self.project().loop_enabled);
        // Only while it is on. The region is remembered when it is switched off — it is the bar
        // that needed fixing and will need it again — but a wash over the timeline for a switch
        // nothing is obeying is a wash somebody spends a minute trying to get rid of.
        let punch_region = self
            .project()
            .punch_region
            .filter(|_| self.project().punch_enabled);

        let lane_scroll = self.lane_scroll;
        let language = self.language();

        // Everything the paint closure needs, copied out so it does not borrow `self`.
        let automation_rows = self.automation_paint_data();
        let lanes: Vec<LanePaint> = self.lane_paint_data();
        let edge_zones = self.clip_edge_zones(&lanes);
        let peaks = self.waveform_map();
        let band = self.rubber_band(crate::app::BandSurface::Lanes);
        let comment_tags = self.lane_comment_tags(cx);
        // The linter's findings: a wash over each problem and a strip at the foot of its lane
        // that answers the pointer. Painted on the canvas; the strips are elements, so gpui
        // gives them a tooltip and a click without the arrangement tracking a hovered problem.
        let lint_marks = self.lint_marks();
        let painted_marks = lint_marks.clone();
        let return_to_playhead = self.return_to_playhead_chip(playhead, cx);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                // The ruler and the strips under it stop where the lanes' scrollbar starts. They
                // measure the same timeline the lanes do, and the bar is the one thing on this
                // side of the arrangement that is not part of the song.
                div()
                    .flex()
                    .flex_col()
                    .pr(self.scrollbar_width(ScrollPanel::Lanes))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("ruler")
                            .h(Metrics::RULER_HEIGHT)
                            .w_full()
                            .child({
                                let theme = theme.clone();
                                let view = view.clone();
                                let recorded = self.canvas.ruler.clone();
                                canvas(
                                    move |bounds, _, _| recorded.set(Some(bounds)),
                                    move |bounds, _, window, cx| {
                                        paint::clipped(window, bounds, |window| {
                                            paint::ruler(
                                                window,
                                                cx,
                                                bounds,
                                                &view,
                                                &signatures,
                                                &tempo,
                                                &theme,
                                            );
                                            if let Some(region) = loop_region {
                                                paint::loop_region(
                                                    window, bounds, &view, region, &theme,
                                                );
                                            }
                                            if let Some(region) = punch_region {
                                                paint::punch_region(
                                                    window, bounds, &view, region, &theme,
                                                );
                                            }
                                            paint::playhead(
                                                window,
                                                bounds,
                                                bounds.origin.x + view.tick_to_x(playhead),
                                                &theme,
                                            );
                                        });
                                    },
                                )
                                .size_full()
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    this.begin_ruler_drag(event, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                AurisApp::opens_menu(cx, |this, at| {
                                    let x = at.x - this.timeline_origin().x;
                                    let tick = this.snap(this.timeline.x_to_tick(x)).max_zero();
                                    this.ruler_menu(at, tick)
                                }),
                            )
                            // The ruler scrolls the same timeline the lanes below it do. Without this the
                            // wheel was dead over the top twenty pixels of the arrangement and worked two
                            // centimetres lower, which is the kind of thing a user finds by accident.
                            .on_scroll_wheel(cx.listener(
                                |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                    this.scroll_timeline(event, cx);
                                },
                            )),
                    )
                    .when(self.panels.lanes.structure, |this| {
                        this.child(self.render_structure_lane(cx))
                    })
                    .when(self.panels.lanes.harmony_height().is_some(), |this| {
                        this.child(self.render_harmony_lane(cx))
                    })
                    .when(self.panels.lanes.lyrics, |this| {
                        this.child(self.render_lyrics_lane(cx))
                    })
                    .when(self.spectrograms.project_enabled, |this| {
                        this.child(self.render_project_spectrogram(cx))
                    }),
            )
            .child(
                self.scrolling(
                    ScrollPanel::Lanes,
                    div()
                        .id("lanes")
                        .relative()
                        .overflow_hidden()
                        .child({
                            let theme = theme.clone();
                            let view = view.clone();
                            let recorded = self.canvas.lanes.clone();
                            canvas(
                                move |bounds, window, _| {
                                    recorded.set(Some(bounds));
                                    // A hitbox each rather than a hovered-thing on the view: a cursor
                                    // driven from app state would repaint the whole arrangement on
                                    // every pointer move across it, and gpui already knows which
                                    // rectangle the pointer is in.
                                    edge_zones
                                        .iter()
                                        .map(|zone| {
                                            let hitbox = window.insert_hitbox(
                                                Bounds {
                                                    origin: bounds.origin + zone.bounds.origin,
                                                    size: zone.bounds.size,
                                                },
                                                gpui::HitboxBehavior::Normal,
                                            );
                                            (hitbox, zone.looping)
                                        })
                                        .collect::<Vec<_>>()
                                },
                                move |bounds, edges: Vec<(gpui::Hitbox, bool)>, window, cx| {
                                    // Nothing on screen said the edges could be taken hold of, so the
                                    // only way to find out was to try. The arrow says it now.
                                    for (edge, _) in &edges {
                                        window.set_cursor_style(
                                            gpui::CursorStyle::ResizeLeftRight,
                                            edge,
                                        );
                                    }
                                    // The platform has no loop cursor, and both halves of a clip's
                                    // end show the same arrow — so the half that repeats says so
                                    // beside the pointer with the loop mark the transport's cycle
                                    // button wears.
                                    let loop_hover = edges
                                        .iter()
                                        .find(|(edge, looping)| *looping && edge.is_hovered(window))
                                        .map(|(edge, _)| edge.bounds);
                                    paint::clipped(window, bounds, |window| {
                                        let corner = atelier::Theme::concentric(
                                            theme.atelier.shape.radius_md,
                                            px(1.0),
                                        );
                                        paint::rect_with_corners(
                                            window,
                                            bounds,
                                            gpui::Corners {
                                                top_left: px(0.0),
                                                top_right: px(0.0),
                                                bottom_right: corner,
                                                bottom_left: px(0.0),
                                            },
                                            theme.surface_sunken,
                                        );
                                        paint::time_grid(
                                            window,
                                            bounds,
                                            &view,
                                            &lane_signatures,
                                            &theme,
                                        );
                                        if let Some(region) = loop_region {
                                            paint::loop_region(
                                                window, bounds, &view, region, &theme,
                                            );
                                        }
                                        if let Some(region) = punch_region {
                                            paint::punch_region(
                                                window, bounds, &view, region, &theme,
                                            );
                                        }

                                        // Every row is painted and the mask throws away what is off
                                        // the top or the bottom. A project is tens of tracks, not
                                        // thousands, so culling would cost more to read than to run.
                                        //
                                        // Each row is placed by the top it was given rather than by
                                        // adding up what came before it, so the clips and the curves
                                        // cannot walk apart from each other or from the hit tests.
                                        let top_of =
                                            |top: Pixels| bounds.origin.y - lane_scroll + top;
                                        for lane in &lanes {
                                            let lane_bounds = Bounds {
                                                origin: point(bounds.origin.x, top_of(lane.top)),
                                                size: size(bounds.size.width, px(lane.height)),
                                            };
                                            paint_lane(
                                                window,
                                                cx,
                                                lane_bounds,
                                                lane,
                                                &peaks,
                                                &view,
                                                &theme,
                                                language,
                                            );
                                            paint::hline(
                                                window,
                                                bounds,
                                                lane_bounds.origin.y + lane_bounds.size.height,
                                                theme.border_subtle,
                                            );
                                        }
                                        for row in &automation_rows {
                                            let row_bounds = Bounds {
                                                origin: point(bounds.origin.x, top_of(row.top)),
                                                size: size(
                                                    bounds.size.width,
                                                    crate::ui::automation::ROW_HEIGHT,
                                                ),
                                            };
                                            paint_automation(
                                                window, cx, row_bounds, row, &view, &theme,
                                            );
                                            paint::hline(
                                                window,
                                                bounds,
                                                row_bounds.origin.y + row_bounds.size.height,
                                                theme.border_subtle,
                                            );
                                        }

                                        for mark in &painted_marks {
                                            let colour = crate::ui::lint::severity_colour(
                                                mark.severity,
                                                &theme,
                                            );
                                            let top = top_of(mark.top);
                                            let x = bounds.origin.x + mark.left;
                                            let wash = match (mark.focused, mark.mix) {
                                                (true, _) => 0.22,
                                                (false, true) => 0.06,
                                                (false, false) => 0.12,
                                            };
                                            paint::rect(
                                                window,
                                                Bounds {
                                                    origin: point(x, top),
                                                    size: size(mark.width, mark.height),
                                                },
                                                colour.opacity(wash),
                                            );
                                            let strip_top = if mark.mix {
                                                top
                                            } else {
                                                top + mark.height - crate::ui::lint::MARK_STRIP
                                            };
                                            paint::rect(
                                                window,
                                                Bounds {
                                                    origin: point(x, strip_top),
                                                    size: size(
                                                        mark.width,
                                                        crate::ui::lint::MARK_STRIP,
                                                    ),
                                                },
                                                colour.opacity(0.85),
                                            );
                                        }
                                        paint::playhead(
                                            window,
                                            bounds,
                                            bounds.origin.x + view.tick_to_x(playhead),
                                            &theme,
                                        );
                                        if let Some(band) = band {
                                            paint::selection_band(window, band, &theme);
                                        }
                                        if let Some(zone) = loop_hover {
                                            paint::loop_handle_mark(window, cx, zone, &theme);
                                        }
                                    });
                                },
                            )
                            .size_full()
                        })
                        .children(lint_marks.into_iter().enumerate().map(|(index, mark)| {
                            let strip_top = if mark.mix {
                                mark.top
                            } else {
                                mark.top + mark.height - crate::ui::lint::MARK_STRIP
                            } - lane_scroll;
                            let id = mark.id.clone();
                            div()
                                .id(("lint-mark", index))
                                .debug_selector(move || format!("lint-mark-{index}"))
                                .absolute()
                                .left(mark.left)
                                .top(strip_top)
                                .w(mark.width)
                                .h(crate::ui::lint::MARK_STRIP)
                                .cursor_pointer()
                                .tooltip(crate::ui::tooltip::text_tip(mark.message.clone()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    AurisApp::opens_menu(cx, move |this, at| {
                                        this.lint_menu(at, &id)
                                    }),
                                )
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                // A control over the lanes (the return-to-playhead button)
                                // took the press and its focus first; it is not a sweep.
                                if window.default_prevented() {
                                    return;
                                }
                                this.begin_lane_drag(event, cx);
                            }),
                        )
                        // Over the canvas, so a press on a comment reaches the comment first.
                        .children(comment_tags)
                        .children(return_to_playhead)
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                this.open_lane_menu(event, cx);
                            }),
                        )
                        .on_scroll_wheel(cx.listener(
                            |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                this.scroll_timeline(event, cx);
                            },
                        )),
                    cx,
                ),
            )
            .child(
                div()
                    .pr(self.scrollbar_width(ScrollPanel::Lanes))
                    .child(self.time_scrollbar(ScrollPanel::ArrangementTime, cx)),
            )
    }

    /// While a scroll has taken the view away from a rolling playhead, Atelier's
    /// [`atelier::BackToPlayhead`] in the corner the playhead went out of, which takes the view
    /// back to it.
    fn return_to_playhead_chip(
        &self,
        playhead: Ticks,
        cx: &mut gpui::Context<Self>,
    ) -> Option<atelier::BackToPlayhead> {
        if !self.is_playing() {
            return None;
        }
        let side =
            self.timeline
                .playhead_side(&self.playhead_follow, playhead, self.arrangement_width)?;
        Some(
            atelier::BackToPlayhead::new("return-to-playhead", side)
                .label(self.t(Key::CmdRevealPlayhead))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reveal_playhead();
                    cx.notify();
                })),
        )
    }

    /// Removes open rows whose parameter disappeared with a plugin or track edit.
    fn prune_invalid_automation_lanes(&mut self) {
        let open: Vec<(TrackId, ParamTarget)> = self
            .automation_lanes
            .iter()
            .map(|(track, target)| (*track, *target))
            .collect();
        let invalid = invalid_automation_tracks(&open, |target| {
            self.session.descriptor_for(target).is_some()
        });
        for track in invalid {
            self.automation_lanes.remove(&track);
        }
    }

    /// Where the pointer would take hold of a clip's edge, relative to the lanes canvas.
    ///
    /// The cursor and the press have to agree about this. An arrow promising a grab the button
    /// does not deliver is worse than no arrow at all, so both are built from the same three
    /// numbers: [`resize_grab`] off the clip's drawn width, the lane it sits in, and the band an
    /// audio clip gives to its fade handles.
    ///
    /// Only the *inner* half of each grab zone is offered. [`Self::begin_lane_drag`] reaches the
    /// resize check only once [`Self::clip_at`] has found a clip under the pointer's tick, so the
    /// half hanging past the edge is a zone no press can ever land in.
    fn clip_edge_zones(&self, lanes: &[LanePaint]) -> Vec<EdgeZone> {
        let mut zones = Vec::new();
        for lane in lanes.iter().filter(|lane| !lane.borrowed) {
            let lane_top = lane.top - self.lane_scroll;
            let height = px(lane.height);
            for clip in &lane.clips {
                let left = self.timeline.tick_to_x(clip.start);
                let right = self.timeline.tick_to_x(clip.start + clip.length);
                let looped = self.timeline.tick_to_x(clip.start + clip.sounding_length());
                let grab = px(resize_grab(right - left));
                if grab <= px(0.0) {
                    continue;
                }
                let top = lane_top + CLIP_INSET;
                let bottom = lane_top + height - CLIP_INSET;
                // An audio clip wide enough to draw its fade handles gives them the band under
                // its name bar, and a press there takes a fade rather than the edge.
                let fades = matches!(clip.content, ClipContent::Waveform { .. })
                    && f32::from(right - left) > FADE_HANDLE_MIN_WIDTH;
                let band = top + loop_band(bottom - top);
                let resize = |bounds| EdgeZone {
                    bounds,
                    looping: false,
                };
                zones.extend(
                    edge_zone_rows(left, grab, top, bottom, fades)
                        .into_iter()
                        .map(resize),
                );
                // The loop edge is the upper half of the far end of the repeats. On an unlooped
                // clip that is the same place the resize edge is, which then keeps only the lower
                // half — the split that lets a clip nobody has looped yet offer both gestures.
                let unlooped = looped == right;
                let resize_top = if unlooped { band } else { top };
                zones.extend(
                    edge_zone_rows(right - grab, grab, resize_top, bottom, fades && !unlooped)
                        .into_iter()
                        .map(resize),
                );
                zones.extend(
                    edge_zone_rows(looped - grab, grab, top, band, fades && unlooped)
                        .into_iter()
                        .map(|bounds| EdgeZone {
                            bounds,
                            looping: true,
                        }),
                );
            }
        }
        zones
    }

    /// Snapshot of what each automation row draws, taken while `self` is still borrowable.
    ///
    /// `&mut self` because a plugin parameter's descriptor comes out of a cache the session fills
    /// on demand; the mixer's own controls need none, but the row is meant to widen to everything
    /// [`ParamTarget`] can name and taking the borrow now costs nothing.
    fn automation_paint_data(&mut self) -> Vec<AutomationPaint> {
        let rows = self.lane_rows();
        let mut painted = Vec::new();
        for row in rows {
            let Some(target) = row.target() else {
                continue;
            };
            let Some(descriptor) = self.session.descriptor_for(target) else {
                continue;
            };
            let color = self
                .project()
                .track(row.track)
                .map(|track| self.theme.track_color(track.color.0))
                .unwrap_or(self.theme.accent);
            painted.push(AutomationPaint {
                top: row.top,
                name: self.param_label(&descriptor.name),
                color,
                range: (descriptor.min, descriptor.max),
                lane: self.session.automation().lane(target).cloned(),
                resting: self.session.param_value(target, &descriptor),
            });
        }
        painted
    }

    /// Snapshot of what each lane draws, taken while `self` is still borrowable.
    fn lane_paint_data(&self) -> Vec<LanePaint> {
        let tops: Vec<Pixels> = self
            .lane_rows()
            .iter()
            .filter(|row| matches!(row.kind, automation::RowKind::Clips))
            .map(|row| row.top)
            .collect();
        self.project()
            .tracks
            .iter()
            .zip(tops)
            .map(|(track, top)| {
                let color = self.theme.track_color(track.color.0);
                // A layer has no clips of its own; its lane shows its source's, shaped the way
                // the layer plays them, as a ghost nothing can grab.
                let borrowed = track.kind.layer().is_some();
                let clips = match &track.kind {
                    TrackKind::Instrument(_) if borrowed => self
                        .project()
                        .played_clips(track)
                        .map(|played| {
                            played
                                .clips
                                .iter()
                                .map(|clip| ClipPaint {
                                    id: clip.id,
                                    name: clip.name.clone(),
                                    start: clip.start,
                                    length: clip.length,
                                    loop_end: clip.loop_end,
                                    muted: true,
                                    generated: false,
                                    follows: None,
                                    content: match played.shape {
                                        Some(shape) if !shape.is_identity() => ClipContent::Notes {
                                            notes: shape.apply(clip.source_notes()),
                                            glissandi: Vec::new(),
                                        },
                                        _ => ClipContent::Notes {
                                            notes: clip.notes.clone(),
                                            glissandi: clip.glissandi.clone(),
                                        },
                                    },
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    TrackKind::Instrument(_) | TrackKind::Drum(_) | TrackKind::Singer(_) => track
                        .kind
                        .note_clips()
                        .expect("the arm holds notes")
                        .iter()
                        .map(|clip| ClipPaint {
                            id: clip.id,
                            name: clip.name.clone(),
                            start: clip.start,
                            length: clip.length,
                            loop_end: clip.loop_end,
                            muted: clip.muted,
                            generated: clip.is_generated(),
                            // Notes are written against the bars already; there is nothing for
                            // them to follow and no stretch to report.
                            follows: None,
                            content: ClipContent::Notes {
                                notes: clip.notes.clone(),
                                glissandi: clip.glissandi.clone(),
                            },
                        })
                        .collect(),
                    TrackKind::Audio(inner) => inner
                        .clips
                        .iter()
                        .map(|clip| {
                            let length = self.audio_clip_length_ticks(clip);
                            ClipPaint {
                                id: clip.id,
                                name: clip.name.clone(),
                                start: clip.start,
                                length,
                                loop_end: clip.loop_end,
                                muted: clip.muted,
                                // Audio is recorded or imported; nothing writes it.
                                generated: false,
                                follows: clip
                                    .is_following()
                                    .then(|| clip.stretch_in(&self.project().tempo_map)),
                                content: ClipContent::Waveform {
                                    source: clip.source,
                                    spectrum: self.spectrograms.get(clip.source, &self.session),
                                    spectrum_complete: self
                                        .spectrograms
                                        .is_complete(clip.source, &self.session),
                                    offset_frames: clip.offset_frames,
                                    length_frames: clip.length_frames,
                                    gain_db: clip.gain_db,
                                    fade_in_frames: clip.fade_in_frames,
                                    fade_out_frames: clip.fade_out_frames,
                                    fade_in_curve: clip.fade_in_curve,
                                    fade_out_curve: clip.fade_out_curve,
                                },
                            }
                        })
                        .collect(),
                    // A bus is a mixing point rather than a place material sits. Its lane stays
                    // in the arrangement — the track list and the mixer have to agree on what is
                    // where — and stays empty, because there is nothing on it to draw.
                    TrackKind::Bus => Vec::new(),
                };
                LanePaint {
                    top,
                    height: track.height,
                    spectrogram: self.spectrogram_tracks.contains(&track.id),
                    rendered_spectrum: (self.spectrogram_tracks.contains(&track.id)
                        && track.kind.as_audio().is_none())
                    .then(|| self.rendered_spectrum_paint(Some(track.id))),
                    color,
                    clips,
                    borrowed,
                    selected: self.selected_clip_ids(),
                }
            })
            .collect()
    }
}

fn invalid_automation_tracks(
    open: &[(TrackId, ParamTarget)],
    mut valid: impl FnMut(ParamTarget) -> bool,
) -> Vec<TrackId> {
    open.iter()
        .filter_map(|(track, target)| (!valid(*target)).then_some(*track))
        .collect()
}

/// What one lane draws.
pub(super) struct LanePaint {
    /// Top of the row in the lane column's own coordinates, from [`AurisApp::lane_rows`].
    ///
    /// Carried rather than accumulated by whoever is walking the list: an automation row between
    /// two tracks makes "add up the heights so far" wrong in a way that is invisible until a
    /// press lands on the clip above the one it looks like.
    top: Pixels,
    height: f32,
    pub(super) color: gpui::Hsla,
    pub(super) spectrogram: bool,
    pub(super) rendered_spectrum: Option<crate::ui::spectrogram::RenderedSpectrumPaint>,
    pub(super) clips: Vec<ClipPaint>,
    /// The clips are a layer's source's, drawn as a ghost: never selected, never grabbed.
    pub(super) borrowed: bool,
    /// Every selected clip, so a rubber band can light up more than one at a time.
    pub(super) selected: std::collections::BTreeSet<ClipId>,
}

/// What one automation row draws.
pub(super) struct AutomationPaint {
    /// Top of the row in the lane column's own coordinates.
    top: Pixels,
    /// The parameter's name, in the interface language.
    pub(super) name: String,
    /// The track's colour, so a curve is matched to its track at a glance.
    pub(super) color: gpui::Hsla,
    /// Lowest and highest the parameter goes, which is what the row's height spans.
    pub(super) range: (f32, f32),
    /// The curve, or `None` while the parameter has no lane yet.
    pub(super) lane: Option<AutomationLane>,
    /// Where the parameter sits with no lane driving it, so an empty row still shows the value a
    /// first point would be written near rather than an empty box.
    pub(super) resting: f32,
}

/// Waveform peaks keyed by audio source, shared by every lane in a frame.
pub(super) type PeakMap = crate::app::WaveformMap;

pub(super) struct ClipPaint {
    pub(super) id: ClipId,
    pub(super) name: String,
    pub(super) start: Ticks,
    /// How long one pass is: the clip's own content, repeats not counted.
    pub(super) length: Ticks,
    /// How far the content repeats, from the clip's start. See [`loop_passes`].
    pub(super) loop_end: Ticks,
    pub(super) muted: bool,
    /// Written by the composer rather than played, which the clip says on its own face.
    pub(super) generated: bool,
    /// How far the audio is stretched, for a clip that follows the tempo.
    ///
    /// `None` for one that does not, which is what the badge's absence means. The *number* is
    /// carried rather than a flag, because a clip following at 100 % and one stretched half again
    /// are two different things to know about a mix, and only one of them is being processed.
    pub(super) follows: Option<f64>,
    pub(super) content: ClipContent,
}

impl ClipPaint {
    /// How far the clip reaches on the timeline, repeats included.
    pub(super) fn sounding_length(&self) -> Ticks {
        sounding_length(self.length, self.loop_end)
    }
}

pub(super) enum ClipContent {
    Notes {
        notes: Vec<Note>,
        glissandi: Vec<Glissando>,
    },
    Waveform {
        source: SourceId,
        spectrum: Option<std::sync::Arc<crate::ui::spectrogram::SpectrogramImage>>,
        spectrum_complete: bool,
        offset_frames: u64,
        length_frames: u64,
        gain_db: f32,
        fade_in_frames: u64,
        fade_out_frames: u64,
        fade_in_curve: FadeCurve,
        fade_out_curve: FadeCurve,
    },
}

/// One rectangle of a clip's edge that the pointer can take hold of, and which gesture it is.
pub(super) struct EdgeZone {
    /// Where, relative to the lanes canvas.
    pub(super) bounds: Bounds<Pixels>,
    /// `true` for the upper half of the far end, which repeats the clip rather than resizing it.
    pub(super) looping: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_automation_rows_are_identified_for_pruning() {
        let first = TrackId(1);
        let second = TrackId(2);
        let open = [
            (first, ParamTarget::TrackGain(first)),
            (second, ParamTarget::TrackGain(second)),
        ];
        assert_eq!(
            invalid_automation_tracks(&open, |target| target == ParamTarget::TrackGain(first)),
            [second]
        );
    }
}
