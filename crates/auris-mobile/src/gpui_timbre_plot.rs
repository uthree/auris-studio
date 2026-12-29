//! Touch interaction and GPUI painting for the sound finder's shared 3-D coordinates.

use crate::gpui_roll::palette;
use std::{collections::BTreeSet, sync::Arc};

use crate::gpui::{
    Bounds, Context, Corners, Div, Pixels, Point, Rgba, Window, canvas, div, fill, point,
    prelude::*, px, rgb, size,
};
use crate::gpui_roll::pointer_input::{Pointer, pointer_input};

use super::{Key, PianoRoll, button, default_cluster_color, line, plot, search, t};

#[derive(Clone, Copy)]
struct Frame {
    extent: f32,
    focus: Option<[f32; 3]>,
}

impl Frame {
    fn camera(self, view: plot::TimbreView, bounds: Bounds<Pixels>) -> plot::Projection {
        viewport(view, self.extent, bounds).focused(self.focus)
    }
}

#[derive(Default)]
pub(in crate::gpui_roll) struct PlotState {
    camera: plot::TimbreView,
    pub(super) zoomed: bool,
    pub(super) orbit: Option<Orbit>,
}

type ActivePlot = fn(&mut PianoRoll) -> Option<&mut PlotState>;

pub(in crate::gpui_roll) struct SoundPlot<'a> {
    pub positions: &'a [[f64; 3]],
    pub clusters: &'a [usize],
    pub selected: Option<usize>,
    pub highlighted: BTreeSet<usize>,
    pub active: ActivePlot,
    pub select: fn(&mut PianoRoll, usize, &mut Context<PianoRoll>),
}

pub(super) struct Orbit {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
}

fn viewport(camera: plot::TimbreView, extent: f32, bounds: Bounds<Pixels>) -> plot::Projection {
    plot::Projection::new(
        camera,
        extent,
        bounds.size.width.into(),
        bounds.size.height.into(),
    )
}

fn screen(bounds: Bounds<Pixels>, [x, y, _]: [f32; 3]) -> Point<Pixels> {
    point(bounds.left() + px(x), bounds.top() + px(y))
}

fn view_buttons(
    id: &'static str,
    camera: plot::TimbreView,
    cx: &Context<PianoRoll>,
    active: ActivePlot,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .gap(px(6.))
        .children(plot::VIEW_LABELS.into_iter().enumerate().map(|(i, key)| {
            button((id, i), t(key))
                .min_h(px(44.))
                .when(camera.preset == Some(i), |tab| {
                    tab.bg(rgb(palette().selected))
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(state) = active(view) {
                        state.orbit = None;
                        let camera = &mut state.camera;
                        camera.set_view(i);
                    }
                    cx.notify();
                }))
        }))
        .children(
            plot::TURNS
                .into_iter()
                .enumerate()
                .map(|(i, (label, dx, dy))| {
                    button((id, plot::VIEW_LABELS.len() + i), t(label))
                        .min_h(px(44.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(state) = active(view) {
                                state.orbit = None;
                                let camera = &mut state.camera;
                                camera.turn(dx, dy);
                                cx.notify();
                            }
                        }))
                }),
        )
}

impl PianoRoll {
    pub(super) fn render_timbre_plot(
        &self,
        map: &auris_session::TimbreMap,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.timbre_finder;
        let selected = state.selected;
        let highlighted: BTreeSet<_> = search::ranked_sounds(
            map,
            &state.query,
            &state.envelope.targets(),
            state.similar_to,
        )
        .into_iter()
        .flatten()
        .take(8)
        .chain(selected.into_iter().flat_map(|i| map.nearest(i, 8)))
        .map(|(i, _)| i)
        .collect();

        self.render_sound_plot(
            (&map.positions(), map.clusters()),
            window,
            selected,
            highlighted,
            Key::TimbreMapGeometry,
            cx,
        )
        .child(self.render_timbre_naming(cx))
        .child(
            div().flex().flex_wrap().gap(px(6.)).text_sm().children(
                map.cluster_summaries()
                    .iter()
                    .map(|group| self.timbre_group_label(map, group)),
            ),
        )
    }

