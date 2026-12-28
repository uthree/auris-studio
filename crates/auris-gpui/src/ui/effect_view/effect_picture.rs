//! Registry, labels and signal state for the desktop and touch effect cards.
#[path = "spatial_position.rs"]
pub(crate) mod spatial_position;
use auris_i18n::Key;
use auris_session::{ResonanceFrame, ResonanceKind};
/// Signals at or below this level count as silence.
pub(crate) const AUDIBLE: f32 = 1e-4;
/// Which picture an effect's window draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectPicture {
    Strings,
    Body,
    Plate,
    Springs,
    Tape,
    Valve,
    Rotary,
    Cabinet,
    Compressor,
    Limiter,
    Gate,
    TranceGate,
    Transient,
    Delay,
    Reverb,
    Chorus,
    Granular,
    PitchShift,
    RingMod,
    Distortion,
    GuitarAmp,
    Filter,
    Spatial,
    Stereo,
}

impl EffectPicture {
    /// Every effect with a picture, by its id.
    pub(crate) const ALL: [(&'static str, Self); 24] = [
        ("auris.fx.sympathetic", Self::Strings),
        ("auris.fx.body", Self::Body),
        ("auris.fx.plate", Self::Plate),
        ("auris.fx.spring", Self::Springs),
        ("auris.fx.tape", Self::Tape),
        ("auris.fx.tube", Self::Valve),
        ("auris.fx.rotary", Self::Rotary),
        ("auris.fx.cabinet", Self::Cabinet),
        ("auris.fx.compressor", Self::Compressor),
        ("auris.fx.limiter", Self::Limiter),
        ("auris.fx.gate", Self::Gate),
        ("auris.fx.trance_gate", Self::TranceGate),
        ("auris.fx.transient", Self::Transient),
        ("auris.fx.delay", Self::Delay),
        ("auris.fx.reverb", Self::Reverb),
        ("auris.fx.chorus", Self::Chorus),
        ("auris.fx.granular", Self::Granular),
        ("auris.fx.pitch_shift", Self::PitchShift),
        ("auris.fx.ring_mod", Self::RingMod),
        ("auris.fx.distortion", Self::Distortion),
        ("auris.fx.guitar_amp", Self::GuitarAmp),
        ("auris.fx.filter", Self::Filter),
        ("auris.fx.spatial", Self::Spatial),
        ("auris.fx.gain", Self::Stereo),
    ];

    /// The picture of the effect called `id`, or `None` for one that has none here.
    pub(crate) fn of(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(effect, _)| *effect == id)
            .map(|(_, picture)| *picture)
    }

    /// The kind of frame it is drawn from.
    pub(crate) fn kind(self) -> ResonanceKind {
        match self {
            Self::Strings => ResonanceKind::Strings,
            Self::Body => ResonanceKind::Body,
            Self::Plate => ResonanceKind::Plate,
            Self::Springs => ResonanceKind::Spring,
            Self::Tape => ResonanceKind::Tape,
            Self::Valve => ResonanceKind::Tube,
            Self::Rotary => ResonanceKind::Rotary,
            Self::Cabinet => ResonanceKind::Cabinet,
            Self::Compressor | Self::Limiter | Self::Gate | Self::TranceGate | Self::Transient => {
                ResonanceKind::Dynamics
            }
            Self::Delay => ResonanceKind::Echo,
            Self::Reverb => ResonanceKind::Space,
            Self::Chorus => ResonanceKind::Modulation,
            Self::Granular => ResonanceKind::Grains,
            Self::PitchShift => ResonanceKind::Heads,
            Self::RingMod => ResonanceKind::Carrier,
            Self::Distortion | Self::GuitarAmp => ResonanceKind::Shaper,
            Self::Filter => ResonanceKind::Filter,
            Self::Spatial | Self::Stereo => ResonanceKind::Stereo,
        }
    }

    /// Whether it goes on by itself once the track has set it ringing.
    pub(crate) fn rings(self) -> bool {
        matches!(
            self,
            Self::Strings | Self::Body | Self::Plate | Self::Springs
        )
    }

