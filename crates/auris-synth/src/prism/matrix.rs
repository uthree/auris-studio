//! Structured patch state (`PluginState::extra`) and lock-free modulation matrix for Prism.
//!
//! [`PrismPatch`] is the serialisable document representation storing custom drawable LFO shapes
//! and modulation routes by stable parameter keys. Calling [`PrismPatch::compile`] resolves keys
//! to numeric [`ParamId`]s and packs curves into fixed-size arrays inside [`CompiledPatch`], which
//! can be swapped onto the audio thread via [`auris_core::RuntimePatch`] without allocation.

use std::sync::Arc;

use auris_core::synth_monitor::{SYNTH_LFO_COUNT, SYNTH_MOD_SLOTS, SYNTH_OSC_COUNT};
use auris_core::{ParamDescriptor, ParamId, RuntimePatch};
use serde::{Deserialize, Serialize};

use super::envelope::shape_curve;
use super::fx_rack::{FX_SLOT_COUNT, FxKind, normalise_fx_order};
use super::lfo::{CompiledMseg, MsegPreset, MsegShape};
use super::tables::{CustomWaveTableData, WaveTable};

/// Maximum active modulation routes evaluated on the audio thread.
pub const MAX_MOD_ROUTES: usize = SYNTH_MOD_SLOTS;

/// Available modulation sources in the Prism modulation matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModSource {
    /// Amplitude envelope (Env 1), `0..=1`.
    Env1,
    /// Modulation envelope 2, `0..=1`.
    Env2,
    /// Modulation envelope 3, `0..=1`.
    Env3,
    /// Drawable MSEG LFO 1, `0..=1`.
    Lfo1,
    /// Drawable MSEG LFO 2, `0..=1`.
    Lfo2,
    /// Drawable MSEG LFO 3, `0..=1`.
    Lfo3,
    /// Drawable MSEG LFO 4, `0..=1`.
    Lfo4,
    /// Random / chaos generator 1, `-1..=1`.
    Random1,
    /// Random / chaos generator 2, `-1..=1`.
    Random2,
    /// User macro knob 1, `0..=1`.
    Macro1,
    /// User macro knob 2, `0..=1`.
    Macro2,
    /// User macro knob 3, `0..=1`.
    Macro3,
    /// User macro knob 4, `0..=1`.
    Macro4,
    /// Note-on velocity, `0..=1`.
    Velocity,
    /// MIDI note key tracking around C4 (`(pitch - 60) / 60`, clamped to `-1..=1`).
    Note,
    /// MIDI CC 1 modulation wheel, `0..=1`.
    ModWheel,
    /// MIDI CC 11 expression controller, `0..=1`.
    Expression,
    /// Pitch bend normalised to `-1..=1`.
    PitchBend,
    /// Deterministic per-note random constant, `-1..=1`.
    NoteRandom,
}

impl ModSource {
    /// Total distinct modulation sources.
    pub const COUNT: usize = 19;

