//! Presentation shared by the desktop clip menu and Android clip controls.

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{ClipId, FadeCurve, Session};

/// The options that apply to a single audio clip.
pub(super) struct AudioClipOptions {
    pub(super) can_crossfade: bool,
    pub(super) fade_in: Option<FadeCurve>,
    pub(super) fade_out: Option<FadeCurve>,
    pub(super) follows_tempo: bool,
    pub(super) source_bpm: Option<f64>,
    pub(super) suggested_bpm: f64,
}

impl AudioClipOptions {
    /// Reads the current clip and its overlap from the open session.
    pub(super) fn read(session: &Session, id: ClipId) -> Option<Self> {
        let project = session.project();
        let clip = project.audio_clip(id)?;
        Some(Self {
            can_crossfade: session.crossfade_partner(id).is_some(),
            fade_in: (clip.fade_in_frames > 0).then_some(clip.fade_in_curve),
            fade_out: (clip.fade_out_frames > 0).then_some(clip.fade_out_curve),
            follows_tempo: clip.follows_tempo,
            source_bpm: clip.source_bpm,
            suggested_bpm: clip
                .source_bpm
                .unwrap_or_else(|| project.tempo_map.bpm_at(clip.anchored_at())),
        })
    }

    /// The recorded tempo shown in the menu, including when it is unknown.
    pub(super) fn source_tempo_label(&self, language: Language) -> String {
        match self.source_bpm {
            Some(bpm) => messages::clip_source_tempo(language, bpm),
            None => messages::clip_source_tempo_unknown(language),
        }
    }
}

/// The fade shapes and their labels in menu order.
pub(super) const FADE_SHAPES: [(FadeCurve, Key); 2] = [
    (FadeCurve::Linear, Key::MenuFadeLinear),
    (FadeCurve::EqualPower, Key::MenuFadeEqualPower),
];

/// Accepts a positive recorded tempo, or an empty field to forget it.
pub(super) fn parse_source_tempo(text: &str) -> Result<Option<f64>, ()> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let bpm = text.parse::<f64>().map_err(|_| ())?;
    if bpm.is_finite() && bpm > 0.0 {
        Ok(Some(bpm))
    } else {
        Err(())
    }
}
