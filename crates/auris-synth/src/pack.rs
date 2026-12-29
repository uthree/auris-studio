//! Registration of every instrument in this crate.

use auris_core::{PluginPack, PluginRegistry};

use crate::chiptune::Chiptune;
use crate::drumkit::DrumKit;
use crate::fm2::Fm2;
use crate::noisedrum::NoiseDrum;
use crate::vocal::Vocal;
use crate::{
    Analog, AnalogPatch, AuxPercussion, BoomBass, BoomPatch, BotanicalKit, Choir, ElectroKit,
    ElectroStyle, Model, Organ, Physical,
};
use crate::{
    BodyResonance, GuitarCabinet, PlateReverb, Prism, RotarySpeaker, SpringReverb,
    SympatheticStrings, TapeEcho, TubeStage, Wavetable, WavetablePatch,
};

/// Installs the built-in instruments into a registry.
///
/// ```
/// use auris_core::PluginRegistry;
/// use auris_synth::SynthPack;
///
/// let mut registry = PluginRegistry::new();
/// registry.install::<SynthPack>();
/// assert!(registry.has_instrument("auris.synth.chiptune"));
/// ```
pub struct SynthPack;

impl PluginPack for SynthPack {
    fn register(registry: &mut PluginRegistry) {
        for model in Model::ALL {
            registry.register_instrument(move || Box::new(Physical::new(model)));
        }
        registry.register_instrument(|| Box::new(Choir::new()));
        registry.register_instrument(|| Box::new(Organ::new()));
        registry.register_instrument(|| Box::new(Chiptune::new()));
        registry.register_instrument(|| Box::new(Fm2::new()));
        registry.register_instrument(|| Box::new(crate::Sfx::new()));
        crate::gm_effect::register(registry);
        for patch in AnalogPatch::ALL {
            registry.register_instrument(move || Box::new(Analog::new(patch)));
        }
        for patch in WavetablePatch::ALL {
            registry.register_instrument(move || Box::new(Wavetable::new(patch)));
        }
        registry.register_instrument(|| Box::new(Prism::new()));
        for patch in BoomPatch::ALL {
            registry.register_instrument(move || Box::new(BoomBass::new(patch)));
        }
        registry.register_instrument(|| Box::new(NoiseDrum::new()));
        registry.register_instrument(|| Box::new(DrumKit::new()));
        registry.register_instrument(|| Box::new(AuxPercussion::new()));
        registry.register_instrument(|| Box::new(BotanicalKit::new()));
        for style in ElectroStyle::ALL {
            registry.register_instrument(move || Box::new(ElectroKit::new(style)));
        }
        registry.register_instrument(|| Box::new(Vocal::new()));
        registry.register_effect(|| Box::new(BodyResonance::new()));
        registry.register_effect(|| Box::new(GuitarCabinet::new()));
        registry.register_effect(|| Box::new(SympatheticStrings::new()));
        registry.register_effect(|| Box::new(PlateReverb::new()));
        registry.register_effect(|| Box::new(SpringReverb::new()));
        registry.register_effect(|| Box::new(TapeEcho::new()));
        registry.register_effect(|| Box::new(TubeStage::new()));
        registry.register_effect(|| Box::new(RotarySpeaker::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, PluginCategory, PrepareContext, ProcessContext,
    };

    /// One fresh instance of every instrument in the pack, so an instrument added later
    /// is covered by the shape and determinism tests below without touching them.
    fn every_instrument() -> Vec<(String, Box<dyn Instrument>)> {
        let mut registry = PluginRegistry::new();
        registry.install::<SynthPack>();
        let ids: Vec<String> = registry.instruments().map(|d| d.id.to_string()).collect();
        ids.into_iter()
            .map(|id| {
                let instrument = registry.create_instrument(&id).unwrap();
                (id, instrument)
            })
            .collect()
    }

    /// A kit whose keys are pads, so that middle C is not one of them.
    fn kit_with_pads(id: &str) -> bool {
        crate::authored_drum_map(id).is_some()
    }

    fn note_on(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, 1.0)
    }

    /// Renders `frames` frames in `block`-frame chunks into a `channels`-channel buffer,
    /// re-basing each event onto the block it falls in. Returns channel 0.
    fn render(
        instrument: &mut dyn Instrument,
        frames: usize,
        block: usize,
        channels: usize,
        events: &[NoteEvent],
    ) -> Vec<f32> {
        let mut buffer = AudioBuffer::new(channels, block, 48_000.0);
        let mut out = Vec::with_capacity(frames);
        let mut done = 0usize;
        while done < frames {
            let this = block.min(frames - done);
            buffer.set_frame_count(this);
            let (start, end) = (done as u32, (done + this) as u32);
            let block_events: Vec<NoteEvent> = events
                .iter()
                .filter(|event| (start..end).contains(&event.frame()))
                .map(|event| event.with_frame(event.frame() - start))
                .collect();
            let ctx = ProcessContext::realtime(48_000.0, this, done as u64, 120.0, true);
            instrument.process(&block_events, &mut buffer, &ctx);
            out.extend_from_slice(buffer.channel(0));
            done += this;
        }
        out
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |acc, s| acc.max(s.abs()))
    }

