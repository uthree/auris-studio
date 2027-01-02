//! Wavetable preview shared by both Prism editors.
use super::graph_paint::{area_under, polyline};
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prism::{CustomWaveTableData, FRAMES, sample_cycle_preview};
use gpui::{Hsla, Pixels, Point, canvas, point, prelude::*, px};

pub(super) struct Preview {
    pub(super) amplitudes: [f32; 16],
    cycle: Vec<f32>,
}

impl Preview {
    pub(super) fn new(factory: usize, frame: usize, custom: Option<&CustomWaveTableData>) -> Self {
        let position = frame as f32 / (FRAMES - 1) as f32;
        let cycle = sample_cycle_preview(factory, position, custom, 160);
        let fallback;
        let data = match custom {
            Some(data) => data,
            None => {
                fallback = CustomWaveTableData::from_factory(factory);
                &fallback
            }
        };
        let amplitudes = std::array::from_fn(|h| data.harmonic_at(frame, h).abs().clamp(0., 1.));
        Self { cycle, amplitudes }
    }

    pub(super) fn canvas(self, stroke: Hsla, fill_c: Hsla) -> impl IntoElement {
        let cycle = self.cycle;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let n = cycle.len().max(2);
                let mid = bounds.origin.y + bounds.size.height * 0.5;
                let amp = bounds.size.height * 0.42;
                let pts: Vec<Point<Pixels>> = cycle
                    .iter()
                    .enumerate()
                    .map(|(i, &s)| {
                        let x = bounds.origin.x + bounds.size.width * (i as f32 / (n - 1) as f32);
                        let y = mid - amp * s.clamp(-1.0, 1.0);
                        point(x, y)
                    })
                    .collect();
                area_under(window, &pts, mid, fill_c);
                polyline(window, &pts, px(2.0), stroke);
            },
        )
        .size_full()
    }
}