    pub(super) fn render_sound_plot(
        &self,
        (positions, clusters): (&[[f64; 3]], &[usize]),
        window: &Window,
        selected: Option<usize>,
        highlighted: BTreeSet<usize>,
        geometry: Key,
        cx: &Context<Self>,
    ) -> Div {
        self.timbre_finder
            .plot
            .render(
                window,
                SoundPlot {
                    positions,
                    clusters,
                    selected,
                    highlighted,
                    active: |view| Some(&mut view.timbre_finder.plot),
                    select: |view, index, cx| {
                        if view.timbre_finder.drums.is_some() {
                            view.select_kit(index, cx);
                        } else {
                            view.select_timbre_sound(index, false, cx);
                        }
                    },
                },
                cx,
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(t(geometry)),
            )
    }
}

// Leave a scrollable gutter beside the orbit gesture on short screens.
fn plot_frame(window: &Window, surface: impl IntoElement) -> Div {
    let safe = window.insets().safe_area;
    let usable = window.viewport_size().height - safe.top.max(px(24.)) - safe.bottom - px(24.);
    let height = (usable * 0.46).clamp(px(92.), px(260.));
    let gutter = (window.viewport_size().width * 0.065).clamp(px(16.), px(36.));
    div()
        .w_full()
        .h(height)
        .flex_none()
        .px(gutter)
        .child(surface)
}

impl PlotState {
    pub(in crate::gpui_roll) fn render(
        &self,
        window: &Window,
        data: SoundPlot<'_>,
        cx: &Context<PianoRoll>,
    ) -> Div {
        let SoundPlot {
            positions,
            clusters,
            selected,
            highlighted,
            active,
            select,
        } = data;
        let state = self;
        let (positions, extent) = plot::plot_data(positions);
        let frame = Frame {
            extent,
            focus: state.zoomed.then(|| {
                selected
                    .and_then(|i| positions.get(i).copied())
                    .unwrap_or_default()
            }),
        };
        let positions = Arc::new(positions);
        let painted = positions.clone();
        let view = state.camera;
        let colors: Vec<_> = clusters
            .iter()
            .map(|&group| rgb(default_cluster_color(group).0))
            .collect();
        let surface = div()
            .id("timbre-orbit")
            .relative()
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            .h_full()
            .bg(rgb(palette().background))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let camera = frame.camera(view, bounds);
                        paint_box(&camera, bounds, extent, window);
                        let mut markers: Vec<_> = painted
                            .iter()
                            .copied()
                            .enumerate()
                            .map(|(i, xyz)| (i, camera.project(xyz)))
                            .collect();
                        markers.sort_by(|a, b| b.1[2].total_cmp(&a.1[2]));
                        for (i, xyz) in markers {
                            let highlight = highlighted.contains(&i);
                            let radius = px(if selected == Some(i) {
                                5.5
                            } else if highlight {
                                4.5
                            } else {
                                3.5
                            });
                            let color = if selected == Some(i) {
                                rgb(palette().text)
                            } else if highlight {
                                rgb(palette().accent)
                            } else {
                                colors[i]
                            };
                            dot(screen(bounds, xyz), radius, color, window);
                        }
                        if let Some(index) = selected.and_then(|i| painted.get(i).copied()) {
                            for axis in 0..3 {
                                let mut start = index;
                                let mut end = index;
                                start[axis] -= extent * 0.065;
                                end[axis] += extent * 0.065;
                                segment(&camera, bounds, [start, end], rgb(palette().text), window);
                            }
                        }
                    },
                )
                .size_full(),
            );
        let surface = pointer_input(surface, cx, move |host, bounds, phase, position, cx| {
            if let Some(state) = active(host)
                && let Some(index) =
                    state.orbit_input(bounds, phase, position, &positions, frame, cx)
            {
                select(host, index, cx);
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                view_buttons("timbre-orbit-view", state.camera, cx, active).child(
                    button(
                        "sound-map-zoom",
                        t(if state.zoomed {
                            Key::CmdZoomOut
                        } else {
                            Key::CmdZoomIn
                        }),
                    )
                    .min_h(px(44.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let Some(finder) = active(view) else { return };
                        finder.orbit = None;
                        finder.zoomed = !finder.zoomed;
                        cx.notify();
                    })),
                ),
            )
            .child(plot_frame(window, surface))
    }

    fn orbit_input(
        &mut self,
        bounds: Bounds<Pixels>,
        phase: Pointer,
        position: Point<Pixels>,
        positions: &[[f32; 3]],
        frame: Frame,
        cx: &mut Context<PianoRoll>,
    ) -> Option<usize> {
        match phase {
            Pointer::Start => {
                self.orbit = Some(Orbit {
                    start: position,
                    last: position,
                    moving: false,
                });
            }
            Pointer::Move => {
                let Some(orbit) = &mut self.orbit else {
                    return None;
                };
                let offset = position - orbit.start;
                if !orbit.moving && offset.x.abs().max(offset.y.abs()) < px(5.) {
                    return None;
                }
                orbit.moving = true;
                let delta = position - orbit.last;
                orbit.last = position;
                self.camera
                    .turn(f32::from(delta.x) * 0.5, f32::from(delta.y) * -0.5);
                cx.notify();
            }
            Pointer::End => {
                let orbit = self.orbit.take()?;
                if !orbit.moving && bounds.contains(&position) {
                    return pick(self.camera, frame, bounds, position, positions);
                }
            }
            Pointer::Cancel => self.orbit = None,
        }
        None
    }
}