    /// The card it is drawn in: its element id, its heading and the line under that.
    pub(crate) fn card(self) -> (&'static str, Key, Key) {
        match self {
            Self::Strings => (
                "resonance-strings-card",
                Key::ResonanceStrings,
                Key::ResonanceStringsHint,
            ),
            Self::Body => (
                "resonance-body-card",
                Key::ResonanceBody,
                Key::PhysicalResonanceHint,
            ),
            Self::Plate => (
                "resonance-plate-card",
                Key::ResonancePlate,
                Key::PhysicalResonanceHint,
            ),
            Self::Springs => (
                "resonance-springs-card",
                Key::ResonanceSprings,
                Key::ResonanceSpringsHint,
            ),
            Self::Tape => (
                "resonance-tape-card",
                Key::ResonanceTape,
                Key::ResonanceTapeHint,
            ),
            Self::Valve => (
                "resonance-tube-card",
                Key::ResonanceTube,
                Key::ResonanceTubeHint,
            ),
            Self::Rotary => (
                "resonance-rotary-card",
                Key::ResonanceRotary,
                Key::ResonanceRotaryHint,
            ),
            Self::Cabinet => (
                "effect-cabinet-card",
                Key::EffectCabinet,
                Key::EffectCabinetHint,
            ),
            Self::Compressor => (
                "effect-compressor-card",
                Key::EffectCompressor,
                Key::EffectCompressorHint,
            ),
            Self::Limiter => (
                "effect-limiter-card",
                Key::EffectLimiter,
                Key::EffectLimiterHint,
            ),
            Self::Gate => ("effect-gate-card", Key::EffectGate, Key::EffectGateHint),
            Self::TranceGate => (
                "effect-trance-gate-card",
                Key::EffectTranceGate,
                Key::EffectTranceGateHint,
            ),
            Self::Transient => (
                "effect-transient-card",
                Key::EffectTransient,
                Key::EffectTransientHint,
            ),
            Self::Delay => ("effect-delay-card", Key::EffectDelay, Key::EffectDelayHint),
            Self::Reverb => (
                "effect-reverb-card",
                Key::EffectReverb,
                Key::EffectReverbHint,
            ),
            Self::Chorus => (
                "effect-chorus-card",
                Key::EffectChorus,
                Key::EffectChorusHint,
            ),
            Self::Granular => (
                "effect-granular-card",
                Key::EffectGranular,
                Key::EffectGranularHint,
            ),
            Self::PitchShift => (
                "effect-pitch-shift-card",
                Key::EffectPitchShift,
                Key::EffectPitchShiftHint,
            ),
            Self::RingMod => (
                "effect-ring-mod-card",
                Key::EffectRingMod,
                Key::EffectRingModHint,
            ),
            Self::Distortion => (
                "effect-distortion-card",
                Key::EffectDistortion,
                Key::EffectDistortionHint,
            ),
            Self::GuitarAmp => (
                "effect-guitar-amp-card",
                Key::EffectGuitarAmp,
                Key::EffectGuitarAmpHint,
            ),
            Self::Filter => (
                "effect-filter-card",
                Key::EffectFilter,
                Key::EffectFilterHint,
            ),
            Self::Spatial => (
                "effect-spatial-card",
                Key::EffectSpatial,
                Key::EffectSpatialHint,
            ),
            Self::Stereo => (
                "effect-stereo-card",
                Key::EffectStereo,
                Key::EffectStereoHint,
            ),
        }
    }

    pub(crate) fn output(self) -> Key {
        if self.rings() {
            Key::ResonanceOutput
        } else {
            Key::EffectOutput
        }
    }
}
/// Whether what a picture shows is happening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Activity {
    /// The effect is at work on a signal.
    Live,
    /// It is on, and there is nothing to work on.
    Waiting,
    /// It is switched off, and the signal goes past it.
    Bypassed,
}

impl Activity {
    /// What an effect is doing, from whether it is on and the last frame known to be current.
    pub(crate) fn of(enabled: bool, frame: Option<&ResonanceFrame>) -> Self {
        match frame {
            _ if !enabled => Self::Bypassed,
            Some(frame) if frame.input > AUDIBLE || frame.output > AUDIBLE => Self::Live,
            _ => Self::Waiting,
        }
    }

    pub(crate) fn label(self) -> Key {
        match self {
            Self::Live => Key::PhysicalLive,
            Self::Waiting => Key::VisualizerWaiting,
            Self::Bypassed => Key::PluginBypassed,
        }
    }
    pub(crate) fn note(self, picture: EffectPicture) -> Key {
        match self {
            Self::Bypassed => Key::EffectBypassedHint,
            _ if picture.rings() => Key::ResonanceWaiting,
            _ => Key::EffectWaiting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_card_uses_its_own_signal_and_never_shows_bypass_as_live() {
        for (id, picture) in EffectPicture::ALL {
            assert_eq!(EffectPicture::of(id), Some(picture));
            let (_, title, hint) = picture.card();
            assert_ne!(title, hint);
            let mut f = ResonanceFrame {
                kind: picture.kind(),
                input: AUDIBLE,
                ..Default::default()
            };
            assert_eq!(Activity::of(true, Some(&f)), Activity::Waiting);
            f.output = 0.25;
            assert_eq!(Activity::of(true, Some(&f)), Activity::Live);
            assert_eq!(Activity::of(false, Some(&f)), Activity::Bypassed);
            assert_eq!(Activity::Bypassed.note(picture), Key::EffectBypassedHint);
            assert_eq!(Activity::Waiting.label(), Key::VisualizerWaiting);
            assert_eq!(
                picture.output(),
                if picture.rings() {
                    Key::ResonanceOutput
                } else {
                    Key::EffectOutput
                }
            );
        }
        assert!(EffectPicture::of("external").is_none());
    }
}