    /// All modulation sources in canonical UI and table order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Env1,
        Self::Env2,
        Self::Env3,
        Self::Lfo1,
        Self::Lfo2,
        Self::Lfo3,
        Self::Lfo4,
        Self::Random1,
        Self::Random2,
        Self::Macro1,
        Self::Macro2,
        Self::Macro3,
        Self::Macro4,
        Self::Velocity,
        Self::Note,
        Self::ModWheel,
        Self::Expression,
        Self::PitchBend,
        Self::NoteRandom,
    ];

    /// Human-readable name for menus and tooltips.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Env1 => "Env 1",
            Self::Env2 => "Env 2",
            Self::Env3 => "Env 3",
            Self::Lfo1 => "LFO 1",
            Self::Lfo2 => "LFO 2",
            Self::Lfo3 => "LFO 3",
            Self::Lfo4 => "LFO 4",
            Self::Random1 => "Random 1",
            Self::Random2 => "Random 2",
            Self::Macro1 => "Macro 1",
            Self::Macro2 => "Macro 2",
            Self::Macro3 => "Macro 3",
            Self::Macro4 => "Macro 4",
            Self::Velocity => "Velocity",
            Self::Note => "Note",
            Self::ModWheel => "Mod Wheel",
            Self::Expression => "Expression",
            Self::PitchBend => "Pitch Bend",
            Self::NoteRandom => "Note Random",
        }
    }

    /// Compact badge label for drag-and-drop source chips.
    #[inline]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Env1 => "ENV 1",
            Self::Env2 => "ENV 2",
            Self::Env3 => "ENV 3",
            Self::Lfo1 => "LFO 1",
            Self::Lfo2 => "LFO 2",
            Self::Lfo3 => "LFO 3",
            Self::Lfo4 => "LFO 4",
            Self::Random1 => "RND 1",
            Self::Random2 => "RND 2",
            Self::Macro1 => "M1",
            Self::Macro2 => "M2",
            Self::Macro3 => "M3",
            Self::Macro4 => "M4",
            Self::Velocity => "VEL",
            Self::Note => "NOTE",
            Self::ModWheel => "MW",
            Self::Expression => "EXPR",
            Self::PitchBend => "PB",
            Self::NoteRandom => "NRND",
        }
    }

    /// Stable array index for fast table lookup on the audio thread.
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Env1 => 0,
            Self::Env2 => 1,
            Self::Env3 => 2,
            Self::Lfo1 => 3,
            Self::Lfo2 => 4,
            Self::Lfo3 => 5,
            Self::Lfo4 => 6,
            Self::Random1 => 7,
            Self::Random2 => 8,
            Self::Macro1 => 9,
            Self::Macro2 => 10,
            Self::Macro3 => 11,
            Self::Macro4 => 12,
            Self::Velocity => 13,
            Self::Note => 14,
            Self::ModWheel => 15,
            Self::Expression => 16,
            Self::PitchBend => 17,
            Self::NoteRandom => 18,
        }
    }

    /// Whether the source natively outputs `-1..=1` (as opposed to unipolar `0..=1`).
    #[inline]
    pub const fn is_natively_bipolar(self) -> bool {
        matches!(
            self,
            Self::Random1 | Self::Random2 | Self::Note | Self::PitchBend | Self::NoteRandom
        )
    }
}

/// One serialisable modulation connection stored inside [`PrismPatch`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModRoute {
    /// Modulation source signal.
    pub source: ModSource,
    /// Target parameter stable key (matching [`ParamDescriptor::key`]).
    pub target: String,
    /// Depth in `-1.0..=1.0`, applied in the target parameter's normalised `0..=1` domain.
    pub amount: f32,
    /// When `true`, unipolar `0..=1` sources are centred to `-1..=1` before scaling by `amount`.
    #[serde(default)]
    pub bipolar: bool,
    /// Remap curve tension (`-1.0..=1.0`) shaping the source response before scaling.
    #[serde(default)]
    pub curve: f32,
    /// Optional auxiliary source multiplying this route's depth (Serum-style Aux source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_source: Option<ModSource>,
    /// Temporarily disables the route without deleting it.
    #[serde(default)]
    pub bypass: bool,
}

impl ModRoute {
    /// Creates a standard unipolar modulation route with linear response.
    pub fn new(source: ModSource, target: impl Into<String>, amount: f32) -> Self {
        Self {
            source,
            target: target.into(),
            amount: amount.clamp(-1.0, 1.0),
            bipolar: false,
            curve: 0.0,
            aux_source: None,
            bypass: false,
        }
    }
}

/// Complete structured patch payload stored in `PluginState::extra` under `"prism"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrismPatch {
    /// Custom drawable curves for LFO 1–4.
    #[serde(default = "default_lfo_shapes")]
    pub lfo_shapes: [MsegShape; SYNTH_LFO_COUNT],
    /// Modulation matrix routes (up to [`MAX_MOD_ROUTES`]).
    #[serde(default)]
    pub modulations: Vec<ModRoute>,
    /// Processing order of the 8 internal effects rack slots.
    #[serde(default = "default_fx_order")]
    pub fx_order: [FxKind; FX_SLOT_COUNT],
    /// Optional custom wavetables per oscillator (OSC 1–3), overriding the factory bank when set.
    #[serde(default)]
    pub custom_tables: [Option<CustomWaveTableData>; SYNTH_OSC_COUNT],
}

/// Default FX rack order.
pub fn default_fx_order() -> [FxKind; FX_SLOT_COUNT] {
    FxKind::DEFAULT_ORDER
}

/// Default LFO curves: Triangle, Sine, Pluck, Ramp Down.
pub fn default_lfo_shapes() -> [MsegShape; SYNTH_LFO_COUNT] {
    [
        MsegShape::preset(MsegPreset::Triangle),
        MsegShape::preset(MsegPreset::Sine),
        MsegShape::preset(MsegPreset::Pluck),
        MsegShape::preset(MsegPreset::RampDown),
    ]
}

