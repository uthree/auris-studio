//! Touch interaction and GPUI painting for the sound finder's shared 3-D coordinates.

use crate::gpui_roll::palette;
use std::{collections::BTreeSet, sync::Arc};

use crate::gpui::{
    Bounds, Context, Corners, Div, Pixels, Point, Rgba, Window, canvas, div, fill, point,
    prelude::*, px, rgb, size,
};
use crate::gpui_roll::pointer_input::{Pointer, pointer_input};

use super::{Key, PianoRoll, button, default_cluster_color, line, plot, search, t};

/// The plot owns rotation drags. Keep both edges outside its pointer bounds
/// so the parent can always scroll, even when the toolbar fills several rows.
pub(in crate::gpui_roll) fn plot_frame(window: &Window, surface: impl IntoElement) -> Div {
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

pub(super) struct Orbit {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
}

pub(in crate::gpui_roll) fn viewport(
    camera: plot::TimbreView,
    extent: f32,
    bounds: Bounds<Pixels>,
) -> plot::Projection {
    plot::Projection::new(
        camera,
        extent,
        bounds.size.width.into(),
        bounds.size.height.into(),
    )
}

pub(in crate::gpui_roll) fn screen(bounds: Bounds<Pixels>, [x, y, _]: [f32; 3]) -> Point<Pixels> {
    point(bounds.left() + px(x), bounds.top() + px(y))
}

pub(in crate::gpui_roll) fn view_buttons(
    id: &'static str,
    camera: plot::TimbreView,
    cx: &Context<PianoRoll>,
    active_camera: fn(&mut PianoRoll) -> Option<&mut plot::TimbreView>,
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
                    if let Some(camera) = active_camera(view) {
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
                            if let Some(camera) = active_camera(view) {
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
        let (positions, extent) = plot::plot_data(&map.positions());
        let positions = Arc::new(positions);
        let painted = positions.clone();
        let view = state.camera;
        let selected = state.selected;
        let colors: Vec<_> = map
            .clusters()
            .iter()
            .map(|&group| rgb(default_cluster_color(group).0))
            .collect();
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

        let surface = div()
            .id("timbre-orbit")
            .relative()
            .w_full()
            .h_full()
            .bg(rgb(palette().background))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let camera = viewport(view, extent, bounds);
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
                            let radius = px(if highlight { 4.5 } else { 2.8 });
                            let color = if highlight {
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
            host.timbre_orbit(bounds, phase, position, &positions, extent, cx);
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(view_buttons(
                "timbre-orbit-view",
                state.camera,
                cx,
                |view| {
                    view.timbre_finder.orbit = None;
                    Some(&mut view.timbre_finder.camera)
                },
            ))
            .child(plot_frame(window, surface))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(t(Key::TimbreMapGeometry)),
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

    fn timbre_orbit(
        &mut self,
        bounds: Bounds<Pixels>,
        phase: Pointer,
        position: Point<Pixels>,
        positions: &[[f32; 3]],
        extent: f32,
        cx: &mut Context<Self>,
    ) {
        match phase {
            Pointer::Start => {
                self.timbre_finder.orbit = Some(Orbit {
                    start: position,
                    last: position,
                    moving: false,
                });
            }
            Pointer::Move => {
                let Some(orbit) = &mut self.timbre_finder.orbit else {
                    return;
                };
                let offset = position - orbit.start;
                if !orbit.moving && offset.x.abs().max(offset.y.abs()) < px(5.) {
                    return;
                }
                orbit.moving = true;
                let delta = position - orbit.last;
                orbit.last = position;
                self.timbre_finder
                    .camera
                    .turn(f32::from(delta.x) * 0.5, f32::from(delta.y) * -0.5);
                cx.notify();
            }
            Pointer::End => {
                let Some(orbit) = self.timbre_finder.orbit.take() else {
                    return;
                };
                if !orbit.moving
                    && bounds.contains(&position)
                    && let Some(index) = pick(
                        self.timbre_finder.camera,
                        extent,
                        bounds,
                        position,
                        positions,
                    )
                {
                    self.select_timbre_sound(index, false, cx);
                }
            }
            Pointer::Cancel => self.timbre_finder.orbit = None,
        }
    }
}

fn pick(
    view: plot::TimbreView,
    extent: f32,
    bounds: Bounds<Pixels>,
    at: Point<Pixels>,
    points: &[[f32; 3]],
) -> Option<usize> {
    let camera = viewport(view, extent, bounds);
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

pub(in crate::gpui_roll) fn dot(
    at: Point<Pixels>,
    radius: Pixels,
    color: Rgba,
    window: &mut Window,
) {
    window.paint_quad(
        fill(
            Bounds::new(at - point(radius, radius), size(radius * 2., radius * 2.)),
            color,
        )
        .corner_radii(Corners::all(radius)),
    );
}

pub(in crate::gpui_roll) fn segment(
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

pub(in crate::gpui_roll) fn paint_box(
    camera: &plot::Projection,
    bounds: Bounds<Pixels>,
    extent: f32,
    window: &mut Window,
) {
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
