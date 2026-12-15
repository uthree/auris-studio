//! Touch interaction and GPUI painting for the singer voice map.

use std::sync::Arc;

use auris_session::voice_timbres::VoiceMap;

use crate::gpui::{
    Bounds, Context, Corners, Pixels, Point, Rgba, Window, canvas, div, fill, point, prelude::*,
    px, rgb, size,
};
use crate::gpui_roll::{
    PianoRoll,
    pointer_input::{Pointer, pointer_input},
    timbre_finder::plot::{self, TimbreView},
    timbre_track_colour::default_cluster_color,
};

/// The pointer state shared by the plot's start, move and end events.
pub(super) struct Orbit {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
}

fn viewport(camera: TimbreView, extent: f32, bounds: Bounds<Pixels>) -> plot::Projection {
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

/// Draws the voice map and handles tap-to-audition and drag-to-rotate gestures.
pub(super) fn render(
    map: &Arc<VoiceMap>,
    selected: Option<usize>,
    camera: TimbreView,
    cx: &Context<PianoRoll>,
) -> impl IntoElement {
    let coordinates: Vec<_> = map
        .points()
        .iter()
        .map(|point| {
            [
                point.axes.brightness,
                point.axes.breathiness,
                point.axes.depth,
            ]
        })
        .collect();
    let (positions, extent) = plot::plot_data(&coordinates);
    let positions = Arc::new(positions);
    let painted = positions.clone();
    let painted_camera = camera;
    let colors: Vec<_> = map
        .clusters()
        .iter()
        .map(|&cluster| rgb(default_cluster_color(cluster).0))
        .collect();

    let surface = div()
        .id("voice-map-orbit")
        .relative()
        .w_full()
        .h(px(260.))
        .bg(rgb(0x202733))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let projection = viewport(painted_camera, extent, bounds);
                    paint_box(&projection, bounds, extent, window);
                    let mut markers: Vec<_> = painted
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(index, xyz)| (index, projection.project(xyz)))
                        .collect();
                    markers.sort_by(|a, b| b.1[2].total_cmp(&a.1[2]));
                    for (index, xyz) in markers {
                        let is_selected = selected == Some(index);
                        dot(
                            screen(bounds, xyz),
                            px(if is_selected { 5.5 } else { 3.5 }),
                            if is_selected {
                                rgb(0xf4f6fd)
                            } else {
                                colors[index]
                            },
                            window,
                        );
                    }
                },
            )
            .size_full(),
        );

    pointer_input(surface, cx, move |view, bounds, phase, position, cx| {
        let Some(finder) = view.finder() else { return };
        match phase {
            Pointer::Start => {
                finder.map_orbit = Some(Orbit {
                    start: position,
                    last: position,
                    moving: false,
                });
            }
            Pointer::Move => {
                let Some(orbit) = &mut finder.map_orbit else {
                    return;
                };
                let offset = position - orbit.start;
                if !orbit.moving && offset.x.abs().max(offset.y.abs()) < px(5.) {
                    return;
                }
                orbit.moving = true;
                let delta = position - orbit.last;
                orbit.last = position;
                let mut camera = finder.camera;
                camera.turn(f32::from(delta.x) * 0.5, f32::from(delta.y) * -0.5);
                view.map_camera(camera, cx);
            }
            Pointer::End => {
                let Some(orbit) = finder.map_orbit.take() else {
                    return;
                };
                if !orbit.moving
                    && bounds.contains(&position)
                    && let Some(index) = pick(camera, extent, bounds, position, &positions)
                {
                    view.select_mapped_voice(index, cx);
                }
            }
            Pointer::Cancel => finder.map_orbit = None,
        }
    })
}

fn pick(
    camera: TimbreView,
    extent: f32,
    bounds: Bounds<Pixels>,
    at: Point<Pixels>,
    points: &[[f32; 3]],
) -> Option<usize> {
    let projection = viewport(camera, extent, bounds);
    points
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(index, point)| {
            let xyz = projection.project(point);
            let offset = screen(bounds, xyz) - at;
            let distance = f32::from(offset.x).powi(2) + f32::from(offset.y).powi(2);
            (distance <= 16. * 16.).then_some((index, distance, xyz[2]))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(index, _, _)| index)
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
    let mut path = crate::gpui::PathBuilder::stroke(px(1.));
    path.move_to(screen(bounds, camera.project(points[0])));
    path.line_to(screen(bounds, camera.project(points[1])));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn paint_box(camera: &plot::Projection, bounds: Bounds<Pixels>, extent: f32, window: &mut Window) {
    let corners = camera.corners();
    for (index, corner) in corners.iter().copied().enumerate() {
        for axis in 0..3 {
            let other = index | (1 << axis);
            if index != other {
                segment(
                    camera,
                    bounds,
                    [corner, corners[other]],
                    rgb(0x66748a),
                    window,
                );
            }
        }
    }
    for axis in 0..3 {
        let mut a = [0.; 3];
        let mut b = a;
        a[axis] = -extent;
        b[axis] = extent;
        segment(camera, bounds, [a, b], rgb(0x374151), window);
    }
}
