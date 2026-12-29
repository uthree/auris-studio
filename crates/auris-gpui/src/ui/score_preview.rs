//! Playback score data and layer choices for both MIDI editors.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{Hsla, Pixels, Window, point, px};
use std::ops::RangeInclusive;
use std::sync::Arc;

/// The score shown by either MIDI editor.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum ScoreLayer {
    /// Stored notes, with all editing gestures available.
    #[default]
    Source,
    /// Editable stored notes with playback notes layered over them for comparison.
    Overlay,
    /// Playback notes, including generated articulations and loop passes.
    Performed,
}

/// One selected clip's performance, shared by paints until the document changes.
pub(crate) struct ScorePreview {
    pub(super) revision: u64,
    pub(super) clip: ClipId,
    pub(super) notes: Arc<Vec<Note>>,
    pub(super) bend: Arc<Vec<CurvePoint>>,
}

impl ScoreLayer {
    pub(super) const TABS: [(Self, &'static str, Key); 3] = [
        (ScoreLayer::Source, "score-source", Key::ScoreSource),
        (ScoreLayer::Overlay, "score-overlay", Key::ScoreOverlay),
        (
            ScoreLayer::Performed,
            "score-performed",
            Key::ScorePerformed,
        ),
    ];
    pub(super) fn editable(self) -> bool {
        self != Self::Performed
    }
    pub(super) fn compares(self, clip: &MidiClip) -> bool {
        self == Self::Overlay && (clip.is_looped() || !clip.transforms.is_empty())
    }
}
impl ScorePreview {
    pub(super) fn new(clip: &MidiClip, project: &Project, revision: u64) -> Self {
        let notes: Arc<Vec<Note>> = Arc::new(
            clip.sounding_notes_with_harmony(
                project.tempo_map.bpm_at(clip.start),
                project.signatures.clone(),
                Some(project.harmony.clone()),
            )
            .collect(),
        );
        let bend = Arc::new(
            clip.sounding_performance_curve_events(
                ClipCurve::Bend,
                auris_session::prelude::CURVE_STEP,
                &project.tempo_map,
                &project.signatures,
            )
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_iter()
            .map(|(at, value)| CurvePoint { at, value })
            .collect(),
        );

        Self {
            revision,
            clip: clip.id,
            notes,
            bend,
        }
    }
}

/// Geometry of a chromatic roll, with the visible range in clip-local ticks.
pub(super) struct PitchTrace {
    pub(super) visible: RangeInclusive<Ticks>,
    pub(super) top_pitch: u8,
    pub(super) top: Pixels,
    pub(super) row_height: Pixels,
    pub(super) color: Hsla,
}

impl PitchTrace {
    pub(super) fn paint(
        &self,
        window: &mut Window,
        notes: &[Note],
        bend: &[CurvePoint],
        x: impl Fn(Ticks) -> Pixels,
    ) {
        if bend.is_empty() {
            return;
        }
        let mut drawn = Vec::new();
        for note in notes {
            let start = note.start.max(*self.visible.start());
            let end = (note.end() - Ticks(1)).min(*self.visible.end());
            if start >= end {
                continue;
            }
            drawn.clear();
            drawn.extend(bend_segment(bend, start, end).map(|(at, value)| {
                let row = f32::from(self.top_pitch) - (f32::from(note.pitch) + value) + 0.5;
                point(x(at), self.top + self.row_height * row)
            }));
            super::graph_paint::polyline(window, &drawn, px(1.5), self.color);
        }
    }
}

/// Include interpolated endpoints even when the entire visible span falls between samples.
fn bend_segment(
    bend: &[CurvePoint],
    start: Ticks,
    end: Ticks,
) -> impl Iterator<Item = (Ticks, f32)> + '_ {
    let first = bend.partition_point(|p| p.at <= start);
    let last = bend.partition_point(|p| p.at < end);
    let sample = |at, index: usize| {
        curve_at(
            &bend[index.saturating_sub(1)..(index + 1).min(bend.len())],
            at,
        )
    };
    std::iter::once((start, sample(start, first)))
        .chain(bend[first..last].iter().map(|p| (p.at, p.value)))
        .chain(std::iter::once((end, sample(end, last))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pitch_trace_interpolates_visible_edges_and_keeps_each_interior_sample_once() {
        let bend = [(10, 0.), (20, 2.), (30, 0.)].map(|(at, value)| CurvePoint {
            at: Ticks(at),
            value,
        });
        for (left, right) in [
            (0, 5),
            (0, 40),
            (10, 30),
            (15, 25),
            (16, 19),
            (20, 21),
            (30, 40),
        ] {
            let points = bend_segment(&bend, Ticks(left), Ticks(right)).collect::<Vec<_>>();
            let mut expected = vec![Ticks(left)];
            expected.extend(
                bend.iter()
                    .map(|p| p.at)
                    .filter(|&t| t > Ticks(left) && t < Ticks(right)),
            );
            expected.push(Ticks(right));
            assert_eq!(
                points,
                expected
                    .into_iter()
                    .map(|t| (t, curve_at(&bend, t)))
                    .collect::<Vec<_>>()
            );
        }
    }
}
