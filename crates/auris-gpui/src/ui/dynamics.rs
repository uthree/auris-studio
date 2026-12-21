//! Piano-roll dynamic marking strip: point markings (`ppp`..`fff`, `sfz`, `fp`) and hairpins
//! (`<` crescendo, `>` decrescendo), aligned with the roll timeline and rendered through the
//! clip's non-destructive [`PerformanceKind::Dynamics`] stage.

use auris_i18n::{Key, Language};
use auris_session::prelude::*;
use gpui::{
    AnyElement, Bounds, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder,
    Pixels, Point, SharedString, Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::app::{AurisApp, Drag};
use crate::theme::{Metrics, Theme};
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::paint;
use crate::ui::timeline::TimelineView;

/// Height of the dynamic marking strip directly beneath the piano-roll ruler.
pub(crate) const DYNAMICS_STRIP_HEIGHT: Pixels = px(24.0);

/// Default hairpin span (two bars in 4/4, clamped to the remaining clip length).
const DEFAULT_HAIRPIN_TICKS: Ticks = Ticks(crate::ui::dynamics::TICKS_PER_QUARTER_I64 * 4);
const TICKS_PER_QUARTER_I64: i64 = TICKS_PER_QUARTER;

/// Width of each hairpin resize grab zone.
const HAIRPIN_HANDLE_WIDTH: Pixels = px(7.0);

/// Minimum hairpin span when resizing.
const MIN_HAIRPIN_SPAN: Ticks = Ticks(TICKS_PER_QUARTER / 4);

/// Which part of a dynamic marking a drag gesture is moving.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DynamicDragEdge {
    /// Moves a point mark, or slides a hairpin preserving its duration.
    Move,
    /// Resizes a hairpin's start edge.
    Start,
    /// Resizes a hairpin's end edge.
    End,
}

/// Colour accent for a dynamic marking according to its musical intensity.
fn mark_accent(kind: DynamicKind, theme: &Theme) -> gpui::Hsla {
    match kind {
        DynamicKind::Level {
            level: DynamicLevel::Ppp | DynamicLevel::Pp | DynamicLevel::P,
        } => theme.atelier.colors.info,
        DynamicKind::Level {
            level: DynamicLevel::Mp | DynamicLevel::Mf,
        } => theme.text,
        DynamicKind::Level {
            level: DynamicLevel::F | DynamicLevel::Ff | DynamicLevel::Fff,
        }
        | DynamicKind::Sforzando
        | DynamicKind::FortePiano => theme.warning,
        DynamicKind::Crescendo { .. } => theme.accent,
        DynamicKind::Decrescendo { .. } => theme.atelier.colors.info,
    }
}

/// Human-readable hover description for one marking.
fn mark_tooltip(mark: &DynamicMark, language: Language) -> String {
    match (mark.kind, language) {
        (DynamicKind::Level { level }, Language::Japanese) => format!(
            "{}（強弱記号）— ドラッグで移動、右クリックで変更・削除",
            level.label()
        ),
        (DynamicKind::Level { level }, Language::English) => format!(
            "{} (dynamic level) — drag to move, right-click to change or remove",
            level.label()
        ),
        (DynamicKind::Sforzando, Language::Japanese) => {
            "sfz（スフォルツァンド：1拍のみ強いアクセント）— ドラッグで移動、右クリックで変更・削除"
                .into()
        }
        (DynamicKind::Sforzando, Language::English) => {
            "sfz (sforzando: sharp single-attack accent) — drag to move, right-click to change or remove"
                .into()
        }
        (DynamicKind::FortePiano, Language::Japanese) => {
            "fp（フォルテピアノ：強く弾いて直後に弱く）— ドラッグで移動、右クリックで変更・削除"
                .into()
        }
        (DynamicKind::FortePiano, Language::English) => {
            "fp (forte-piano: strong attack dropping to piano) — drag to move, right-click to change or remove"
                .into()
        }
        (DynamicKind::Crescendo { target, .. }, Language::Japanese) => match target {
            Some(lvl) => format!(
                "クレッシェンド (< → {}) — 両端ドラッグで伸縮、中央ドラッグで移動、右クリックで編集",
                lvl.label()
            ),
            None => "クレッシェンド (<) — 両端ドラッグで伸縮、中央ドラッグで移動、右クリックで編集"
                .into(),
        },
        (DynamicKind::Crescendo { target, .. }, Language::English) => match target {
            Some(lvl) => format!(
                "Crescendo (< to {}) — drag edges to resize, body to move, right-click to edit",
                lvl.label()
            ),
            None => "Crescendo (<) — drag edges to resize, body to move, right-click to edit".into(),
        },
        (DynamicKind::Decrescendo { target, .. }, Language::Japanese) => match target {
            Some(lvl) => format!(
                "デクレッシェンド (> → {}) — 両端ドラッグで伸縮、中央ドラッグで移動、右クリックで編集",
                lvl.label()
            ),
            None => {
                "デクレッシェンド (>) — 両端ドラッグで伸縮、中央ドラッグで移動、右クリックで編集"
                    .into()
            }
        },
        (DynamicKind::Decrescendo { target, .. }, Language::English) => match target {
            Some(lvl) => format!(
                "Decrescendo (> to {}) — drag edges to resize, body to move, right-click to edit",
                lvl.label()
            ),
            None => {
                "Decrescendo (>) — drag edges to resize, body to move, right-click to edit".into()
            }
        },
    }
}