    #[test]
    fn the_pack_registers_every_instrument() {
        let mut registry = PluginRegistry::new();
        registry.install::<SynthPack>();

        let ids: Vec<&str> = registry.instruments().map(|d| d.id.as_ref()).collect();
        assert_eq!(
            ids,
            vec![
                "auris.physical.bagpipe",
                "auris.physical.bass",
                "auris.physical.bell",
                "auris.physical.brass",
                "auris.physical.choir",
                "auris.physical.clarinet",
                "auris.physical.electric_guitar",
                "auris.physical.electric_piano",
                "auris.physical.erhu",
                "auris.physical.guitar",
                "auris.physical.hammered_dulcimer",
                "auris.physical.handpan",
                "auris.physical.harp",
                "auris.physical.harpsichord",
                "auris.physical.koto",
                "auris.physical.mallet",
                "auris.physical.ocarina",
                "auris.physical.organ",
                "auris.physical.piano",
                "auris.physical.saxophone",
                "auris.physical.shakuhachi",
                "auris.physical.sitar",
                "auris.physical.taiko",
                "auris.physical.timpani",
                "auris.physical.tin_whistle",
                "auris.physical.violin",
                "auris.synth.bass",
                "auris.synth.boom_bass",
                "auris.synth.botanical_kit",
                "auris.synth.brass",
                "auris.synth.chiptune",
                "auris.synth.drumkit",
                "auris.synth.edm_kit",
                "auris.synth.electro_kit",
                "auris.synth.fm2",
                "auris.synth.fm_ep",
                "auris.synth.formant_lead",
                "auris.synth.future_chord",
                "auris.synth.glass_bell",
                "auris.synth.gm_applause",
                "auris.synth.gm_bird_tweet",
                "auris.synth.gm_breath_noise",
                "auris.synth.gm_guitar_fret_noise",
                "auris.synth.gm_gunshot",
                "auris.synth.gm_helicopter",
                "auris.synth.gm_orchestra_hit",
                "auris.synth.gm_reverse_cymbal",
                "auris.synth.gm_seashore",
                "auris.synth.gm_telephone_ring",
                "auris.synth.growl_bass",
                "auris.synth.house_bass",
                "auris.synth.kick_bass",
                "auris.synth.lead",
                "auris.synth.modern_bass",
                "auris.synth.noisedrum",
                "auris.synth.pad",
                "auris.synth.percussion",
                "auris.synth.pluck",
                "auris.synth.prism",
                "auris.synth.pwm_strings",
                "auris.synth.reese_bass",
                "auris.synth.sfx",
                "auris.synth.sub_bass",
                "auris.synth.supersaw",
                "auris.synth.trap_kit",
                "auris.synth.vocal",
                "auris.synth.wavetable"
            ]
        );
        assert_eq!(registry.instruments().count(), 67);
        // The effects modelled the way the instruments are, beside the instruments.
        let effects: Vec<&str> = registry.effects().map(|d| d.id.as_ref()).collect();
        assert_eq!(
            effects,
            [
                "auris.fx.body",
                "auris.fx.cabinet",
                "auris.fx.plate",
                "auris.fx.rotary",
                "auris.fx.spring",
                "auris.fx.sympathetic",
                "auris.fx.tape",
                "auris.fx.tube",
            ]
        );
    }

