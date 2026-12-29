//! Reorderable 8-slot internal effects rack for Prism, reusing `auris-dsp`'s real-time effects.
//!
//! Every enabled effect runs post-voice-sum inside Prism, ordered by [`super::PrismPatch::fx_order`]
//! (swappable live without rebuilding the render graph). Every exposed FX control is an ordinary
//! Prism [`auris_core::ParamDescriptor`] so both DAW automation and Prism's own modulation matrix
//! (Macros, LFOs, Randoms, Envelopes, MIDI controllers) can drive FX parameters directly.

use auris_core::{AudioBuffer, Effect, Parameterized, PrepareContext, ProcessContext};
use auris_dsp::{
    Chorus, Delay, Distortion, Flanger, HyperDimension, MultibandCompressor, Phaser, Reverb,
};
use serde::{Deserialize, Serialize};

/// Number of reorderable effect modules in Prism's internal FX rack.
pub const FX_SLOT_COUNT: usize = 8;

/// Identifier of one module inside Prism's internal effects rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxKind {
    /// Waveshaping distortion (Soft / Hard / Fold / Bitcrush).
    Distortion,
    /// Serum-style Hyper chorus + Dimension stereo expander.
    Dimension,
    /// Multi-stage all-pass phaser.
    Phaser,
    /// Short feedback delay flanger.
    Flanger,
    /// Quadrature stereo chorus.
    Chorus,
    /// Stereo tempo-synced or free echo delay.
    Delay,
    /// Schroeder room reverb.
    Reverb,
    /// Three-band OTT-style upward/downward multiband compressor.
    Multiband,
}

impl FxKind {
    /// Default processing order (classic modern synth chain: Distortion → Space/Mod → Delay/Reverb → OTT).
    pub const DEFAULT_ORDER: [Self; FX_SLOT_COUNT] = [
        Self::Distortion,
        Self::Dimension,
        Self::Phaser,
        Self::Flanger,
        Self::Chorus,
        Self::Delay,
        Self::Reverb,
        Self::Multiband,
    ];

    /// Stable slot index (`0..FX_SLOT_COUNT`).
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Distortion => 0,
            Self::Dimension => 1,
            Self::Phaser => 2,
            Self::Flanger => 3,
            Self::Chorus => 4,
            Self::Delay => 5,
            Self::Reverb => 6,
            Self::Multiband => 7,
        }
    }
}

/// Normalises any user-supplied order so every [`FxKind`] appears at most once and all missing
/// kinds are appended in default order.
pub fn normalise_fx_order(order: &[FxKind]) -> [FxKind; FX_SLOT_COUNT] {
    let mut out = [FxKind::Distortion; FX_SLOT_COUNT];
    let mut seen = [false; FX_SLOT_COUNT];
    let mut len = 0usize;
    for &kind in order {
        let idx = kind.index();
        if !seen[idx] && len < FX_SLOT_COUNT {
            seen[idx] = true;
            out[len] = kind;
            len += 1;
        }
    }
    for kind in FxKind::DEFAULT_ORDER {
        let idx = kind.index();
        if !seen[idx] && len < FX_SLOT_COUNT {
            seen[idx] = true;
            out[len] = kind;
            len += 1;
        }
    }
    out
}

/// Resolved (post-modulation) settings handed to [`FxRack::process`] once per audio block.
#[derive(Clone, Copy, Debug)]
pub struct FxRackParams {
    /// Enable flags indexed by [`FxKind::index`].
    pub enabled: [bool; FX_SLOT_COUNT],
    // Distortion
    /// Distortion mode (`0..=3`).
    pub dist_mode: f32,
    /// Distortion drive in dB (`0..=48`).
    pub dist_drive_db: f32,
    /// Distortion mix (`0..=1`).
    pub dist_mix: f32,
    // Hyper Dimension
    /// Hyper detune (`0..=1`).
    pub dim_detune: f32,
    /// Hyper chorus mix (`0..=1`).
    pub dim_hyper_mix: f32,
    /// Dimension size (`0..=1`).
    pub dim_size: f32,
    /// Dimension mix (`0..=1`).
    pub dim_mix: f32,
    // Phaser
    /// Phaser rate in Hz.
    pub phaser_rate: f32,
    /// Phaser depth (`0..=1`).
    pub phaser_depth: f32,
    /// Phaser centre frequency in Hz.
    pub phaser_center: f32,
    /// Phaser feedback (`-0.9..=0.9`).
    pub phaser_feedback: f32,
    /// Phaser mix (`0..=1`).
    pub phaser_mix: f32,
    // Flanger
    /// Flanger rate in Hz.
    pub flanger_rate: f32,
    /// Flanger depth in ms.
    pub flanger_depth: f32,
    /// Flanger feedback (`-0.92..=0.92`).
    pub flanger_feedback: f32,
    /// Flanger mix (`0..=1`).
    pub flanger_mix: f32,
    // Chorus
    /// Chorus rate in Hz.
    pub chorus_rate: f32,
    /// Chorus depth in ms.
    pub chorus_depth: f32,
    /// Chorus mix (`0..=1`).
    pub chorus_mix: f32,
    // Delay
    /// Delay time in ms.
    pub delay_time_ms: f32,
    /// Delay feedback (`0..=0.95`).
    pub delay_feedback: f32,
    /// Delay mix (`0..=1`).
    pub delay_mix: f32,
    // Reverb
    /// Reverb room size (`0..=1`).
    pub reverb_size: f32,
    /// Reverb damping (`0..=1`).
    pub reverb_damping: f32,
    /// Reverb mix (`0..=1`).
    pub reverb_mix: f32,
    // Multiband (OTT)
    /// Multiband depth (`0..=1`).
    pub ott_depth: f32,
    /// Multiband upward intensity (`0..=1`).
    pub ott_upward: f32,
    /// Multiband downward intensity (`0..=1`).
    pub ott_downward: f32,
    /// Multiband time multiplier (`0.1..=2.0`).
    pub ott_time: f32,
}