/// Computes the next [`DynamicMark`] state during a horizontal drag.
pub(crate) fn dragged_dynamic_mark(
    mark: DynamicMark,
    edge: DynamicDragEdge,
    target_rel: Ticks,
    grab_offset: Ticks,
    clip_length: Ticks,
) -> DynamicMark {
    let clip_length = clip_length.max(MIN_HAIRPIN_SPAN);
    match mark.kind {
        DynamicKind::Crescendo { end, target } => match edge {
            DynamicDragEdge::Move => {
                let span = (end - mark.at).max(MIN_HAIRPIN_SPAN);
                let max_start = (clip_length - span).max_zero();
                let start = (target_rel - grab_offset).max_zero().min(max_start);
                DynamicMark::new(
                    mark.id,
                    start,
                    DynamicKind::Crescendo {
                        end: (start + span).min(clip_length).max(start + Ticks(1)),
                        target,
                    },
                )
            }
            DynamicDragEdge::Start => {
                let max_start = (end - MIN_HAIRPIN_SPAN).max_zero();
                let start = target_rel.max_zero().min(max_start);
                DynamicMark::new(mark.id, start, DynamicKind::Crescendo { end, target })
            }
            DynamicDragEdge::End => {
                let min_end = (mark.at + MIN_HAIRPIN_SPAN).min(clip_length);
                let new_end = target_rel
                    .max(min_end)
                    .min(clip_length)
                    .max(mark.at + Ticks(1));
                DynamicMark::new(
                    mark.id,
                    mark.at,
                    DynamicKind::Crescendo {
                        end: new_end,
                        target,
                    },
                )
            }
        },
        DynamicKind::Decrescendo { end, target } => match edge {
            DynamicDragEdge::Move => {
                let span = (end - mark.at).max(MIN_HAIRPIN_SPAN);
                let max_start = (clip_length - span).max_zero();
                let start = (target_rel - grab_offset).max_zero().min(max_start);
                DynamicMark::new(
                    mark.id,
                    start,
                    DynamicKind::Decrescendo {
                        end: (start + span).min(clip_length).max(start + Ticks(1)),
                        target,
                    },
                )
            }
            DynamicDragEdge::Start => {
                let max_start = (end - MIN_HAIRPIN_SPAN).max_zero();
                let start = target_rel.max_zero().min(max_start);
                DynamicMark::new(mark.id, start, DynamicKind::Decrescendo { end, target })
            }
            DynamicDragEdge::End => {
                let min_end = (mark.at + MIN_HAIRPIN_SPAN).min(clip_length);
                let new_end = target_rel
                    .max(min_end)
                    .min(clip_length)
                    .max(mark.at + Ticks(1));
                DynamicMark::new(
                    mark.id,
                    mark.at,
                    DynamicKind::Decrescendo {
                        end: new_end,
                        target,
                    },
                )
            }
        },
        other => {
            let at = (target_rel - grab_offset).max_zero().min(clip_length);
            DynamicMark::new(mark.id, at, other)
        }
    }
}

