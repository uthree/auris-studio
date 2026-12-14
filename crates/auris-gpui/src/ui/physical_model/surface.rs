//! Shared projection of a resonating body or its partial history.
use super::super::physical_stage::{PLATE, body_surface, decay_surface, newest_voice};
use super::super::{paint, physical_bodies::polygon};
use super::*;
use auris_session::MOTION_PARTIALS;
use gpui::{Window, point};

pub(super) struct Surface {
    values: Vec<f32>,
    columns: usize,
    decay: bool,
}

impl Surface {
    pub(super) fn board(frame: &MotionFrame, gain: f32, aspect: f32) -> Self {
        Self {
            values: body_surface(&frame.body, aspect, gain),
            columns: PLATE.0,
            decay: false,
        }
    }

    pub(super) fn new(view: &PhysicalView, frame: &MotionFrame, aspect: Option<f32>) -> Self {
        match (view.resonance, aspect) {
            (Resonance::Body, Some(ratio)) => Self::board(frame, view.gain, ratio),
            _ => {
                let pitch = newest_voice(frame).map_or(f32::from(view.pitch), |v| v.pitch);
                Self {
                    values: decay_surface(&view.history, pitch),
                    columns: MOTION_PARTIALS,
                    decay: true,
                }
            }
        }
    }

    // Stretch each column from the curved inner rim to the lower edge. The modal
    // coefficients come from the radiator, the spatial basis is illustrative.
    pub(super) fn paint(
        &self,
        window: &mut Window,
        rim: &[Point<Pixels>],
        base: impl Fn(Pixels, Pixels) -> Pixels,
        color: Hsla,
    ) {
        let left = rim[0].x;
        let width = rim[rim.len() - 1].x - left;
        if width < px(1.) || self.values.iter().all(|&v| v == 0.) {
            return;
        }
        let rows = self.values.len() / self.columns;
        let depths: Vec<_> = (0..self.columns)
            .map(|i| {
                let t = i as f32 / (self.columns - 1) as f32;
                let x = left + width * (0.022 + 0.956 * t);
                let j = rim.partition_point(|p| p.x < x);
                let (a, b) = (rim[j - 1], rim[j]);
                let y = a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x));
                let bottom = base(x, y);
                (x, bottom, bottom - y - width * 0.016)
            })
            .collect();
        let mut line = Vec::with_capacity(2 * self.columns);
        let mut rest = Vec::with_capacity(self.columns);
        for (row, samples) in self.values.chunks_exact(self.columns).enumerate() {
            let t = row as f32 / (rows - 1) as f32;
            let depth = if self.decay { 0.76 * (1. - t) } else { t };
            line.clear();
            rest.clear();
            let mut peak = 0_f32;
            for (&value, &(x, base, height)) in samples.iter().zip(&depths) {
                let y = base - height * depth;
                let scale = if self.decay { 0.21 } else { 0.16 };
                line.push(point(
                    x,
                    base - height * (depth + scale * value).clamp(0., 1.),
                ));
                rest.push(point(x, y));
                peak = peak.max(value.abs());
            }
            if peak > 0. {
                paint::polyline(window, &line, px(1.2), color.opacity(0.14 + 0.64 * peak));
                line.extend(rest.iter().rev().copied());
                polygon(window, &line, color.opacity(0.04 + 0.16 * peak));
            }
        }
    }
}

fn hue(pitch: f32) -> f32 {
    pitch.round().rem_euclid(12.) / 12.
}

pub(in crate::ui) fn color(theme: &Theme, pitch: f32) -> Hsla {
    let light = theme.atelier.colors.sunken.l > 0.5;
    gpui::hsla(hue(pitch), 0.88, if light { 0.36 } else { 0.68 }, 1.)
}

#[cfg(test)]
mod tests {
    use super::super::super::physical_stage::GRAND_ASPECT;
    use super::*;
    #[test]
    fn semitones_divide_the_hue_circle_evenly() {
        for pitch in 21..=96 {
            let p = pitch as f32;
            assert_eq!(hue(p), hue(p + 12.));
            assert!(((hue(p + 1.) - hue(p)).rem_euclid(1.) - 1. / 12.).abs() < 1e-6);
        }
    }

    #[test]
    fn grand_uses_the_observed_board_and_newest_notes_partial_history() {
        let mut view = PhysicalView::default();
        let mut frame = MotionFrame {
            active: 1,
            ..Default::default()
        };
        frame.body[0] = 0.01;
        frame.voices[0].pitch = 67.;
        frame.voices[0].level = 0.5;
        frame.voices[0].partials[2] = 0.3;
        view.accept_frame(frame);
        let board = Surface::new(&view, &frame, Some(GRAND_ASPECT));
        assert!(board.values.iter().any(|&v| v > 0.));
        assert!(board.values[..PLATE.0].iter().all(|&v| v == 0.));
        view.resonance = Resonance::Decay;
        let decay = Surface::new(&view, &frame, Some(GRAND_ASPECT));
        let latest = decay.values.last_chunk::<MOTION_PARTIALS>().unwrap();
        assert_eq!(latest[2], 1.);
        assert_eq!(latest[0], 0.);
    }
}