fn pick(
    view: plot::TimbreView,
    frame: Frame,
    bounds: Bounds<Pixels>,
    at: Point<Pixels>,
    points: &[[f32; 3]],
) -> Option<usize> {
    let camera = frame.camera(view, bounds);
    points
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(i, point)| {
            let xyz = camera.project(point);
            let offset = screen(bounds, xyz) - at;
            let distance = f32::from(offset.x).powi(2) + f32::from(offset.y).powi(2);
            (distance <= 14. * 14.).then_some((i, distance, xyz[2]))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(i, _, _)| i)
}

fn dot(at: Point<Pixels>, radius: Pixels, color: Rgba, window: &mut Window) {
    window.paint_quad(
        fill(
            Bounds::new(at - point(radius, radius), size(radius * 2., radius * 2.)),
            color,
        )
        .corner_radii(Corners::all(radius)),
    );
}

fn segment(
    camera: &plot::Projection,
    bounds: Bounds<Pixels>,
    points: [[f32; 3]; 2],
    color: Rgba,
    window: &mut Window,
) {
    if let Some(path) = line(points.map(|p| screen(bounds, camera.project(p))), px(1.)) {
        window.paint_path(path, color);
    }
}

fn paint_box(camera: &plot::Projection, bounds: Bounds<Pixels>, extent: f32, window: &mut Window) {
    let corners = camera.corners();
    for fixed in 0..3 {
        let mut axis = [0.; 3];
        axis[fixed] = extent;
        let back = if camera.project(axis)[2] >= 0. {
            extent
        } else {
            -extent
        };
        let u = (fixed + 1) % 3;
        let v = (fixed + 2) % 3;
        for division in [-0.5, 0., 0.5] {
            for (across, along) in [(u, v), (v, u)] {
                let mut a = [0.; 3];
                let mut b = a;
                a[fixed] = back;
                b[fixed] = back;
                a[across] = extent * division;
                b[across] = a[across];
                a[along] = -extent;
                b[along] = extent;
                segment(camera, bounds, [a, b], rgb(palette().border), window);
            }
        }
    }
    for (i, a) in corners.iter().copied().enumerate() {
        for axis in 0..3 {
            let j = i | (1 << axis);
            if i != j {
                segment(
                    camera,
                    bounds,
                    [a, corners[j]],
                    rgb(palette().border),
                    window,
                );
            }
        }
    }
}
