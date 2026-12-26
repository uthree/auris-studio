//! Simultaneous track monitoring in the central workspace.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use auris_i18n::Key;
use auris_session::{MotionFrame, VisualizerFrame, prelude::*};
use gpui::{
    AnyElement, Bounds, Context, Pixels, ScrollHandle, Window, canvas, div, prelude::*, rems,
};

use super::{
    physical_model::{Choice, model_thumbnail},
    scrollbars::ScrollPanel,
    visualizer::waveform_thumbnail,
    widgets::{ButtonStyle, button},
};
use crate::{
    app::{AurisApp, Pane},
    theme::Metrics,
};

pub(crate) struct TrackGrid {
    pub(crate) open: bool,
    frozen: bool,
    pub(crate) scroll: ScrollHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    frames: HashMap<TrackId, TileFrame>,
    /// How large the tiles are drawn, as a multiple of their default size.
    scale: f32,
}

impl Default for TrackGrid {
    fn default() -> Self {
        Self {
            open: false,
            frozen: false,
            scroll: ScrollHandle::default(),
            bounds: Rc::default(),
            frames: HashMap::new(),
            scale: 1.0,
        }
    }
}

/// The smallest tiles the grid draws, as a multiple of the default: about a dozen tracks across a
/// laptop screen, which is where the track names stop being readable.
pub(crate) const MIN_TILE_SCALE: f32 = 0.5;
/// The largest: one tile filling most of a laptop screen.
pub(crate) const MAX_TILE_SCALE: f32 = 2.5;
/// How much one step of the keyboard zoom changes the tile size.
pub(crate) const TILE_ZOOM_STEP: f32 = 1.15;
/// The default tile width in rems, before scaling, and the height of its picture.
const TILE_WIDTH_REMS: f32 = 19.0;
const TILE_PICTURE_REMS: f32 = 11.0;

impl TrackGrid {
    /// How large the tiles are drawn, as a multiple of their default size.
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// Sets the tile size, held inside the range the grid can still lay out.
    pub(crate) fn set_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.scale = scale.clamp(MIN_TILE_SCALE, MAX_TILE_SCALE);
        }
    }

    /// Grows (factor above one) or shrinks the tiles.
    pub(crate) fn zoom_by(&mut self, factor: f32) {
        self.set_scale(self.scale * factor);
    }

    /// The slider position for the current size. Logarithmic, so that halving and doubling are
    /// the same distance either side of the default.
    pub(crate) fn zoom_fraction(&self) -> f32 {
        scale_to_fraction(self.scale)
    }

    /// Sets the size from a slider position.
    pub(crate) fn set_zoom_fraction(&mut self, fraction: f32) {
        self.set_scale(fraction_to_scale(fraction));
    }
}

fn scale_to_fraction(scale: f32) -> f32 {
    ((scale / MIN_TILE_SCALE).ln() / (MAX_TILE_SCALE / MIN_TILE_SCALE).ln()).clamp(0.0, 1.0)
}

fn fraction_to_scale(fraction: f32) -> f32 {
    MIN_TILE_SCALE * (MAX_TILE_SCALE / MIN_TILE_SCALE).powf(fraction.clamp(0.0, 1.0))
}

struct TileFrame {
    instrument: Option<String>,
    /// Where the instrument's selectors stood when the tile was last polled, so that the tile
    /// is of the same instrument as the editor: a cello, not whatever the model opens as.
    choice: Choice,
    data: TrackFrame,
}

enum TrackFrame {
    Model(Option<Box<MotionFrame>>),
    Audio(Option<VisualizerFrame>),
}

/// Tiles keep a minimum width, set by the zoom, and share all remaining space equally.
fn columns(width_in_rems: f32, scale: f32) -> u16 {
    ((width_in_rems - 1.5) / (TILE_WIDTH_REMS * scale))
        .floor()
        .clamp(1., 24.) as u16
}

