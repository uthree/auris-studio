//! Session-layer bridge for the flagship **Prism** synthesiser (`auris.synth.prism`).
//!
//! Frontends (`auris-gpui`, `auris-cli`, `auris-toolbox`) never depend on `auris-synth` or
//! `auris-io` directly. This module re-exports Prism's serialisable patch vocabulary, waveform
//! preview helpers, and WAV wavetable import commands through the session boundary.

use std::path::Path;

use auris_core::TrackId;
use auris_core::synth_monitor::SYNTH_OSC_COUNT;

pub use auris_synth::prism::envelope::shape_curve;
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

/// Common modulation targets presented when cycling target keys in the Mod Matrix.
const COMMON_MOD_TARGETS: &[&str] = &[
    "filter1_cutoff",
    "filter1_resonance",
    "filter1_morph",
    "filter1_drive",
    "filter2_cutoff",
    "filter2_resonance",
    "filter2_morph",
    "osc1_position",
    "osc1_warp",
    "osc1_spec_warp",
    "osc1_detune",
    "osc1_fine",
    "osc1_pan",
    "osc1_level",
    "osc2_position",
    "osc2_warp",
    "osc2_spec_warp",
    "osc2_level",
    "osc3_position",
    "osc3_warp",
    "osc3_level",
    "sub_level",
    "noise_level",
    "lfo1_rate",
    "lfo2_rate",
    "fx_dist_drive",
    "fx_dist_mix",
    "fx_dim_mix",
    "fx_phaser_center",
    "fx_phaser_mix",
    "fx_flanger_depth",
    "fx_chorus_mix",
    "fx_delay_mix",
    "fx_reverb_mix",
    "fx_ott_depth",
    "level",
];

/// A single operation on the Prism modulation matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatrixEdit {
    /// Append the default LFO to cutoff route.
    Add,
    /// Cycle the primary modulation source.
    Source(usize),
    /// Cycle the destination parameter.
    Target(usize),
    /// Reduce depth by ten percentage points.
    Decrease(usize),
    /// Increase depth by ten percentage points.
    Increase(usize),
    /// Switch between unipolar and bipolar.
    Polarity(usize),
    /// Cycle the auxiliary depth multiplier.
    Auxiliary(usize),
    /// Toggle bypass without deleting the route.
    Bypass(usize),
    /// Delete one route.
    Remove(usize),
}

impl MatrixEdit {
    fn apply(self, routes: &mut Vec<ModRoute>) -> bool {
        use MatrixEdit::*;
        let idx = match self {
            Add => {
                if routes.len() >= MAX_MOD_ROUTES {
                    return false;
                }
                routes.push(ModRoute::new(ModSource::Lfo1, "filter1_cutoff", 0.35));
                return true;
            }
            Source(i) | Target(i) | Decrease(i) | Increase(i) | Polarity(i) | Auxiliary(i)
            | Bypass(i) | Remove(i) => i,
        };
        let Some(route) = routes.get_mut(idx) else {
            return false;
        };
        match self {
            Add => unreachable!(),
            Source(_) => {
                route.source = ModSource::ALL[(route.source.index() + 1) % ModSource::COUNT]
            }
            Target(_) => {
                let pos = COMMON_MOD_TARGETS
                    .iter()
                    .position(|&key| key == route.target)
                    .unwrap_or(0);
                route.target = COMMON_MOD_TARGETS[(pos + 1) % COMMON_MOD_TARGETS.len()].to_owned();
            }
            Decrease(_) => route.amount = (route.amount - 0.1).clamp(-1., 1.),
            Increase(_) => route.amount = (route.amount + 0.1).clamp(-1., 1.),
            Polarity(_) => route.bipolar = !route.bipolar,
            Auxiliary(_) => {
                route.aux_source = match route.aux_source {
                    None => Some(ModSource::ModWheel),
                    Some(ModSource::ModWheel) => Some(ModSource::Macro1),
                    Some(ModSource::Macro1) => Some(ModSource::Velocity),
                    Some(ModSource::Velocity) => Some(ModSource::Expression),
                    _ => None,
                }
            }
            Bypass(_) => route.bypass = !route.bypass,
            Remove(_) => {
                routes.remove(idx);
            }
        }
        true
    }
}

/// An edit to one of Prism's LFO shapes.
#[derive(Clone, Copy)]
pub enum LfoEdit {
    /// Replace the curve with a factory shape.
    Preset(MsegPreset),
    /// Insert or move a point, or remove a nearby interior point.
    Point {
        /// Normalised phase.
        x: f32,
        /// Normalised value.
        y: f32,
        /// Delete instead of inserting or moving.
        remove: bool,
    },
}