/// Paints the strip background (clip extent, hairpins, playhead).
#[allow(clippy::too_many_arguments)]
fn paint_dynamics_background(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    view: &TimelineView,
    clip_start: Ticks,
    clip_length: Ticks,
    marks: &[DynamicMark],
    playhead: Ticks,
    theme: &Theme,
) {
    let x_for = |tick: Ticks| bounds.origin.x + view.tick_to_x(tick);
    let clip_left = x_for(clip_start).max(bounds.origin.x);
    let clip_right = x_for(clip_start + clip_length).min(bounds.right());
    if clip_right > clip_left {
        window.paint_quad(fill(
            Bounds {
                origin: point(clip_left, bounds.origin.y),
                size: size(clip_right - clip_left, bounds.size.height),
            },
            theme.surface.opacity(0.45),
        ));
    }

    let cy = bounds.origin.y + bounds.size.height * 0.5;
    let half_h = px(6.5);
    for mark in marks {
        let (is_cresc, end) = match mark.kind {
            DynamicKind::Crescendo { end, .. } => (true, end),
            DynamicKind::Decrescendo { end, .. } => (false, end),
            _ => continue,
        };
        let x0 = x_for(clip_start + mark.at);
        let x1 = x_for(clip_start + end);
        if x1 <= bounds.origin.x || x0 >= bounds.right() || x1 <= x0 + px(2.0) {
            continue;
        }
        let color = mark_accent(mark.kind, theme);
        window.paint_quad(fill(
            Bounds {
                origin: point(x0, bounds.origin.y + px(3.0)),
                size: size((x1 - x0).max(px(1.0)), bounds.size.height - px(6.0)),
            },
            color.opacity(0.10),
        ));
        let mut path = PathBuilder::stroke(px(1.5));
        if is_cresc {
            // `<`: apex on the left, open on the right.
            path.move_to(point(x1, cy - half_h));
            path.line_to(point(x0, cy));
            path.line_to(point(x1, cy + half_h));
        } else {
            // `>`: open on the left, apex on the right.
            path.move_to(point(x0, cy - half_h));
            path.line_to(point(x1, cy));
            path.line_to(point(x0, cy + half_h));
        }
        if let Ok(built) = path.build() {
            window.paint_path(built, color);
        }
    }

    paint::playhead(
        window,
        bounds,
        bounds.origin.x + view.tick_to_x(playhead),
        theme,
    );
}