/// Live DSP instances of Prism's 8 internal effect modules.
pub struct FxRack {
    distortion: Distortion,
    dimension: HyperDimension,
    phaser: Phaser,
    flanger: Flanger,
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
    multiband: MultibandCompressor,
}

impl Clone for FxRack {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl Default for FxRack {
    fn default() -> Self {
        Self::new()
    }
}

impl FxRack {
    /// Creates all 8 effect modules at default state.
    pub fn new() -> Self {
        Self {
            distortion: Distortion::new(),
            dimension: HyperDimension::new(),
            phaser: Phaser::new(),
            flanger: Flanger::new(),
            chorus: Chorus::new(),
            delay: Delay::new(),
            reverb: Reverb::new(),
            multiband: MultibandCompressor::new(),
        }
    }

    /// Prepares every internal effect off the audio thread.
    pub fn prepare(&mut self, ctx: &PrepareContext) {
        self.distortion.prepare(ctx);
        self.dimension.prepare(ctx);
        self.phaser.prepare(ctx);
        self.flanger.prepare(ctx);
        self.chorus.prepare(ctx);
        self.delay.prepare(ctx);
        self.reverb.prepare(ctx);
        self.multiband.prepare(ctx);
    }

    /// Clears delay lines and filter states across every module.
    pub fn reset(&mut self) {
        self.distortion.reset();
        self.dimension.reset();
        self.phaser.reset();
        self.flanger.reset();
        self.chorus.reset();
        self.delay.reset();
        self.reverb.reset();
        self.multiband.reset();
    }

    /// Processes `buffer` in place through all enabled modules in `order`.
    ///
    /// When no module is enabled, returns immediately with zero work.
    pub fn process(
        &mut self,
        buffer: &mut AudioBuffer,
        ctx: &ProcessContext,
        order: &[FxKind; FX_SLOT_COUNT],
        p: &FxRackParams,
    ) {
        if !p.enabled.iter().any(|&on| on) {
            return;
        }
        for &kind in order {
            if !p.enabled[kind.index()] {
                continue;
            }
            match kind {
                FxKind::Distortion => {
                    self.distortion.set_param(0u32.into(), p.dist_drive_db);
                    self.distortion.set_param(1u32.into(), p.dist_mode);
                    self.distortion.set_param(4u32.into(), p.dist_mix);
                    self.distortion.process(buffer, ctx);
                }
                FxKind::Dimension => {
                    self.dimension.set_param(1u32.into(), p.dim_detune);
                    self.dimension.set_param(2u32.into(), p.dim_hyper_mix);
                    self.dimension.set_param(3u32.into(), p.dim_size);
                    self.dimension.set_param(4u32.into(), p.dim_mix);
                    self.dimension.process(buffer, ctx);
                }
                FxKind::Phaser => {
                    self.phaser.set_param(0u32.into(), p.phaser_rate);
                    self.phaser.set_param(1u32.into(), p.phaser_depth);
                    self.phaser.set_param(2u32.into(), p.phaser_center);
                    self.phaser.set_param(3u32.into(), p.phaser_feedback);
                    self.phaser.set_param(6u32.into(), p.phaser_mix);
                    self.phaser.process(buffer, ctx);
                }
                FxKind::Flanger => {
                    self.flanger.set_param(0u32.into(), p.flanger_rate);
                    self.flanger.set_param(1u32.into(), p.flanger_depth);
                    self.flanger.set_param(3u32.into(), p.flanger_feedback);
                    self.flanger.set_param(5u32.into(), p.flanger_mix);
                    self.flanger.process(buffer, ctx);
                }
                FxKind::Chorus => {
                    self.chorus.set_param(0u32.into(), p.chorus_rate);
                    self.chorus.set_param(1u32.into(), p.chorus_depth);
                    self.chorus.set_param(2u32.into(), p.chorus_mix);
                    self.chorus.process(buffer, ctx);
                }
                FxKind::Delay => {
                    self.delay.set_param(0u32.into(), p.delay_time_ms);
                    self.delay.set_param(1u32.into(), p.delay_feedback);
                    self.delay.set_param(2u32.into(), p.delay_mix);
                    self.delay.process(buffer, ctx);
                }
                FxKind::Reverb => {
                    self.reverb.set_param(0u32.into(), p.reverb_size);
                    self.reverb.set_param(1u32.into(), p.reverb_damping);
                    self.reverb.set_param(3u32.into(), p.reverb_mix);
                    self.reverb.process(buffer, ctx);
                }
                FxKind::Multiband => {
                    self.multiband.set_param(0u32.into(), p.ott_depth);
                    self.multiband.set_param(1u32.into(), p.ott_upward);
                    self.multiband.set_param(2u32.into(), p.ott_downward);
                    self.multiband.set_param(3u32.into(), p.ott_time);
                    self.multiband.process(buffer, ctx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_fx_order_deduplicates_and_fills_missing_slots() {
        let custom = normalise_fx_order(&[FxKind::Multiband, FxKind::Reverb, FxKind::Multiband]);
        assert_eq!(custom[0], FxKind::Multiband);
        assert_eq!(custom[1], FxKind::Reverb);
        assert_eq!(custom.len(), FX_SLOT_COUNT);
        for kind in FxKind::DEFAULT_ORDER {
            assert!(custom.contains(&kind));
        }
    }
}