impl Default for PrismPatch {
    fn default() -> Self {
        Self {
            lfo_shapes: default_lfo_shapes(),
            // Default musical routing: Env 2 gently opens Filter 1, Velocity opens Filter 1,
            // and ModWheel drives subtle LFO 2 pitch/vibrato depth.
            modulations: vec![
                ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.35),
                ModRoute::new(ModSource::Velocity, "filter1_cutoff", 0.15),
                ModRoute {
                    source: ModSource::Lfo2,
                    target: "osc1_fine".into(),
                    amount: 0.15,
                    bipolar: true,
                    curve: 0.0,
                    aux_source: Some(ModSource::ModWheel),
                    bypass: false,
                },
            ],
            fx_order: default_fx_order(),
            custom_tables: Default::default(),
        }
    }
}

impl PrismPatch {
    /// Key inside `PluginState::extra` holding the serialised [`PrismPatch`].
    pub const EXTRA_KEY: &'static str = "prism";

    /// Reads a [`PrismPatch`] from `PluginState::extra`, falling back to defaults if absent or
    /// malformed so hand-edited projects always open cleanly.
    pub fn from_extra(extra: &serde_json::Value) -> Self {
        extra
            .get(Self::EXTRA_KEY)
            .and_then(|value| serde_json::from_value::<Self>(value.clone()).ok())
            .unwrap_or_default()
    }

    /// Writes this patch into a fresh `serde_json::Value` suitable for `PluginState::extra`.
    pub fn to_extra(&self) -> serde_json::Value {
        serde_json::json!({ Self::EXTRA_KEY: self })
    }

    /// Compiles into an allocation-free [`CompiledPatch`] against `descriptors`.
    pub fn compile(&self, descriptors: &[ParamDescriptor]) -> CompiledPatch {
        let lfo_shapes = std::array::from_fn(|i| self.lfo_shapes[i].compile());
        let mut routes = [CompiledRoute::EMPTY; MAX_MOD_ROUTES];
        let mut route_count = 0usize;

        for route in &self.modulations {
            if route_count >= MAX_MOD_ROUTES {
                break;
            }
            if route.bypass || !route.amount.is_finite() || route.amount.abs() <= 1e-6 {
                continue;
            }
            let Some(desc) = descriptors.iter().find(|d| d.key == route.target) else {
                continue;
            };
            routes[route_count] = CompiledRoute {
                source: route.source,
                target: desc.id,
                amount: route.amount.clamp(-1.0, 1.0),
                bipolar: route.bipolar,
                curve: if route.curve.is_finite() {
                    route.curve.clamp(-1.0, 1.0)
                } else {
                    0.0
                },
                aux_source: route.aux_source,
                active: true,
            };
            route_count += 1;
        }

        let custom_tables = std::array::from_fn(|osc| {
            self.custom_tables[osc]
                .as_ref()
                .map(|data| Arc::new(data.to_wavetable()))
        });

        CompiledPatch {
            lfo_shapes,
            routes,
            route_count,
            fx_order: normalise_fx_order(&self.fx_order),
            custom_tables,
        }
    }

    /// Compiles and boxes as a type-erased [`RuntimePatch`] ready for the audio thread.
    pub fn compile_runtime(&self, descriptors: &[ParamDescriptor]) -> RuntimePatch {
        Arc::new(self.compile(descriptors))
    }
}

/// One resolved, audio-thread-ready modulation route.
#[derive(Clone, Copy, Debug)]
pub struct CompiledRoute {
    /// Source slot.
    pub source: ModSource,
    /// Target parameter index.
    pub target: ParamId,
    /// Depth in `-1..=1`.
    pub amount: f32,
    /// Bipolar remapping flag.
    pub bipolar: bool,
    /// Remap curve tension (`-1..=1`).
    pub curve: f32,
    /// Optional auxiliary depth multiplier.
    pub aux_source: Option<ModSource>,
    /// Whether this slot is populated.
    pub active: bool,
}

impl CompiledRoute {
    const EMPTY: Self = Self {
        source: ModSource::Env1,
        target: ParamId(0),
        amount: 0.0,
        bipolar: false,
        curve: 0.0,
        aux_source: None,
        active: false,
    };
}