impl AurisApp {
    /// Whether the open grid is under the pointer, which is where the zoom keys size its tiles
    /// rather than the timeline hidden behind it.
    pub(crate) fn track_grid_under(&self, pointer: gpui::Point<Pixels>) -> bool {
        self.track_grid.open
            && self
                .track_grid
                .bounds
                .get()
                .is_some_and(|bounds| bounds.contains(&pointer))
    }

    pub(crate) fn set_track_grid(&mut self, open: bool) {
        self.track_grid.open = open;
        if open {
            // Hidden timeline geometry must not turn a drop on a tile into a timeline edit.
            self.canvas.lanes.set(None);
            self.canvas.ruler.set(None);
            self.canvas.structure.set(None);
            self.canvas.harmony.set(None);
            self.canvas.lyrics.set(None);
        } else {
            self.track_grid.frozen = false;
            self.track_grid.frames.clear();
        }
        self.poll_track_grid();
    }

    pub(crate) fn poll_track_grid(&mut self) {
        let live = self.track_grid.open && !self.track_grid.frozen;
        self.session.watch_track_overview(live);
        if !live {
            let project = self.session.project();
            self.track_grid.frames.retain(|id, frame| {
                project
                    .track(*id)
                    .is_some_and(|track| instrument_id(&track.kind) == frame.instrument.as_deref())
            });
            return;
        }
        self.track_grid.frames = self
            .project()
            .tracks
            .iter()
            .map(|track| {
                let frame = if track.kind.as_instrument().is_some()
                    && self.session.has_instrument_motion(track.id)
                {
                    TrackFrame::Model(self.session.instrument_motion(track.id).map(Box::new))
                } else {
                    TrackFrame::Audio(self.session.track_overview_frame(track.id))
                };
                (
                    track.id,
                    TileFrame {
                        instrument: instrument_id(&track.kind).map(str::to_owned),
                        choice: Choice::default(),
                        data: frame,
                    },
                )
            })
            .collect();
        // The selectors are read in a second pass: reading them takes the session whole, which
        // the walk over its tracks above is holding.
        let models: Vec<(TrackId, String)> = self
            .track_grid
            .frames
            .iter()
            .filter(|(_, frame)| matches!(frame.data, TrackFrame::Model(_)))
            .filter_map(|(id, frame)| Some((*id, frame.instrument.clone()?)))
            .collect();
        for (id, instrument) in models {
            let choice = self.instrument_choice(id, &instrument);
            if let Some(frame) = self.track_grid.frames.get_mut(&id) {
                frame.choice = choice;
            }
        }
    }

    pub(crate) fn render_track_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let controls = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(button(
                "track-grid-close",
                self.t(Key::TrackGridClose),
                ButtonStyle::Normal,
                false,
                theme.accent,
                &theme,
                // The grid replaces the arrangement in place, so without a way out on the grid
                // itself the only road back is the View menu — and "Freeze", the one button here,
                // reads as if it were that road and only stops the tiles moving.
                cx.listener(|this, _, window, cx| {
                    this.set_track_grid(false);
                    this.focus_pane(Pane::Arrangement, window);
                    cx.notify();
                }),
            ))
            .child(button(
                "track-grid-freeze",
                self.t(Key::VisualizerFreeze),
                ButtonStyle::Normal,
                self.track_grid.frozen,
                theme.accent,
                &theme,
                cx.listener(|this, _, _, cx| {
                    this.track_grid.frozen = !this.track_grid.frozen;
                    this.poll_track_grid();
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .id("track-grid-zoom-group")
                    .flex()
                    .items_center()
                    .gap_1()
                    .ml_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(self.t(Key::TrackGridTileSize)),
                    )
                    .child(crate::ui::widgets::zoom_slider(
                        "track-grid-zoom",
                        self.track_grid.zoom_fraction(),
                        &theme,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                            this.begin_drag(crate::app::Drag::TrackGridZoom {
                                start_fraction: this.track_grid.zoom_fraction(),
                                start_x: event.position.x,
                            });
                        }),
                        cx.listener(
                            |this, event: &crate::ui::widgets::SliderKeyboardEvent, _, cx| {
                                this.track_grid.set_zoom_fraction(event.fraction);
                                cx.notify();
                            },
                        ),
                    ))
                    .tooltip(super::tooltip::tip_with_keys(
                        self.t(Key::TrackGridTileSize),
                        "Ctrl+Wheel",
                    )),
            );
        let content = if self.track_grid.open {
            self.render_track_grid(window, cx)
        } else {
            self.render_arrangement(window, cx).into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h(crate::dock::PanelLayout::MIN_ARRANGEMENT)
            .bg(theme.surface)
            .when(self.track_grid.open, |workspace| workspace.child(controls))
            .child(content)
            .into_any_element()
    }