    #[test]
    fn categories_group_the_instruments_for_the_browser() {
        let mut registry = PluginRegistry::new();
        registry.install::<SynthPack>();
        let drums: Vec<&str> = registry
            .instruments()
            .filter(|d| d.category == PluginCategory::Drum)
            .map(|d| d.id.as_ref())
            .collect();
        assert_eq!(
            drums,
            vec![
                "auris.synth.botanical_kit",
                "auris.synth.drumkit",
                "auris.synth.edm_kit",
                "auris.synth.electro_kit",
                "auris.synth.noisedrum",
                "auris.synth.percussion",
                "auris.synth.trap_kit"
            ]
        );
    }

    #[test]
    fn every_registered_instrument_renders_a_block() {
        let mut registry = PluginRegistry::new();
        registry.install::<SynthPack>();
        let ids: Vec<String> = registry.instruments().map(|d| d.id.to_string()).collect();

        for id in ids {
            let mut instrument = registry.create_instrument(&id).unwrap();
            instrument.prepare(&PrepareContext::new(44_100.0, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, 44_100.0);
            let events = [auris_core::NoteEvent::note_on(
                8,
                if kit_with_pads(&id) { 36 } else { 60 },
                0.8,
            )];
            let ctx = ProcessContext::realtime(44_100.0, 256, 0, 120.0, true);
            instrument.process(&events, &mut buffer, &ctx);

            assert_eq!(instrument.active_voices(), 1, "{id} did not start a voice");
            assert!(
                buffer.channel(0)[..8].iter().all(|s| *s == 0.0),
                "{id} ignored the event's frame offset"
            );
            assert!(buffer.peak() > 0.0, "{id} produced silence");
            assert!(
                buffer.channel(0).iter().all(|s| s.is_finite()),
                "{id} produced a non-finite sample"
            );
            // Every physical instrument (including the physical drum kit) places its notes
            // across the stereo field, and so do the subtractive and wavetable patches with a
            // stereo width (all but the basses).
            let stereo = id.starts_with("auris.physical.")
                || id == crate::DrumKit::ID
                || id == crate::AuxPercussion::ID
                || id == crate::BotanicalKit::ID
                || id.starts_with("auris.synth.gm_")
                || crate::AnalogPatch::from_id(&id).is_some_and(|p| !p.is_mono())
                || WavetablePatch::from_id(&id).is_some_and(|p| !p.is_mono())
                || id == Prism::ID;
            if stereo {
                assert!(buffer.channel(1).iter().all(|s| s.is_finite()));
                assert!(
                    peak(buffer.channel(1)) > 0.0,
                    "{id} left its right channel silent"
                );
            } else {
                assert_eq!(buffer.channel(0), buffer.channel(1), "{id} left a channel");
            }
        }
    }

    #[test]
    fn every_instrument_renders_into_a_mono_buffer() {
        // `spread_to_all_channels` and the stereo instruments have to cope with there being
        // nothing to spread to. A
        // single-channel bus is a real configuration, and indexing channel 1 would panic.
        for (id, mut instrument) in every_instrument() {
            instrument.prepare(&PrepareContext::new(48_000.0, 512, 1));
            let pitch = if kit_with_pads(&id) { 36 } else { 60 };
            let rendered = render(instrument.as_mut(), 512, 512, 1, &[note_on(0, pitch)]);
            assert_eq!(rendered.len(), 512);
            assert!(peak(&rendered) > 0.0, "{id} was silent on a mono buffer");
            assert!(
                rendered.iter().all(|s| s.is_finite()),
                "{id} went non-finite"
            );
        }
    }

    #[test]
    fn every_instrument_honours_an_event_frame_in_one_frame_blocks() {
        // The smallest block the engine can hand out is one frame. Segment splitting must not
        // produce an empty range, and the event still has to land on its own frame.
        for (id, mut instrument) in every_instrument() {
            instrument.prepare(&PrepareContext::new(48_000.0, 512, 2));
            let pitch = if kit_with_pads(&id) { 36 } else { 60 };
            // Three hundred frames, not a handful: a pipe is silent until its first wave
            // has been down the bore, a couple of milliseconds after the breath starts.
            let rendered = render(instrument.as_mut(), 300, 1, 2, &[note_on(3, pitch)]);
            assert!(
                rendered[..3].iter().all(|s| *s == 0.0),
                "{id} sounded before its event in one-frame blocks"
            );
            assert!(peak(&rendered[3..]) > 0.0, "{id} never started");
        }
    }

    #[test]
    fn every_instrument_is_deterministic() {
        // The realtime contract requires identical output for identical input and state, so
        // that an offline export matches what was heard. Any uninitialised or clock-derived
        // state — an unseeded noise register above all — would break this.
        let events = [note_on(10, 36), note_on(300, 38), note_on(1_000, 42)];
        for ((id, mut first), (_, mut second)) in
            every_instrument().into_iter().zip(every_instrument())
        {
            first.prepare(&PrepareContext::new(48_000.0, 512, 2));
            second.prepare(&PrepareContext::new(48_000.0, 512, 2));
            let a = render(first.as_mut(), 4_096, 512, 2, &events);
            let b = render(second.as_mut(), 4_096, 512, 2, &events);
            assert_eq!(a, b, "{id} does not render the same twice");
        }
    }

    #[test]
    fn every_pitched_instrument_sounds_where_its_note_asks_and_releases_by_key() {
        // A tuning has key 40 sound where key 64 does. Everything that is not a kit must then
        // play exactly what key 64 plays — the pitch decides the sound — and let it go when key
        // 40 is released, since the key is what names the note.
        let mut registry = PluginRegistry::new();
        registry.install::<SynthPack>();
        let kits: Vec<String> = registry
            .instruments()
            .filter(|d| d.category == PluginCategory::Drum)
            .map(|d| d.id.to_string())
            .collect();
        let retuned = [
            NoteEvent::NoteOn {
                frame: 0,
                key: 40,
                pitch: 64.0,
                velocity: 0.8,
            },
            NoteEvent::NoteOff {
                frame: 9_600,
                key: 40,
            },
        ];
        let plain = [
            NoteEvent::note_on(0, 64, 0.8),
            NoteEvent::NoteOff {
                frame: 9_600,
                key: 64,
            },
        ];
        let mut checked = 0;
        for ((id, mut tuned), (_, mut reference)) in
            every_instrument().into_iter().zip(every_instrument())
        {
            if kits.contains(&id) {
                continue;
            }
            tuned.prepare(&PrepareContext::new(48_000.0, 512, 2));
            reference.prepare(&PrepareContext::new(48_000.0, 512, 2));
            let a = render(tuned.as_mut(), 24_000, 512, 2, &retuned);
            let b = render(reference.as_mut(), 24_000, 512, 2, &plain);
            assert!(peak(&b) > 0.0, "{id} was silent");
            let first = a.iter().zip(&b).position(|(x, y)| x != y);
            assert_eq!(
                first, None,
                "{id} sounded by key, or did not release by it: they part at that frame"
            );
            checked += 1;
        }
        assert_eq!(checked, registry.instruments().count() - kits.len());
    }

    #[test]
    fn every_instrument_survives_process_before_prepare() {
        // The engine always prepares first, but a plugin that indexes an empty voice pool
        // would take the whole audio thread down if that order were ever broken.
        for (id, mut instrument) in every_instrument() {
            let rendered = render(instrument.as_mut(), 256, 128, 2, &[note_on(0, 60)]);
            assert!(
                rendered.iter().all(|s| *s == 0.0),
                "{id} produced audio without being prepared"
            );
        }
    }
    #[test]
    fn every_instrument_survives_a_sample_rate_too_low_to_be_one() {
        // A host may hand over any positive rate, and a project file may name one. Nothing
        // musical comes out at eight hertz, but nothing may panic or go non-finite either.
        for rate in [1.0, 8.0, 32.0, 1_000.0] {
            for (id, mut instrument) in every_instrument() {
                instrument.prepare(&PrepareContext::new(rate, 64, 2));
                let mut out = AudioBuffer::new(2, 64, rate);
                let ctx = ProcessContext::realtime(rate, 64, 0, 120.0, true);
                let events = [note_on(0, 36), note_on(1, 60), note_on(2, 96)];
                instrument.process(&events, &mut out, &ctx);
                for _ in 0..4 {
                    instrument.process(&[], &mut out, &ctx);
                }
                for channel in 0..2 {
                    assert!(
                        out.channel(channel).iter().all(|sample| sample.is_finite()),
                        "{id} at {rate} Hz"
                    );
                }
            }
        }
    }
}
