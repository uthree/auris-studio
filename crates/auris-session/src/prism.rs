//! Session-layer bridge for the flagship **Prism** synthesiser (`auris.synth.prism`).
//!
//! Frontends (`auris-gpui`, `auris-cli`, `auris-toolbox`) never depend on `auris-synth` or
//! `auris-io` directly. This module re-exports Prism's serialisable patch vocabulary, waveform
//! preview helpers, and WAV wavetable import commands through the session boundary.

use std::path::Path;

use auris_core::TrackId;
use auris_core::synth_monitor::SYNTH_OSC_COUNT;

pub use auris_synth::prism::filter::{FilterModel, FilterRouting};
pub use auris_synth::prism::fx_rack::{FX_SLOT_COUNT, FxKind};
pub use auris_synth::prism::lfo::{MAX_MSEG_POINTS, MsegPoint, MsegPreset, MsegShape};
pub use auris_synth::prism::matrix::{
    MAX_MOD_ROUTES, ModRoute, ModSource, PrismPatch, default_fx_order, default_lfo_shapes,
};
pub use auris_synth::prism::spectral::SpectralWarpMode;
pub use auris_synth::prism::tables::{
    CUSTOM_MAX_HARMONICS, CustomWaveTableData, FACTORY_TABLE_CHOICES, FACTORY_TABLE_COUNT, FRAMES,
    sample_cycle_preview,
};
pub use auris_synth::prism::warp::WarpMode;

use crate::{Session, SessionError};

/// Stable registry identifier of the Prism synthesiser.
pub const PRISM_ID: &str = auris_synth::Prism::ID;

impl Session {
    /// Returns the decoded [`PrismPatch`] for `track`, falling back to defaults if none is stored.
    pub fn prism_patch(&self, track: TrackId) -> PrismPatch {
        self.instrument_extra(track)
            .map(PrismPatch::from_extra)
            .unwrap_or_default()
    }

    /// Replaces `track`'s [`PrismPatch`] with live lock-free audio-thread update and one undo step.
    pub fn set_prism_patch(
        &mut self,
        track: TrackId,
        patch: &PrismPatch,
    ) -> Result<bool, SessionError> {
        self.set_instrument_extra(track, patch.to_extra())
    }

    /// Swaps adjacent effects in a Prism rack as one undoable live edit.
    /// Invalid slots and stale requests for a different instrument are ignored.
    pub fn move_prism_fx(
        &mut self,
        track: TrackId,
        from: usize,
        to: usize,
    ) -> Result<bool, SessionError> {
        if from.max(to) >= FX_SLOT_COUNT
            || from.abs_diff(to) != 1
            || self
                .project()
                .track(track)
                .and_then(|t| t.kind.as_instrument())
                .is_none_or(|t| t.instrument_id != PRISM_ID)
        {
            return Ok(false);
        }
        let mut patch = self.prism_patch(track);
        patch.fx_order.swap(from, to);
        self.set_prism_patch(track, &patch)
    }

    /// Decodes an audio file (WAV, FLAC, MP3, etc.) into a band-limited custom wavetable and
    /// assigns it to Prism oscillator `osc_index` (`0..3`) with one undo step and zero graph rebuild.
    pub fn import_prism_wavetable(
        &mut self,
        track: TrackId,
        osc_index: usize,
        path: &Path,
        frame_size: Option<usize>,
    ) -> Result<CustomWaveTableData, SessionError> {
        if osc_index >= SYNTH_OSC_COUNT {
            return Err(SessionError::PluginState(format!(
                "invalid oscillator index {osc_index}; expected 0..{SYNTH_OSC_COUNT}"
            )));
        }
        let decoded = auris_io::decode_audio_file(path)?;
        let mono = downmix_mono(&decoded.buffer);
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom")
            .to_string();
        let table = CustomWaveTableData::from_pcm(name, &mono, frame_size);
        let mut patch = self.prism_patch(track);
        patch.custom_tables[osc_index] = Some(table.clone());
        self.set_prism_patch(track, &patch)?;
        Ok(table)
    }

    /// Clears a custom wavetable from Prism oscillator `osc_index` (`0..3`), reverting to the
    /// factory bank.
    pub fn clear_prism_wavetable(
        &mut self,
        track: TrackId,
        osc_index: usize,
    ) -> Result<bool, SessionError> {
        if osc_index >= SYNTH_OSC_COUNT {
            return Err(SessionError::PluginState(format!(
                "invalid oscillator index {osc_index}; expected 0..{SYNTH_OSC_COUNT}"
            )));
        }
        let mut patch = self.prism_patch(track);
        if patch.custom_tables[osc_index].is_none() {
            return Ok(false);
        }
        patch.custom_tables[osc_index] = None;
        self.set_prism_patch(track, &patch)
    }
}

fn downmix_mono(buffer: &auris_core::AudioBuffer) -> Vec<f32> {
    let channels = buffer.channels();
    if channels.is_empty() {
        return Vec::new();
    }
    let frames = channels[0].len();
    let inv = 1.0 / channels.len() as f32;
    let mut mono = vec![0.0f32; frames];
    for ch in channels {
        for (dst, &s) in mono.iter_mut().zip(ch.iter().take(frames)) {
            *dst += s * inv;
        }
    }
    mono
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, SessionOptions};

    #[test]
    fn importing_a_wav_wavetable_updates_prism_live_and_undoes_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("SerumSaw.wav");
        let mut buf = auris_core::AudioBuffer::new(1, 2_048 * 2, 48_000.0);
        for i in 0..2_048 {
            buf.channel_mut(0)[i] = (std::f32::consts::TAU * i as f32 / 2_048.0).sin();
            buf.channel_mut(0)[2_048 + i] =
                (std::f32::consts::TAU * 2.0 * i as f32 / 2_048.0).sin();
        }
        auris_io::write_wav(&wav_path, &buf, &auris_io::WavExportSettings::default()).unwrap();

        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_instrument_track("Prism", PRISM_ID).unwrap();

        let imported = session
            .import_prism_wavetable(track, 0, &wav_path, None)
            .unwrap();
        assert_eq!(imported.name, "SerumSaw");
        assert_eq!(imported.frames.len(), FRAMES);
        assert_eq!(
            session.prism_patch(track).custom_tables[0]
                .as_ref()
                .map(|t| t.name.as_str()),
            Some("SerumSaw")
        );

        assert_eq!(session.undo(), Some(Edit::SetPluginState));
        assert!(session.prism_patch(track).custom_tables[0].is_none());
        assert_eq!(session.redo(), Some(Edit::SetPluginState));
        assert!(session.prism_patch(track).custom_tables[0].is_some());

        assert!(session.clear_prism_wavetable(track, 0).unwrap());
        assert!(session.prism_patch(track).custom_tables[0].is_none());
    }
}
