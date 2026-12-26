//! Touch interaction and GPUI painting shared by the voice and drum maps.

use crate::gpui_roll::palette;
use std::sync::Arc;

use auris_session::voice_timbres::VoiceMap;

use crate::gpui::{Bounds, Context, Pixels, Point, canvas, div, prelude::*, px, rgb};
use crate::gpui_roll::timbre_finder::surface::{dot, paint_box, screen, segment, viewport};
use crate::gpui_roll::{
    PianoRoll,
    pointer_input::{Pointer, pointer_input},
    timbre_finder::plot::{self, TimbreView},
    timbre_track_colour::default_cluster_color,
};

/// The pointer state shared by the plot's start, move and end events.
pub(in crate::gpui_roll) struct Orbit {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
}

/// Draws the voice map and handles tap-to-audition and drag-to-rotate gestures.
pub(super) fn render(
    map: &Arc<VoiceMap>,
    selected: Option<usize>,
    highlights: Vec<usize>,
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
    render_points(
        &coordinates,
        map.clusters(),
        selected,
        highlights,
        camera,
        false,
        cx,
    )
}

pub(in crate::gpui_roll) fn render_points(
    coordinates: &[[f64; 3]],
    clusters: &[usize],
    selected: Option<usize>,
    highlights: Vec<usize>,
    camera: TimbreView,
    drums: bool,
    cx: &Context<PianoRoll>,
) -> impl IntoElement + use<> {
    let (positions, extent) = plot::plot_data(coordinates);
    let positions = Arc::new(positions);
    let painted = positions.clone();
    let painted_camera = camera;
    let colors: Vec<_> = clusters
        .iter()
        .map(|&cluster| rgb(default_cluster_color(cluster).0))
        .collect();

    let surface = div()
        .id(if drums {
            "drum-map-orbit"
        } else {
            "voice-map-orbit"
        })
        .relative()
        .w_full()
        .h(px(260.))
        .bg(rgb(palette().background))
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
                        let matched = highlights.contains(&index);
                        dot(
                            screen(bounds, xyz),
                            px(if is_selected {
                                5.5
                            } else if matched {
                                4.5
                            } else {
                                3.5
                            }),
                            if is_selected {
                                rgb(palette().text)
                            } else if matched {
                                rgb(palette().accent)
                            } else {
                                colors[index]
                            },
                            window,
                        );
                    }
                    if let Some(at) = selected.and_then(|i| painted.get(i).copied()) {
                        for axis in 0..3 {
                            let mut a = at;
                            let mut b = at;
                            a[axis] -= extent * 0.035;
                            b[axis] += extent * 0.035;
                            segment(&projection, bounds, [a, b], rgb(palette().text), window);
                        }
                    }
                },
            )
            .size_full(),
        );

    pointer_input(surface, cx, move |view, bounds, phase, position, cx| {
        let (gesture, current) = if drums {
            let state = &mut view.timbre_finder.drums;
            (&mut state.orbit, state.camera)
        } else {
            let Some(finder) = view.finder() else { return };
            (&mut finder.map_orbit, finder.camera)
        };
        match phase {
            Pointer::Start => {
                *gesture = Some(Orbit {
                    start: position,
                    last: position,
                    moving: false,
                });
            }
            Pointer::Move => {
                let Some(orbit) = gesture else {
                    return;
                };
                let offset = position - orbit.start;
                if !orbit.moving && offset.x.abs().max(offset.y.abs()) < px(5.) {
                    return;
                }
                orbit.moving = true;
                let delta = position - orbit.last;
                orbit.last = position;
                let mut camera = current;
                camera.turn(f32::from(delta.x) * 0.5, f32::from(delta.y) * -0.5);
                if drums {
                    view.timbre_finder.drums.camera = camera;
                    cx.notify();
                } else {
                    view.map_camera(camera, cx);
                }
            }
            Pointer::End => {
                let Some(orbit) = gesture.take() else {
                    return;
                };
                if !orbit.moving
                    && bounds.contains(&position)
                    && let Some(index) = pick(camera, extent, bounds, position, &positions)
                {
                    if drums {
                        view.select_kit(index, cx);
                    } else {
                        view.select_mapped_voice(index, cx);
                    }
                }
            }
            Pointer::Cancel => *gesture = None,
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
