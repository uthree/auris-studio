//! Built-in software instruments for Auris Studio.
//!
//! The instruments in this crate are assembled from the same few primitives:
//!
//! * [`Oscillator`] — band-limited sine, pulse, saw and triangle plus an NES-style noise
//!   register.
//! * [`Adsr`](auris_dsp::Adsr) — a sample-accurate envelope with a de-click ramp for
//!   force-silenced voices. It lives in `auris-dsp` with the other primitives, because the
//!   sampler shapes a SoundFont with the same one.
//! * [`VoiceAllocator`] — a fixed voice pool with a steal-the-quietest policy.
//!
//! On top of those sit [`Chiptune`] (the general-purpose synth), [`Fm2`] (two-operator phase
//! modulation), [`NoiseDrum`] (a one-shot percussion voice) and [`Vocal`] (the formant-filtered
//! preview voice a singer track plays through, with [`Biquad`](auris_dsp::Biquad) sections from
//! `auris-dsp` for its formants). The split is the point: adding an instrument means writing a
//! `process`, not another voice manager. [`DrumKit`] combines distinct percussion voices in one
//! instrument with struck membrane and metal-plate modes, shared hat choking and optional
//! mechanical observation. [`AuxPercussion`] is the kit of everything else that is struck or
//! shaken — cajon, hand drums, shakers, jingles, wood, bells and triangle — each pad from its own
//! mechanics. [`kit_pads`] says which keys of a modelled kit play which pad, for a frontend that
//! draws one. [`SynthPack`] registers every instrument with a
//! [`PluginRegistry`](auris_core::PluginRegistry).
//! [`Analog`] is the subtractive synthesiser — a detuned unison stack, sub oscillator and noise
//! through a resonant low-pass — registered once per [`AnalogPatch`], SuperSaw among them.
//! [`Wavetable`] is the modern counterpart — morphing band-limited wavetables, sync, folding and
//! four-operator FM in one voice — registered once per [`WavetablePatch`], an electric piano among
//! them.
//! [`ElectroKit`] is the electronic drum machine — every pad a formula of swept sines, noise and
//! square-wave metal — registered once per [`ElectroStyle`], and [`BoomBass`] plays the same kick
//! from the keyboard as the trap "808", the club kick bass and a plain sub, one per [`BoomPatch`].
//! [`Physical`] is the sample-free instruments — piano, hammered strings, guitars, bass, bowed
//! strings, mallets, bells, reeds and whistles — as one polyphonic shell around an engine per
//! family: [`Model`] chooses the instrument and [`Quality`] how much of it is computed.
//! [`Sfx`] is the game sound-effect voice: one oscillator under a pitch program of slides,
//! jumps and retriggers, with sweeps and a crusher, whose patches [`sfx::generate`] writes from a
//! category and a seed.
//! [`Choir`] adds a stereo, wordless vocal ensemble: self-oscillating two-mass vocal folds
//! coupled to physical vocal-tract waveguides, played with ordinary polyphonic MIDI notes.
//! [`BotanicalKit`] is the kit of things that were never drums — water drops, a hollow log,
//! bamboo, twigs, seeds, leaves, pebbles and glass — for beats made of foley.
//! [`Organ`] is the organs and free reeds — a tonewheel organ, a flue pipe organ, a musette
//! accordion and a harmonica — as banks of band-limited partials and closed-form reed series
//! behind one stereo shell.
//!
//! # Realtime behaviour
//!
//! Every allocation happens in `prepare`. `process` runs on the audio callback thread and does
//! no allocation, locking, I/O or panicking indexing. Note events are honoured on the exact
//! frame they carry — [`render_segments`] splits each block at the event boundaries — so timing
//! does not depend on the audio driver's buffer size.
//!
//! ```
//! use auris_core::{AudioBuffer, Instrument, NoteEvent, PrepareContext, ProcessContext};
//! use auris_synth::Chiptune;
//!
//! let mut synth = Chiptune::new();
//! synth.prepare(&PrepareContext::new(48_000.0, 512, 2));
//!
//! let mut out = AudioBuffer::stereo(512, 48_000.0);
//! let events = [NoteEvent::note_on(100, 69, 1.0)];
//! let ctx = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
//! synth.process(&events, &mut out, &ctx);
//!
//! assert!(out.channel(0)[..100].iter().all(|s| *s == 0.0));
//! assert_eq!(synth.active_voices(), 1);
//! ```

#![warn(missing_docs)]

pub mod analog;
pub mod boom;
pub mod botanical;
pub mod chiptune;
pub mod choir;
pub mod drumkit;
pub mod electro;
pub mod fm2;
pub mod gm_effect;
pub mod level_reference;
pub mod lfo;
pub mod noisedrum;
pub mod organ;
pub mod oscillator;
pub mod pack;
pub mod pads;
pub mod params;
pub mod percussion;
pub mod physical;
pub mod prism;
pub mod render;
pub mod resonators;
pub mod sfx;
pub mod vocal;
pub mod voice;
pub mod wavetable;

mod lungs;
mod observe;
mod players;
mod presence;

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod loudness_tests;
#[cfg(test)]
mod stereo_tests;

#[cfg(test)]
mod voicing_tests;