/// Inserts or removes an MSEG node on canvas click / double-click.
fn edit_mseg_on_click(shape: &mut MsegShape, x: f32, y: f32, double_click: bool) -> bool {
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    // Double-click near an interior node removes it.
    if double_click {
        if shape.points.len() <= 2 {
            return false;
        }
        let hit = shape
            .points
            .iter()
            .enumerate()
            .skip(1)
            .take(shape.points.len().saturating_sub(2))
            .min_by(|(_, a), (_, b)| {
                let da = (a.x - x).hypot(a.y - y);
                let db = (b.x - x).hypot(b.y - y);
                da.total_cmp(&db)
            })
            .filter(|(_, pt)| (pt.x - x).hypot(pt.y - y) < 0.09)
            .map(|(i, _)| i);
        if let Some(index) = hit {
            shape.points.remove(index);
            return true;
        }
        return false;
    }

    // Single click near an existing point moves its vertical value (and x if interior).
    if let Some((idx, _)) = shape
        .points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.x - x)
                .hypot(a.y - y)
                .total_cmp(&(b.x - x).hypot(b.y - y))
        })
        .filter(|(_, pt)| (pt.x - x).hypot(pt.y - y) < 0.06)
    {
        let last = shape.points.len() - 1;
        if idx > 0 && idx < last {
            let min_x = shape.points[idx - 1].x + 0.01;
            let max_x = shape.points[idx + 1].x - 0.01;
            // Vertical steps can have equal or very close neighbours.
            if min_x <= max_x {
                shape.points[idx].x = x.clamp(min_x, max_x);
            }
        }
        shape.points[idx].y = y;
        return true;
    }

    if shape.points.len() >= MAX_MSEG_POINTS {
        return false;
    }
    shape.points.push(MsegPoint::new(x, y, 0.0));
    shape.points.sort_by(|a, b| a.x.total_cmp(&b.x));
    true
}

impl Session {
    /// Change one Prism LFO without rebuilding the graph. Each gesture has its own undo step.
    pub fn edit_prism_lfo(
        &mut self,
        track: TrackId,
        lfo: usize,
        edit: LfoEdit,
    ) -> Result<bool, SessionError> {
        if self
            .project()
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .is_none_or(|t| t.instrument_id != PRISM_ID)
        {
            return Ok(false);
        }
        let mut patch = self.prism_patch(track);
        let Some(shape) = patch.lfo_shapes.get_mut(lfo) else {
            return Ok(false);
        };
        match edit {
            LfoEdit::Preset(preset) => *shape = MsegShape::preset(preset),
            LfoEdit::Point { x, y, remove } => {
                if !edit_mseg_on_click(shape, x, y, remove) {
                    return Ok(false);
                }
            }
        }
        self.set_discrete_instrument_extra(track, patch.to_extra())
    }

    /// Apply one matrix action to the rendered revision, keeping unrelated patch data.
    pub fn edit_prism_matrix(
        &mut self,
        track: TrackId,
        revision: u64,
        edit: MatrixEdit,
    ) -> Result<bool, SessionError> {
        if self.revision() != revision
            || self
                .project()
                .track(track)
                .and_then(|t| t.kind.as_instrument())
                .is_none_or(|t| t.instrument_id != PRISM_ID)
        {
            return Ok(false);
        }
        let mut patch = self.prism_patch(track);
        if !edit.apply(&mut patch.modulations) {
            return Ok(false);
        }
        self.set_discrete_instrument_extra(track, patch.to_extra())
    }