/// Immutable, audio-thread-safe compiled form of [`PrismPatch`].
#[derive(Clone, Debug)]
pub struct CompiledPatch {
    /// Compiled MSEG curves for LFO 1–4.
    pub lfo_shapes: [CompiledMseg; SYNTH_LFO_COUNT],
    /// Resolved active routes.
    pub routes: [CompiledRoute; MAX_MOD_ROUTES],
    /// Number of populated entries in `routes`.
    pub route_count: usize,
    /// Normalised processing order for the internal FX rack.
    pub fx_order: [FxKind; FX_SLOT_COUNT],
    /// Compiled custom wavetables per oscillator (OSC 1–3).
    pub custom_tables: [Option<Arc<WaveTable>>; SYNTH_OSC_COUNT],
}

impl CompiledPatch {
    /// Evaluates all active routes for one voice's `sources` array, accumulating normalised
    /// modulation offsets into `offsets[param_id]` and writing per-slot outputs into `slot_out`.
    #[inline]
    pub fn evaluate(
        &self,
        sources: &[f32; ModSource::COUNT],
        offsets: &mut [f32],
        slot_out: &mut [f32; MAX_MOD_ROUTES],
    ) {
        offsets.fill(0.0);
        for (slot, route) in self.routes[..self.route_count].iter().enumerate() {
            if !route.active {
                slot_out[slot] = 0.0;
                continue;
            }
            let raw = sources[route.source.index()];
            let shaped = if route.source.is_natively_bipolar() {
                let unit = (0.5 * (raw + 1.0)).clamp(0.0, 1.0);
                let remapped = shape_curve(unit, route.curve);
                if route.bipolar {
                    2.0 * remapped - 1.0
                } else {
                    remapped
                }
            } else {
                let remapped = shape_curve(raw.clamp(0.0, 1.0), route.curve);
                if route.bipolar {
                    2.0 * remapped - 1.0
                } else {
                    remapped
                }
            };
            let aux = match route.aux_source {
                Some(aux_src) => {
                    let v = sources[aux_src.index()];
                    if aux_src.is_natively_bipolar() {
                        (0.5 * (v + 1.0)).clamp(0.0, 1.0)
                    } else {
                        v.clamp(0.0, 1.0)
                    }
                }
                None => 1.0,
            };
            let delta = shaped * route.amount * aux;
            slot_out[slot] = delta;
            let idx = route.target.index();
            if idx < offsets.len() {
                offsets[idx] += delta;
            }
        }
        for slot in &mut slot_out[self.route_count..] {
            *slot = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_round_trips_through_extra_and_evaluates_aux_and_bipolar() {
        let descriptors = vec![
            ParamDescriptor::new(0u32, "cutoff", "Cutoff", 20.0, 20_000.0, 1_000.0),
            ParamDescriptor::new(1u32, "pos", "Position", 0.0, 1.0, 0.5),
        ];
        let patch = PrismPatch {
            lfo_shapes: default_lfo_shapes(),
            modulations: vec![
                ModRoute {
                    source: ModSource::Lfo1,
                    target: "cutoff".into(),
                    amount: 0.5,
                    bipolar: true,
                    curve: 0.0,
                    aux_source: Some(ModSource::Macro1),
                    bypass: false,
                },
                ModRoute::new(ModSource::Env2, "pos", 0.4),
            ],
            fx_order: default_fx_order(),
            custom_tables: Default::default(),
        };
        let extra = patch.to_extra();
        let restored = PrismPatch::from_extra(&extra);
        assert_eq!(restored, patch);

        let compiled = restored.compile(&descriptors);
        let mut sources = [0.0f32; ModSource::COUNT];
        sources[ModSource::Lfo1.index()] = 1.0; // bipolar -> +1.0
        sources[ModSource::Macro1.index()] = 0.5; // aux -> 0.5
        sources[ModSource::Env2.index()] = 0.5;

        let mut offsets = [0.0f32; 2];
        let mut slots = [0.0f32; MAX_MOD_ROUTES];
        compiled.evaluate(&sources, &mut offsets, &mut slots);
        assert!((offsets[0] - 0.25).abs() < 1e-6, "got {}", offsets[0]);
        assert!((offsets[1] - 0.20).abs() < 1e-6, "got {}", offsets[1]);
        assert!((slots[0] - 0.25).abs() < 1e-6);
        assert!((slots[1] - 0.20).abs() < 1e-6);
    }
}