pub use analog::{Analog, AnalogPatch};
pub use boom::{BoomBass, BoomPatch};
pub use botanical::BotanicalKit;
pub use chiptune::Chiptune;
pub use choir::Choir;
pub use drumkit::DrumKit;
pub use electro::{ElectroKit, ElectroStyle, electro_drum_map};
pub use fm2::Fm2;
pub use noisedrum::NoiseDrum;
pub use organ::Organ;
pub use oscillator::{Oscillator, Waveform};
pub use pack::SynthPack;
pub use pads::{KitPad, kit_pads};
pub use params::ParamBank;
pub use percussion::AuxPercussion;
pub use physical::{Model, Physical, Quality};
pub use prism::{Prism, matrix::PrismPatch};
pub use render::{SegmentRenderer, render_segments, spread_to_all_channels};
pub use resonators::{
    BodyKind, BodyResonance, CabinetKind, GuitarCabinet, PlateReverb, RotarySpeaker, SpringReverb,
    SympatheticStrings, TapeEcho, TubeStage, Tuning, spring_delay, spring_transits,
    sympathetic_notes, sympathetic_tuning,
};
pub use sfx::{Sfx, SfxCategory};
pub use vocal::Vocal;
pub use voice::{MAX_VOICES, VoiceAllocator, VoiceAssignment, VoiceMask, VoiceSlot, VoiceState};
pub use wavetable::{Wavetable, WavetablePatch};

/// Whether `id` is one of this crate's drum machines, whose keys choose sounds rather than
/// pitches.
pub fn is_drum_kit(id: &str) -> bool {
    id == DrumKit::ID
        || id == AuxPercussion::ID
        || id == BotanicalKit::ID
        || id == NoiseDrum::ID
        || ElectroStyle::from_id(id).is_some()
}

/// The map a drum track playing one of this crate's kits starts with, or `None` for an
/// instrument that has no authored map.
///
/// [`NoiseDrum`] has none: it is one voice tuned by key, so no key is any particular drum.
pub fn authored_drum_map(id: &str) -> Option<auris_core::DrumMap> {
    use auris_core::{DrumMap, DrumRole};
    if id == DrumKit::ID {
        return Some(DrumMap::from_voices([
            (DrumRole::Kick, 36),
            (DrumRole::Snare, 38),
            (DrumRole::ClosedHat, 42),
            (DrumRole::OpenHat, 46),
            (DrumRole::Crash, 49),
            (DrumRole::Tom, 47),
        ]));
    }
    if id == AuxPercussion::ID {
        // An unplugged groove: cajon under the hands, shaker for the time, tambourine for the
        // open hat, the open triangle for the accent and the open conga for the fills.
        return Some(DrumMap::from_voices([
            (DrumRole::Kick, 36),
            (DrumRole::Snare, 38),
            (DrumRole::ClosedHat, 82),
            (DrumRole::OpenHat, 54),
            (DrumRole::Crash, 81),
            (DrumRole::Tom, 63),
        ]));
    }
    if id == BotanicalKit::ID {
        // A petalcore groove: a mallet on a hollow log under a finger snap, a seed pod for the
        // time and dry leaves for the open hat, glass rods for the accent and water for the fills.
        return Some(DrumMap::from_voices([
            (DrumRole::Kick, 36),
            (DrumRole::Snare, 38),
            (DrumRole::ClosedHat, 42),
            (DrumRole::OpenHat, 46),
            (DrumRole::Crash, 49),
            (DrumRole::Tom, 47),
        ]));
    }
    ElectroStyle::from_id(id).map(|_| electro_drum_map())
}

/// Narrows a host rate without allowing a finite `f64` to become infinite in DSP state.
fn sample_rate_f32(sample_rate: f64) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 && sample_rate <= f64::from(f32::MAX) {
        sample_rate as f32
    } else {
        48_000.0
    }
}

#[cfg(test)]
mod sample_rate_tests {
    use super::*;

    #[test]
    fn a_rate_too_large_for_dsp_falls_back_before_narrowing() {
        assert_eq!(sample_rate_f32(1.0e40), 48_000.0);
        assert_eq!(sample_rate_f32(f64::INFINITY), 48_000.0);
        assert_eq!(sample_rate_f32(96_000.0), 96_000.0);
    }
}

#[cfg(test)]
mod channel_volume_tests {
    use super::*;
    use crate::test_support::{Rig, rms};
    use auris_core::{Instrument, NoteEvent};

    #[test]
    fn melodic_instruments_apply_channel_volume_and_reset_it() {
        let instruments: [Box<dyn Instrument>; 3] = [
            Box::new(Chiptune::new()),
            Box::new(Fm2::new()),
            Box::new(Vocal::new()),
        ];
        for instrument in instruments {
            let mut rig = Rig::new(instrument, 48_000.0, 256, 2);
            if rig.instrument.descriptor().id == Vocal::ID {
                // Breath noise advances across resets; isolate the tone for a gain comparison.
                rig.set_param("breath", 0.0);
            }
            let note = NoteEvent::note_on(0, 69, 0.8);
            let full = rig.render(4096, &[note]);
            rig.instrument.reset();
            let quiet = rig.render(
                4096,
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: 7,
                        value: 0.5,
                    },
                    note,
                ],
            );
            assert!(rms(&full) > 0.0001);
            assert!(
                (rms(&quiet) / rms(&full) - 0.25).abs() < 0.001,
                "{}: full={} quiet={}",
                rig.instrument.descriptor().name,
                rms(&full),
                rms(&quiet)
            );
            rig.instrument.reset();
            let reset = rig.render(4096, &[note]);
            assert!((rms(&reset) / rms(&full) - 1.0).abs() < 0.001);
        }
    }
}