    fn render_track_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self
            .track_grid
            .bounds
            .get()
            .map_or(window.rem_size() * 19., |bounds| bounds.size.width);
        let count = columns(
            f32::from(width) / f32::from(window.rem_size()),
            self.track_grid.scale(),
        );
        let tracks: Vec<_> = self.project().tracks.iter().map(|track| track.id).collect();
        let tiles: Vec<_> = tracks
            .into_iter()
            .map(|id| self.track_tile(id, cx))
            .collect();
        let bounds = Rc::clone(&self.track_grid.bounds);
        let empty = tiles.is_empty();
        let body = div()
            .id("track-grid-body")
            .debug_selector(|| "track-grid-body".into())
            .w_full()
            .overflow_y_scroll()
            // On the content rather than on `body`: gpui scrolls a container from a listener it
            // registers after the container's own, so one on `body` would hear the wheel only
            // once the grid had already moved under it. A child's listener runs first.
            .child(
                div()
                    .debug_selector(|| "track-grid-content".into())
                    .min_h_full()
                    .on_scroll_wheel(cx.listener(
                        |this, event: &gpui::ScrollWheelEvent, window, cx| {
                            if crate::gestures::wheel_action(event.modifiers)
                                != crate::gestures::Wheel::Zoom
                            {
                                return;
                            }
                            let delta = event.delta.pixel_delta(window.line_height());
                            if let Some(factor) = crate::gestures::wheel_zoom_factor(delta.y) {
                                this.track_grid.zoom_by(factor);
                                cx.notify();
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .when(!empty, |content| {
                        content.child(div().grid().grid_cols(count).gap_3().p_3().children(tiles))
                    })
                    .when(empty, |content| {
                        content.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_3()
                                .p_4()
                                .text_sm()
                                .text_color(self.theme.text_muted)
                                .child(self.t(Key::TrackGridEmpty))
                                .child(button(
                                    "track-grid-add",
                                    self.t(Key::CmdAddInstrumentTrack),
                                    ButtonStyle::Normal,
                                    false,
                                    self.theme.accent,
                                    &self.theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.add_instrument_track();
                                        this.poll_track_grid();
                                        cx.notify();
                                    }),
                                )),
                        )
                    }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                Self::opens_menu(cx, |this, at| this.arrangement_menu(at)),
            );
        div()
            .id("track-grid")
            .debug_selector(|| "track-grid".into())
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                canvas(move |at, _, _| bounds.set(Some(at)), |_, _, _, _| ())
                    .absolute()
                    .size_full(),
            )
            // Laid out absolutely, so the column of tiles has no say in how tall the grid is. The
            // pane around the workspace sizes itself to its content (it has to, to keep the
            // arrangement's minimum against the bottom dock), and a grid in normal flow reported
            // every row there: it grew past the window instead of scrolling, with the bottom row
            // cut off and no bar to reach it.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .child(self.scrolling(ScrollPanel::TrackGrid, body, cx)),
            )
            .into_any_element()
    }

    fn track_tile(&self, id: TrackId, cx: &mut Context<Self>) -> AnyElement {
        let Some(track) = self.project().track(id) else {
            return div().into_any_element();
        };
        let theme = &self.theme;
        let instrument = instrument_id(&track.kind);
        let label = self.track_sound_label(id).text(self.language);
        let selected = self.selected_track == Some(id);
        let tile = self
            .track_grid
            .frames
            .get(&id)
            .filter(|frame| frame.instrument.as_deref() == instrument);
        let frame = tile.map(|frame| &frame.data);
        let model = track.kind.as_instrument().is_some() && self.session.has_instrument_motion(id);
        let visualization = if model {
            let motion = match frame {
                Some(TrackFrame::Model(frame)) => frame.as_deref().copied(),
                _ => None,
            };
            model_thumbnail(
                instrument.unwrap_or_default().to_owned(),
                tile.map(|frame| frame.choice).unwrap_or_default(),
                motion,
                self.language,
                theme.clone(),
            )
        } else {
            let audio = match frame {
                Some(TrackFrame::Audio(frame)) => frame.clone(),
                _ => None,
            };
            waveform_thumbnail(audio, theme.clone())
        };
        let waiting = match frame {
            Some(TrackFrame::Model(frame)) => frame.is_none(),
            Some(TrackFrame::Audio(frame)) => frame.is_none(),
            None => true,
        };
        let header = button(
            ("track-grid-select", id.0),
            track.name.clone(),
            ButtonStyle::Ghost,
            selected,
            theme.accent,
            theme,
            cx.listener(move |this, _, _, cx| {
                this.select_track(id);
                cx.notify();
            }),
        )
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .tooltip(super::tooltip::text_tip(track.name.clone()));
        let mut controls = div().flex().gap_2();
        for (key, muted) in [(Key::Mute, true), (Key::Solo, false)] {
            controls = controls.child(button(
                (
                    if muted {
                        "track-grid-mute"
                    } else {
                        "track-grid-solo"
                    },
                    id.0,
                ),
                self.t(key),
                ButtonStyle::Normal,
                if muted {
                    track.mixer.mute
                } else {
                    track.mixer.solo
                },
                if muted { theme.mute } else { theme.solo },
                theme,
                cx.listener(move |this, _, _, cx| {
                    if muted {
                        this.toggle_mute(id);
                    } else {
                        this.toggle_solo(id);
                    }
                    cx.notify();
                }),
            ));
        }
        div()
            .id(("track-grid-tile", id.0))
            .debug_selector(move || format!("track-grid-tile-{}", id.0))
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded(Metrics::RADIUS_MD)
            .bg(theme.surface)
            .border_1()
            .border_color(if selected {
                theme.accent
            } else {
                theme.border_subtle
            })
            .on_mouse_down(
                gpui::MouseButton::Right,
                Self::opens_menu(cx, move |this, at| {
                    this.select_track(id);
                    this.track_menu(at, id)
                }),
            )
            .child(header)
            .child(
                div()
                    .id(("track-grid-instrument", id.0))
                    .text_xs()
                    .text_color(theme.text_muted)
                    .truncate()
                    .child(label.clone())
                    .tooltip(super::tooltip::text_tip(label)),
            )
            .child(
                div()
                    .id((
                        if model {
                            "track-grid-model"
                        } else {
                            "track-grid-waveform"
                        },
                        id.0,
                    ))
                    .debug_selector(move || {
                        format!(
                            "track-grid-{}-{}",
                            if model { "model" } else { "waveform" },
                            id.0
                        )
                    })
                    .h(rems(TILE_PICTURE_REMS * self.track_grid.scale()))
                    .w_full()
                    .overflow_hidden()
                    .bg(theme.surface_sunken)
                    .child(visualization),
            )
            .child(
                div()
                    .debug_selector(move || format!("track-grid-status-{}", id.0))
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .truncate()
                    .child(self.t(if waiting {
                        Key::VisualizerWaiting
                    } else if model {
                        Key::PhysicalMotion
                    } else {
                        Key::VisualizerViewOscilloscope
                    })),
            )
            .child(controls)
            .into_any_element()
    }
}