impl AurisApp {
    /// Renders the thin dynamic marking strip directly below the piano-roll ruler.
    pub(crate) fn render_dynamics_strip(
        &self,
        clip_id: ClipId,
        clip_start: Ticks,
        clip_length: Ticks,
        marks: Vec<DynamicMark>,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let view = self.roll_timeline.clone();
        let playhead = self.playhead_ticks();
        let language = self.language();

        let strip_tip = match language {
            Language::Japanese => {
                "強弱記号レーン — クリックまたは右クリックで pp〜ff・sfz・fp・クレッシェンド (<) / デクレッシェンド (>) を配置します。"
            }
            Language::English => {
                "Dynamics strip — click or right-click to place pp..ff, sfz, fp, or crescendo (<) / decrescendo (>) hairpins."
            }
        };

        let overlays: Vec<AnyElement> = marks
            .iter()
            .map(|mark| {
                let mark = *mark;
                let id = mark.id;
                let selector = format!("dyn-mark-{}", id.0);
                let accent = mark_accent(mark.kind, &theme);
                let tip = mark_tooltip(&mark, language);

                if let Some(end) = mark.kind.end_tick() {
                    let left = view.tick_to_x(clip_start + mark.at);
                    let width = (view.tick_to_x(clip_start + end) - left).max(px(16.0));
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .absolute()
                        .left(left)
                        .top(px(2.0))
                        .w(width)
                        .h(DYNAMICS_STRIP_HEIGHT - px(4.0))
                        .flex()
                        .items_center()
                        .tooltip(crate::ui::tooltip::text_tip(tip))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let menu = this.dynamic_mark_menu(event.position, clip_id, id);
                                this.open_menu(menu);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("dyn-start-{}", id.0)))
                                .w(HAIRPIN_HANDLE_WIDTH)
                                .h_full()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.press_dynamic_mark(
                                            clip_id,
                                            id,
                                            DynamicDragEdge::Start,
                                            event,
                                        );
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("dyn-body-{}", id.0)))
                                .flex_1()
                                .h_full()
                                .cursor(CursorStyle::PointingHand)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.press_dynamic_mark(
                                            clip_id,
                                            id,
                                            DynamicDragEdge::Move,
                                            event,
                                        );
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("dyn-end-{}", id.0)))
                                .w(HAIRPIN_HANDLE_WIDTH)
                                .h_full()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.press_dynamic_mark(
                                            clip_id,
                                            id,
                                            DynamicDragEdge::End,
                                            event,
                                        );
                                        cx.notify();
                                    }),
                                ),
                        )
                        .into_any_element()
                } else {
                    let left = view.tick_to_x(clip_start + mark.at) - px(10.0);
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .absolute()
                        .left(left)
                        .top(px(3.0))
                        .h(DYNAMICS_STRIP_HEIGHT - px(6.0))
                        .px(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(Metrics::RADIUS_XS)
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(accent.opacity(0.65))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .italic()
                        .text_color(accent)
                        .cursor(CursorStyle::PointingHand)
                        .hover(|style| style.bg(theme.surface_hover))
                        .tooltip(crate::ui::tooltip::text_tip(tip))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.press_dynamic_mark(clip_id, id, DynamicDragEdge::Move, event);
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let menu = this.dynamic_mark_menu(event.position, clip_id, id);
                                this.open_menu(menu);
                                cx.notify();
                            }),
                        )
                        .child(mark.kind.label())
                        .into_any_element()
                }
            })
            .collect();

        let marks_for_paint = marks;
        let theme_for_paint = theme.clone();
        let view_for_paint = view;

        div()
            .flex()
            .flex_shrink_0()
            .h(DYNAMICS_STRIP_HEIGHT)
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.surface_sunken)
            .child(
                div()
                    .id("roll-dynamics-header")
                    .w(Metrics::KEYBOARD_WIDTH)
                    .flex_shrink_0()
                    .h_full()
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .bg(theme.surface_raised)
                    .border_r_1()
                    .border_color(theme.border)
                    .text_size(px(10.0))
                    .italic()
                    .text_color(theme.text_muted)
                    .tooltip(crate::ui::tooltip::text_tip(strip_tip))
                    .child(self.t(Key::DynamicsStripLabel)),
            )
            .child(
                div()
                    .id("roll-dynamics")
                    .debug_selector(|| "roll-dynamics".into())
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .cursor(CursorStyle::PointingHand)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_add_dynamic_menu(clip_id, event);
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_add_dynamic_menu(clip_id, event);
                            cx.notify();
                        }),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                paint::clipped(window, bounds, |window| {
                                    paint_dynamics_background(
                                        window,
                                        bounds,
                                        &view_for_paint,
                                        clip_start,
                                        clip_length,
                                        &marks_for_paint,
                                        playhead,
                                        &theme_for_paint,
                                    );
                                });
                            },
                        )
                        .size_full(),
                    )
                    .children(overlays),
            )
            .into_any_element()
    }

    /// Starts dragging a dynamic marking (point move or hairpin move/resize).
    fn press_dynamic_mark(
        &mut self,
        clip: ClipId,
        id: DynamicMarkId,
        edge: DynamicDragEdge,
        event: &MouseDownEvent,
    ) {
        let Some(target) = self.session.midi_clip(clip) else {
            return;
        };
        let Some(mark) = target.dynamics.iter().find(|m| m.id == id).copied() else {
            return;
        };
        let pointer = self
            .roll_timeline
            .x_to_tick(event.position.x - self.roll_origin().x);
        let rel = (pointer - target.start).max_zero();
        let grab_offset = match edge {
            DynamicDragEdge::Move => (rel - mark.at).max_zero(),
            DynamicDragEdge::Start | DynamicDragEdge::End => Ticks::ZERO,
        };
        self.begin_drag(Drag::DynamicMark {
            clip,
            id,
            edge,
            grab_offset,
        });
    }

    /// Updates a dynamic marking as the pointer drags horizontally across the strip.
    pub(crate) fn drag_dynamic_mark(
        &mut self,
        clip: ClipId,
        id: DynamicMarkId,
        edge: DynamicDragEdge,
        grab_offset: Ticks,
        event: &MouseMoveEvent,
    ) {
        let Some((clip_start, clip_length, mark)) = self.session.midi_clip(clip).and_then(|c| {
            let mark = c.dynamics.iter().find(|m| m.id == id).copied()?;
            Some((c.start, c.length, mark))
        }) else {
            return;
        };
        let x = event.position.x - self.roll_origin().x;
        let song_tick = self
            .snap_unless_held(self.roll_timeline.x_to_tick(x), event.modifiers)
            .max_zero();
        let rel = (song_tick - clip_start).max_zero();
        let next = dragged_dynamic_mark(mark, edge, rel, grab_offset, clip_length);
        let _ = self.session.set_dynamic_mark(clip, next);
    }

    /// Opens the context menu to place a new dynamic marking at the clicked strip position.
    fn open_add_dynamic_menu(&mut self, clip: ClipId, event: &MouseDownEvent) {
        let Some(target) = self.session.midi_clip(clip) else {
            return;
        };
        let x = event.position.x - self.roll_origin().x;
        let song_tick = self
            .snap_unless_held(self.roll_timeline.x_to_tick(x), event.modifiers)
            .max_zero();
        let at = (song_tick - target.start).max_zero().min(target.length);
        let end = (at + DEFAULT_HAIRPIN_TICKS)
            .min(target.length)
            .max(at + MIN_HAIRPIN_SPAN);

        let mut menu = ContextMenu::new(event.position, self.t(Key::MenuAddDynamic));
        for level in DynamicLevel::ALL {
            menu = menu.item(
                level.label(),
                MenuCommand::AddDynamicMark {
                    clip,
                    at,
                    kind: DynamicKind::Level { level },
                },
            );
        }
        menu = menu
            .separator()
            .item(
                "sfz",
                MenuCommand::AddDynamicMark {
                    clip,
                    at,
                    kind: DynamicKind::Sforzando,
                },
            )
            .item(
                "fp",
                MenuCommand::AddDynamicMark {
                    clip,
                    at,
                    kind: DynamicKind::FortePiano,
                },
            )
            .separator()
            .item(
                self.t(Key::MenuDynamicCrescendo),
                MenuCommand::AddDynamicMark {
                    clip,
                    at,
                    kind: DynamicKind::Crescendo { end, target: None },
                },
            )
            .item(
                self.t(Key::MenuDynamicDecrescendo),
                MenuCommand::AddDynamicMark {
                    clip,
                    at,
                    kind: DynamicKind::Decrescendo { end, target: None },
                },
            );
        self.open_menu(menu);
    }

    /// Opens the context menu on an existing dynamic marking to change or remove it.
    fn dynamic_mark_menu(
        &self,
        anchor: Point<Pixels>,
        clip: ClipId,
        id: DynamicMarkId,
    ) -> ContextMenu {
        let mark = self.session.dynamic_mark(clip, id).copied();
        let title = mark
            .map(|m| m.kind.label().to_string())
            .unwrap_or_else(|| self.t(Key::MenuAddDynamic).to_string());
        let mut menu = ContextMenu::new(anchor, title);
        if let Some(mark) = mark {
            if let Some(end) = mark.kind.end_tick() {
                let flipped = match mark.kind {
                    DynamicKind::Crescendo { target, .. } => {
                        DynamicKind::Decrescendo { end, target }
                    }
                    _ => DynamicKind::Crescendo {
                        end,
                        target: match mark.kind {
                            DynamicKind::Decrescendo { target, .. } => target,
                            _ => None,
                        },
                    },
                };
                let flip_label = match flipped {
                    DynamicKind::Crescendo { .. } => self.t(Key::MenuDynamicCrescendo),
                    _ => self.t(Key::MenuDynamicDecrescendo),
                };
                menu = menu.item(
                    flip_label,
                    MenuCommand::SetDynamicMarkKind {
                        clip,
                        id,
                        kind: flipped,
                    },
                );
            } else {
                for level in DynamicLevel::ALL {
                    menu = menu.item(
                        level.label(),
                        MenuCommand::SetDynamicMarkKind {
                            clip,
                            id,
                            kind: DynamicKind::Level { level },
                        },
                    );
                }
                menu = menu
                    .separator()
                    .item(
                        "sfz",
                        MenuCommand::SetDynamicMarkKind {
                            clip,
                            id,
                            kind: DynamicKind::Sforzando,
                        },
                    )
                    .item(
                        "fp",
                        MenuCommand::SetDynamicMarkKind {
                            clip,
                            id,
                            kind: DynamicKind::FortePiano,
                        },
                    );
            }
            menu = menu.separator().item(
                self.t(Key::MenuRemoveDynamic),
                MenuCommand::RemoveDynamicMark { clip, id },
            );
        }
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hairpin_drag_moves_and_resizes_within_clip_bounds() {
        let clip_length = Ticks(3840 * 4);
        let mark = DynamicMark::new(
            DynamicMarkId(1),
            Ticks(960),
            DynamicKind::Crescendo {
                end: Ticks(2880),
                target: Some(DynamicLevel::F),
            },
        );
        // Moving preserves span (1920 ticks).
        let moved = dragged_dynamic_mark(
            mark,
            DynamicDragEdge::Move,
            Ticks(2400),
            Ticks(480),
            clip_length,
        );
        assert_eq!(moved.at, Ticks(1920));
        assert_eq!(moved.end(), Ticks(3840));
        // Resizing end clamps to clip_length and keeps at least MIN_HAIRPIN_SPAN.
        let extended = dragged_dynamic_mark(
            mark,
            DynamicDragEdge::End,
            Ticks(99_999),
            Ticks::ZERO,
            clip_length,
        );
        assert_eq!(extended.end(), clip_length);
        let shrunk = dragged_dynamic_mark(
            mark,
            DynamicDragEdge::End,
            Ticks(0),
            Ticks::ZERO,
            clip_length,
        );
        assert_eq!(shrunk.end(), mark.at + MIN_HAIRPIN_SPAN);
        // Resizing start cannot pass end - MIN_HAIRPIN_SPAN.
        let past_end = dragged_dynamic_mark(
            mark,
            DynamicDragEdge::Start,
            Ticks(5000),
            Ticks::ZERO,
            clip_length,
        );
        assert_eq!(past_end.at, Ticks(2880) - MIN_HAIRPIN_SPAN);
    }

    #[gpui::test]
    fn dynamics_strip_places_marks_shapes_playback_and_undoes(cx: &mut gpui::TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        let clip = app.update(cx, |this, _| {
            let track = this
                .session
                .add_instrument_track("Piano", "auris.physical.piano")
                .unwrap();
            let clip = this
                .session
                .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840 * 2))
                .unwrap();
            for bar in 0..4 {
                this.session
                    .add_note(
                        clip,
                        Note {
                            velocity: 0.70,
                            ..Note::new(60, Ticks(bar * 960), Ticks(480))
                        },
                    )
                    .unwrap();
            }
            this.open_clip_in_editor(clip);
            clip
        });
        cx.run_until_parked();
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("roll-dynamics").is_some(),
            "dynamics strip should render beneath the piano-roll ruler"
        );

        app.update(cx, |this, _| {
            this.session
                .add_dynamic_mark(
                    clip,
                    Ticks::ZERO,
                    DynamicKind::Level {
                        level: DynamicLevel::Pp,
                    },
                )
                .unwrap();
            this.session
                .add_dynamic_mark(
                    clip,
                    Ticks(960),
                    DynamicKind::Crescendo {
                        end: Ticks(2880),
                        target: Some(DynamicLevel::Ff),
                    },
                )
                .unwrap();
        });
        cx.run_until_parked();
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(cx.debug_bounds("dyn-mark-1").is_some());
        assert!(cx.debug_bounds("dyn-mark-2").is_some());

        app.update(cx, |this, _| {
            let heard: Vec<f32> = this
                .session
                .midi_clip(clip)
                .unwrap()
                .sounding_notes(120.0)
                .map(|n| n.velocity)
                .collect();
            assert_eq!(heard.len(), 4);
            assert!(heard[0] < 0.45, "pp should soften opening note: {heard:?}");
            assert!(
                heard[3] > heard[0] + 0.35,
                "crescendo to ff should swell final note: {heard:?}"
            );
            assert_eq!(this.session.undo(), Some(auris_session::Edit::SetDynamics));
            assert_eq!(this.session.dynamic_marks(clip).len(), 1);
        });
    }
}
