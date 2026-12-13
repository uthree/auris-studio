//! Playback score data and layer choices for both MIDI editors.
use auris_i18n::Key;
use auris_session::prelude::*;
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
            clip.sounding_notes_with_meter(
                project.tempo_map.bpm_at(clip.start),
                project.signatures.clone(),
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