fn instrument_id(kind: &TrackKind) -> Option<&str> {
    match kind {
        TrackKind::Instrument(track) | TrackKind::Drum(track) => Some(&track.instrument_id),
        TrackKind::Singer(track) => Some(&track.instrument_id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{self, click, paint};
    use crate::ui::scrollbars::ScrollPanel;
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

    fn click_track(prefix: &str, track: TrackId, cx: &mut VisualTestContext) {
        let bounds = cx
            .debug_bounds(format!("{prefix}-{}", track.0).leak())
            .unwrap();
        cx.simulate_click(bounds.center(), Modifiers::none());
    }

    fn toggle_grid_from_palette(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("secondary-shift-p");
        cx.simulate_input("Track grid");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }

    #[gpui::test]
    fn grid_is_accessible_through_the_palette_without_visible_switches_or_a_default_shortcut(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = harness::open(cx);
        let action = crate::actions::BINDABLE
            .iter()
            .find(|action| action.id == "view.track_grid")
            .unwrap();
        assert!(action.default.is_none());
        assert!(cx.debug_bounds("track-view-grid").is_none());
        assert!(cx.debug_bounds("track-view-timeline").is_none());
        for language in [
            auris_i18n::Language::English,
            auris_i18n::Language::Japanese,
        ] {
            app.update(cx, |app, _| app.language = language);
            paint(&app, cx);
            app.read_with(cx, |app, _| {
                assert!(
                    app.menu_model()
                        .iter()
                        .flat_map(|menu| &menu.rows)
                        .all(|row| {
                            !matches!(
                                row,
                                crate::menu::MenuRow::Command {
                                    binding: "view.track_grid",
                                    ..
                                }
                            )
                        })
                );
            });
            toggle_grid_from_palette(cx);
            app.read_with(cx, |app, _| assert!(app.track_grid.open));
            toggle_grid_from_palette(cx);
            app.read_with(cx, |app, _| assert!(!app.track_grid.open));
        }
    }

    #[gpui::test]
    fn the_grid_has_its_own_way_back_and_freezing_does_not_take_it(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        paint(&app, cx);
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        click("track-grid-freeze", cx);
        paint(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(app.track_grid.open, "freezing the tiles closed the grid");
            assert!(app.track_grid.frozen);
        });
        click("track-grid-close", cx);
        paint(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(!app.track_grid.open);
            assert!(!app.track_grid.frozen, "a frozen grid would reopen frozen");
        });
    }

    #[test]
    fn columns_keep_tiles_readable_at_narrow_and_zoomed_widths() {
        assert_eq!(columns(12., 1.0), 1);
        assert_eq!(columns(39.5, 1.0), 2);
        assert_eq!(columns(58.5, 1.0), 3);
        assert_eq!(columns(10000., 1.0), 24);
        // Half-size tiles fit twice as many across; double-size ones half as many.
        assert_eq!(columns(77.5, 0.5), 8);
        assert_eq!(columns(77.5, 1.0), 4);
        assert_eq!(columns(77.5, 2.0), 2);
        assert_eq!(columns(12., 2.5), 1);
    }

    #[test]
    fn the_tile_size_slider_is_logarithmic_and_bounded() {
        let mut grid = TrackGrid::default();
        assert_eq!(grid.scale(), 1.0);
        grid.set_zoom_fraction(0.0);
        assert!((grid.scale() - MIN_TILE_SCALE).abs() < 1e-5);
        grid.set_zoom_fraction(1.0);
        assert!((grid.scale() - MAX_TILE_SCALE).abs() < 1e-4);
        for fraction in [0.1, 0.37, 0.5, 0.92] {
            grid.set_zoom_fraction(fraction);
            assert!((grid.zoom_fraction() - fraction).abs() < 1e-5);
        }
        grid.set_scale(1.0);
        for _ in 0..50 {
            grid.zoom_by(2.0);
        }
        assert_eq!(grid.scale(), MAX_TILE_SCALE);
        grid.set_scale(f32::NAN);
        assert_eq!(grid.scale(), MAX_TILE_SCALE);
        grid.set_scale(0.0);
        assert_eq!(grid.scale(), MIN_TILE_SCALE);
    }

    fn grid_of(
        count: usize,
        cx: &mut TestAppContext,
    ) -> (Entity<AurisApp>, &mut VisualTestContext, Vec<TrackId>) {
        let (app, cx) = harness::open(cx);
        let tracks = app.update(cx, |app, _| {
            (0..count)
                .map(|index| {
                    app.session
                        .add_default_instrument_track(format!("Track {index}"))
                        .unwrap()
                })
                .collect::<Vec<_>>()
        });
        paint(&app, cx);
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        paint(&app, cx);
        (app, cx, tracks)
    }

    fn wheel(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, dy: f32, modifiers: Modifiers) {
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(dy))),
            modifiers,
            ..Default::default()
        });
    }

    #[gpui::test]
    fn a_grid_taller_than_the_window_scrolls_to_its_last_row(cx: &mut TestAppContext) {
        let (app, cx, tracks) = grid_of(30, cx);
        let region = cx.debug_bounds("track-grid").unwrap();
        assert!(
            region.bottom() <= px(1080.),
            "the grid grew past the window instead of scrolling: {region:?}"
        );
        let last = format!("track-grid-tile-{}", tracks.last().unwrap().0);
        let before = cx.debug_bounds(last.clone().leak());
        assert!(
            before.is_none_or(|tile| tile.top() > region.bottom()),
            "thirty tiles fit without scrolling: {before:?}"
        );
        let view = app.read_with(cx, |app, _| app.scroll_view(ScrollPanel::TrackGrid));
        assert!(view.max_offset > 0.0, "nothing to scroll: {view:?}");
        for _ in 0..40 {
            wheel(cx, region.center(), -200.0, Modifiers::none());
            paint(&app, cx);
        }
        let region = cx.debug_bounds("track-grid").unwrap();
        let tile = cx
            .debug_bounds(last.leak())
            .expect("the last tile is drawn");
        assert!(
            tile.bottom() <= region.bottom() && tile.top() >= region.top(),
            "the last tile {tile:?} is still outside {region:?}"
        );
        app.read_with(cx, |app, _| assert_eq!(app.track_grid.scale(), 1.0));
    }

    #[gpui::test]
    fn ctrl_wheel_and_the_zoom_keys_size_the_tiles_without_scrolling(cx: &mut TestAppContext) {
        let (app, cx, tracks) = grid_of(30, cx);
        let region = cx.debug_bounds("track-grid").unwrap();
        let first = format!("track-grid-tile-{}", tracks[0].0);
        let small = cx.debug_bounds(first.clone().leak()).unwrap();
        let zoom = Modifiers {
            control: true,
            ..Modifiers::none()
        };
        wheel(cx, region.center(), 120.0, zoom);
        paint(&app, cx);
        paint(&app, cx);
        let scale = app.read_with(cx, |app, _| {
            assert_eq!(app.scroll_view(ScrollPanel::TrackGrid).offset, 0.0);
            app.track_grid.scale()
        });
        assert!(scale > 1.0, "Ctrl+wheel did not zoom in: {scale}");
        let large = cx.debug_bounds(first.clone().leak()).unwrap();
        assert!(large.size.width > small.size.width);
        assert!(large.size.height > small.size.height);

        wheel(cx, region.center(), -120.0, zoom);
        wheel(cx, region.center(), -120.0, zoom);
        paint(&app, cx);
        app.read_with(cx, |app, _| assert!(app.track_grid.scale() < 1.0));

        // The zoom keys follow the pointer: over the grid they size the tiles, and the hidden
        // timeline keeps its zoom.
        let timeline = app.read_with(cx, |app, _| app.timeline.zoom_fraction());
        cx.simulate_mouse_move(region.center(), None, Modifiers::none());
        let before = app.read_with(cx, |app, _| app.track_grid.scale());
        cx.simulate_keystrokes("secondary-=");
        app.read_with(cx, |app, _| {
            assert!(app.track_grid.scale() > before);
            assert_eq!(app.timeline.zoom_fraction(), timeline);
        });
    }

    #[gpui::test]
    fn the_tile_size_slider_drags_and_keeps_the_zoom_out_of_the_document(cx: &mut TestAppContext) {
        let (app, cx, _) = grid_of(4, cx);
        let before = app.read_with(cx, |app, _| app.project().clone());
        let slider = cx
            .debug_bounds("track-grid-zoom")
            .expect("a tile-size slider");
        let from = slider.center();
        harness::press(cx, from);
        harness::drag_to(cx, gpui::point(slider.right() + px(40.), from.y));
        harness::release(cx, gpui::point(slider.right() + px(40.), from.y));
        paint(&app, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.track_grid.scale(), MAX_TILE_SCALE);
            assert_eq!(app.project(), &before);
        });
        harness::press(cx, slider.center());
        harness::drag_to(cx, gpui::point(slider.left() - px(200.), from.y));
        harness::release(cx, gpui::point(slider.left() - px(200.), from.y));
        app.read_with(cx, |app, _| {
            assert_eq!(app.track_grid.scale(), MIN_TILE_SCALE)
        });
    }

    #[gpui::test]
    fn empty_grid_adds_a_track_without_leaving_the_view(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        app.update(cx, |app, _| {
            let tracks: Vec<_> = app.project().tracks.iter().map(|track| track.id).collect();
            for track in tracks {
                app.session.remove_track(track).unwrap();
            }
            app.selected_track = None;
        });
        paint(&app, cx);
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(app.track_grid.open);
            assert!(app.project().tracks.is_empty());
        });
        click("track-grid-add", cx);
        paint(&app, cx);
        let track = app.read_with(cx, |app, _| {
            assert!(app.track_grid.open);
            assert_eq!(app.project().tracks.len(), 1);
            app.project().tracks[0].id
        });
        assert!(
            cx.debug_bounds(format!("track-grid-tile-{}", track.0).leak())
                .is_some()
        );
    }

    #[gpui::test]
    fn grid_shows_every_track_with_its_own_projection_and_controls(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        let (physical, chip, audio, bus) = app.update(cx, |app, _| {
            let physical = app
                .session
                .add_instrument_track("Violin", "auris.physical.violin")
                .unwrap();
            let chip = app
                .session
                .add_instrument_track("Noise", "auris.synth.noisedrum")
                .unwrap();
            let audio = app.session.add_audio_track("Audio");
            let bus = app.session.add_bus_track("Bus");
            (physical, chip, audio, bus)
        });
        paint(&app, cx);
        let before = app.read_with(cx, |app, _| app.project().clone());
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        app.read_with(cx, |app, _| assert!(app.canvas.lanes.get().is_none()));
        assert!(
            cx.debug_bounds(format!("track-grid-model-{}", physical.0).leak())
                .is_some()
        );
        for id in [chip, audio, bus] {
            assert!(
                cx.debug_bounds(format!("track-grid-waveform-{}", id.0).leak())
                    .is_some()
            );
        }
        click_track("track-grid-select", chip, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.selected_track, Some(chip));
            assert_eq!(app.project(), &before);
        });
        click_track("track-grid-mute", audio, cx);
        click_track("track-grid-solo", chip, cx);
        app.read_with(cx, |app, _| {
            assert!(app.project().track(audio).unwrap().mixer.mute);
            assert!(app.project().track(chip).unwrap().mixer.solo);
        });
        click("track-grid-freeze", cx);
        app.read_with(cx, |app, _| assert!(app.track_grid.frozen));
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(!app.track_grid.open);
            assert!(!app.track_grid.frozen);
            assert!(app.track_grid.frames.is_empty());
        });
        app.read_with(cx, |app, _| assert!(app.canvas.lanes.get().is_some()));
        cx.simulate_keystrokes("secondary-alt-g");
        app.read_with(cx, |app, _| assert!(!app.track_grid.open));
        toggle_grid_from_palette(cx);
        app.read_with(cx, |app, _| assert!(app.track_grid.open));
    }

    #[gpui::test]
    fn a_tiles_status_stays_on_one_line_above_its_buttons(cx: &mut TestAppContext) {
        let (app, cx, tracks) = grid_of(1, cx);
        let status = format!("track-grid-status-{}", tracks[0].0).leak();
        let line = cx.debug_bounds(status).unwrap().size.height;
        assert!(line > px(0.));
        // A tile narrower than what it says it is waiting for.
        app.update(cx, |app, _| app.track_grid.set_scale(MIN_TILE_SCALE));
        harness::resize(&app, cx, size(px(120.), px(900.)));
        paint(&app, cx);
        let narrow = cx.debug_bounds(status).unwrap();
        assert!(narrow.size.width < px(100.), "{narrow:?}");
        assert_eq!(narrow.size.height, line);
    }

    #[gpui::test]
    fn instrument_tiles_use_the_read_only_grand_and_guitar(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        app.update(cx, |app, _| {
            app.session
                .add_instrument_track("Piano", "auris.physical.piano")
                .unwrap();
            app.session
                .add_instrument_track("Guitar", "auris.physical.guitar")
                .unwrap();
        });
        toggle_grid_from_palette(cx);
        paint(&app, cx);
        let tile = cx.debug_bounds("grand-thumbnail").unwrap();
        assert!(tile.size.width > px(0.) && tile.size.height > px(0.));
        assert!(cx.debug_bounds("grand-piano").is_none());
        assert!(cx.debug_bounds("guitar-thumbnail").is_some());
        assert!(cx.debug_bounds("guitar").is_none());
    }

    #[gpui::test]
    fn grid_reflows_with_the_available_region_and_clears_replaced_frozen_sources(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = harness::open(cx);
        let tracks = app.update(cx, |app, _| {
            (0..4)
                .map(|index| {
                    app.session
                        .add_default_instrument_track(format!("Track {index}"))
                        .unwrap()
                })
                .collect::<Vec<_>>()
        });
        toggle_grid_from_palette(cx);
        for width in [1920., 900., 640.] {
            harness::resize(&app, cx, size(px(width), px(900.)));
            // A second layout consumes the region measured by the first.
            paint(&app, cx);
            let region = cx.debug_bounds("track-grid").unwrap();
            let first = cx
                .debug_bounds(format!("track-grid-tile-{}", tracks[0].0).leak())
                .unwrap();
            assert!(first.left() >= region.left());
            assert!(first.right() <= region.right());
        }
        click("track-grid-freeze", cx);
        app.update(cx, |app, _| {
            app.session
                .set_track_instrument(tracks[0], "auris.physical.guitar")
                .unwrap();
            app.session.remove_track(tracks[1]).unwrap();
            app.poll_track_grid();
            assert!(!app.track_grid.frames.contains_key(&tracks[0]));
            assert!(!app.track_grid.frames.contains_key(&tracks[1]));
        });
        paint(&app, cx);
        assert!(
            cx.debug_bounds(format!("track-grid-model-{}", tracks[0].0).leak())
                .is_some()
        );
        app.read_with(cx, |app, _| {
            assert!(app.project().track(tracks[1]).is_none())
        });
    }
}