    /// Assign a source to a parameter, or deepen and enable the existing route.
    /// Each assignment is a discrete undo step, including consecutive taps.
    pub fn bind_prism_modulation(
        &mut self,
        track: TrackId,
        revision: u64,
        source: ModSource,
        key: &str,
    ) -> Result<bool, SessionError> {
        if revision != self.revision()
            || self
                .project()
                .track(track)
                .and_then(|t| t.kind.as_instrument())
                .is_none_or(|t| t.instrument_id != PRISM_ID)
            || !self
                .instrument_controls(track)
                .iter()
                .any(|d| d.key == key && !d.read_only)
        {
            return Ok(false);
        }
        let mut patch = self.prism_patch(track);
        let routes = &mut patch.modulations;
        if let Some(route) = routes
            .iter_mut()
            .find(|r| r.source == source && r.target == key)
        {
            route.bypass = false;
            route.amount = (route.amount + 0.25).clamp(-1., 1.);
        } else if routes.len() < MAX_MOD_ROUTES {
            routes.push(ModRoute::new(source, key.to_owned(), 0.35));
        } else {
            return Ok(false);
        }
        self.set_discrete_instrument_extra(track, patch.to_extra())
    }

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
        self.set_discrete_instrument_extra(track, patch.to_extra())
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
        let table = decode_wavetable(path, frame_size)?;
        self.replace_prism_wavetable(track, osc_index, Some(table.clone()))?;
        Ok(table)
    }

    /// Apply a decoded table or restore the factory bank in one undoable edit.
    pub fn replace_prism_wavetable(
        &mut self,
        track: TrackId,
        osc_index: usize,
        table: Option<CustomWaveTableData>,
    ) -> Result<bool, SessionError> {
        if osc_index >= SYNTH_OSC_COUNT {
            return Err(SessionError::PluginState(format!(
                "invalid oscillator index {osc_index}"
            )));
        }
        if self
            .project()
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .is_none_or(|t| t.instrument_id != PRISM_ID)
        {
            return Ok(false);
        }
        let mut patch = self.prism_patch(track);
        if table.is_none() && patch.custom_tables[osc_index].is_none() {
            return Ok(false);
        }
        patch.custom_tables[osc_index] = table;
        self.set_discrete_instrument_extra(track, patch.to_extra())
    }

    /// Cycle one harmonic, copying the selected factory table on the first edit.
    pub fn step_prism_harmonic(
        &mut self,
        track: TrackId,
        osc: usize,
        factory: usize,
        frame: usize,
        harmonic: usize,
    ) -> Result<bool, SessionError> {
        if osc >= SYNTH_OSC_COUNT
            || factory >= FACTORY_TABLE_COUNT
            || frame >= FRAMES
            || harmonic >= CUSTOM_MAX_HARMONICS
        {
            return Ok(false);
        }
        let mut data = self.prism_patch(track).custom_tables[osc]
            .take()
            .unwrap_or_else(|| CustomWaveTableData::from_factory(factory));
        let current = data.harmonic_at(frame, harmonic).abs();
        let stepped = if current < 0.15 {
            0.35
        } else if current < 0.55 {
            0.75
        } else if current < 0.9 {
            1.0
        } else {
            0.0
        };
        data.set_harmonic(frame, harmonic, stepped);
        self.replace_prism_wavetable(track, osc, Some(data))
    }

    /// Clears a custom wavetable from Prism oscillator `osc_index` (`0..3`), reverting to the
    /// factory bank.
    pub fn clear_prism_wavetable(
        &mut self,
        track: TrackId,
        osc_index: usize,
    ) -> Result<bool, SessionError> {
        self.replace_prism_wavetable(track, osc_index, None)
    }
}

/// Decode audio into an owned Prism table without holding the live session.
pub fn decode_wavetable(
    path: &Path,
    frame_size: Option<usize>,
) -> Result<CustomWaveTableData, SessionError> {
    let decoded = auris_io::decode_audio_file(path)?;
    let mono = downmix_mono(&decoded.buffer);
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom")
        .to_string();
    Ok(CustomWaveTableData::from_pcm(name, &mono, frame_size))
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
    fn prism_direct_binding_rejects_stale_taps_and_undoes_each_step() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_instrument_track("Prism", PRISM_ID).unwrap();
        let start = session.revision();
        let source = ModSource::Macro4;
        let key = "osc3_position";
        let count = session.prism_patch(track).modulations.len();
        assert!(
            !session
                .bind_prism_modulation(track, start, source, "invalid")
                .unwrap()
        );
        assert!(
            session
                .bind_prism_modulation(track, start, source, key)
                .unwrap()
        );
        assert!(
            !session
                .bind_prism_modulation(track, start, source, key)
                .unwrap()
        );
        assert!(
            session
                .bind_prism_modulation(track, session.revision(), source, key)
                .unwrap()
        );
        let patch = session.prism_patch(track);
        assert_eq!(patch.modulations.len(), count + 1);
        assert!((patch.modulations[count].amount - 0.60).abs() < 1e-5);
        session.undo().unwrap();
        assert_eq!(session.prism_patch(track).modulations[count].amount, 0.35);
        session.undo().unwrap();
        assert_eq!(session.prism_patch(track).modulations.len(), count);
    }

    #[test]
    fn mseg_click_adds_moves_and_double_click_removes_points() {
        let mut shape = MsegShape::preset(MsegPreset::Triangle);
        assert_eq!(shape.points.len(), 3);
        assert!(edit_mseg_on_click(&mut shape, 0.25, 0.8, false));
        assert_eq!(shape.points.len(), 4);
        assert!(edit_mseg_on_click(&mut shape, 0.25, 0.8, true));
        assert_eq!(shape.points.len(), 3);
    }

    #[test]
    fn closely_spaced_steps_keep_their_phase_when_edited() {
        let mut shape = MsegShape::preset(MsegPreset::Triangle);
        shape.points = vec![
            MsegPoint::new(0.5, 0., 0.),
            MsegPoint::new(0.501, 0.5, 0.),
            MsegPoint::new(0.502, 1., 0.),
        ];
        assert!(edit_mseg_on_click(&mut shape, 0.501, 0.51, false));
        assert_eq!(shape.points[1].x, 0.501);
        assert_eq!(shape.points[1].y, 0.51);
    }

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
