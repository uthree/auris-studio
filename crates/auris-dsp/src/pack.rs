//! Registration of every effect in this crate.

use auris_core::registry::{PluginPack, PluginRegistry};

use crate::chorus::Chorus;
use crate::compressor::Compressor;
use crate::delay::Delay;
use crate::dimension::HyperDimension;
use crate::distortion::Distortion;
use crate::eq::Equalizer;
use crate::filter::Filter;
use crate::flanger::Flanger;
use crate::gain::GainPan;
use crate::gate::Gate;
use crate::granular::GranularCloud;
use crate::guitar_amp::GuitarAmp;
use crate::limiter::Limiter;
use crate::multiband::MultibandCompressor;
use crate::phaser::Phaser;
use crate::pitch_shift::PitchShifter;
use crate::reverb::Reverb;
use crate::ring_mod::RingModulator;
use crate::spatial::Spatial;
use crate::trance_gate::TranceGate;
use crate::transient::TransientShaper;

/// Installs the built-in effects into a [`PluginRegistry`].
///
/// ```
/// use auris_core::registry::PluginRegistry;
/// use auris_dsp::DspPack;
///
/// let mut registry = PluginRegistry::new();
/// registry.install::<DspPack>();
/// assert!(registry.has_effect("auris.fx.reverb"));
/// ```
pub struct DspPack;

impl PluginPack for DspPack {
    fn register(registry: &mut PluginRegistry) {
        registry.register_effect(|| Box::new(GainPan::new()));
        registry.register_effect(|| Box::new(Equalizer::new()));
        registry.register_effect(|| Box::new(Compressor::new()));
        registry.register_effect(|| Box::new(Delay::new()));
        registry.register_effect(|| Box::new(Chorus::new()));
        registry.register_effect(|| Box::new(Reverb::new()));
        registry.register_effect(|| Box::new(Distortion::new()));
        registry.register_effect(|| Box::new(GuitarAmp::new()));
        registry.register_effect(|| Box::new(Limiter::new()));
        registry.register_effect(|| Box::new(Filter::new()));
        registry.register_effect(|| Box::new(RingModulator::new()));
        registry.register_effect(|| Box::new(PitchShifter::new()));
        registry.register_effect(|| Box::new(TransientShaper::new()));
        registry.register_effect(|| Box::new(Gate::new()));
        registry.register_effect(|| Box::new(GranularCloud::new()));
        registry.register_effect(|| Box::new(TranceGate::new()));
        registry.register_effect(|| Box::new(Spatial::new()));
        registry.register_effect(|| Box::new(HyperDimension::new()));
        registry.register_effect(|| Box::new(Flanger::new()));
        registry.register_effect(|| Box::new(Phaser::new()));
        registry.register_effect(|| Box::new(MultibandCompressor::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::AudioBuffer;
    use auris_core::plugin::{Effect, PluginKind, PrepareContext, ProcessContext};
    use auris_core::resonance::{ResonanceFrame, ResonanceKind};

    const SR: f64 = 48_000.0;
    const FRAMES: usize = 2_048;

    const EXPECTED_IDS: [&str; 21] = [
        "auris.fx.chorus",
        "auris.fx.compressor",
        "auris.fx.delay",
        "auris.fx.dimension",
        "auris.fx.distortion",
        "auris.fx.eq",
        "auris.fx.filter",
        "auris.fx.flanger",
        "auris.fx.gain",
        "auris.fx.gate",
        "auris.fx.granular",
        "auris.fx.guitar_amp",
        "auris.fx.limiter",
        "auris.fx.multiband",
        "auris.fx.phaser",
        "auris.fx.pitch_shift",
        "auris.fx.reverb",
        "auris.fx.ring_mod",
        "auris.fx.spatial",
        "auris.fx.trance_gate",
        "auris.fx.transient",
    ];

    fn registry() -> PluginRegistry {
        let mut registry = PluginRegistry::new();
        registry.install::<DspPack>();
        registry
    }

    fn every_effect() -> Vec<(String, Box<dyn Effect>)> {
        let registry = registry();
        EXPECTED_IDS
            .iter()
            .map(|id| ((*id).to_string(), registry.create_effect(id).unwrap()))
            .collect()
    }

    fn context() -> ProcessContext {
        ProcessContext::realtime(SR, FRAMES, 0, 120.0, true)
    }

    #[test]
    fn the_pack_registers_all_effects() {
        let registry = registry();
        assert_eq!(registry.len(), EXPECTED_IDS.len());
        let ids: Vec<&str> = registry.effects().map(|d| d.id.as_ref()).collect();
        assert_eq!(ids, EXPECTED_IDS);
        for descriptor in registry.effects() {
            assert_eq!(descriptor.kind, PluginKind::Effect);
            assert!(!descriptor.name.is_empty());
        }
    }

    #[test]
    fn every_effect_turns_silence_into_silence() {
        for (id, mut effect) in every_effect() {
            effect.prepare(&PrepareContext::new(SR, FRAMES, 2));
            let mut buffer = AudioBuffer::stereo(FRAMES, SR);
            for _ in 0..4 {
                effect.process(&mut buffer, &context());
            }
            assert_eq!(buffer.peak(), 0.0, "{id} produced output from silence");
        }
    }

    #[test]
    fn every_effect_keeps_a_signal_finite_and_bounded() {
        let step = std::f32::consts::TAU * 440.0 / SR as f32;
        for (id, mut effect) in every_effect() {
            effect.prepare(&PrepareContext::new(SR, FRAMES, 2));
            for block in 0..32 {
                let mut buffer = AudioBuffer::stereo(FRAMES, SR);
                for channel in buffer.channels_mut() {
                    for (n, sample) in channel.iter_mut().enumerate() {
                        let phase = step * (block * FRAMES + n) as f32;
                        *sample = phase.sin() * 0.7;
                    }
                }
                effect.process(&mut buffer, &context());
                assert!(
                    buffer.channels().iter().flatten().all(|s| s.is_finite()),
                    "{id} produced a non-finite sample in block {block}"
                );
                assert!(
                    buffer.peak() < 32.0,
                    "{id} peaked at {} in block {block}",
                    buffer.peak()
                );
            }
        }
    }

    #[test]
    fn every_effect_round_trips_its_state() {
        for (id, mut effect) in every_effect() {
            // The value each parameter should end up holding: 70 % of the way up its range,
            // put through the descriptor's own clamp so toggles and choices land on a step.
            let wanted: Vec<(String, f32)> = effect
                .parameters()
                .iter()
                .map(|d| (d.key.to_string(), d.clamp(d.min + (d.max - d.min) * 0.7)))
                .collect();
            for (key, value) in &wanted {
                assert!(effect.set_param_by_key(key, *value), "{id}/{key} unknown");
            }
            // Comparing the two instances alone would pass even if `set_param` did nothing at
            // all, since both would then be sitting on their defaults.
            for (key, value) in &wanted {
                assert_eq!(
                    effect.param_by_key(key),
                    Some(*value),
                    "{id}/{key} did not take the value it was given"
                );
            }

            let saved = effect.save_state();
            assert_eq!(saved.params.len(), wanted.len(), "{id}");

            let mut restored = registry().create_effect(&id).unwrap();
            restored.load_state(&saved);
            for (key, value) in &wanted {
                assert_eq!(
                    restored.param_by_key(key),
                    Some(*value),
                    "{id}/{key} did not round trip"
                );
            }
        }
    }

    #[test]
    fn every_effect_is_independent_of_the_block_size() {
        // The host is free to change the block size between callbacks, and the offline renderer
        // uses a different one from the device. Any state an effect carries per block rather
        // than per sample — a ramp restarted at the block boundary, a detector reset, a filter
        // flushed — shows up here as a mismatch against the single-block reference.
        const TOTAL: usize = 4_096;

        fn material(frames: usize) -> AudioBuffer {
            let mut buffer = AudioBuffer::stereo(frames, SR);
            for (channel, samples) in buffer.channels_mut().iter_mut().enumerate() {
                for (n, sample) in samples.iter_mut().enumerate() {
                    let t = n as f32 / SR as f32;
                    let detune = 220.0 + 50.0 * channel as f32;
                    *sample = (std::f32::consts::TAU * detune * t).sin() * 0.6
                        + (std::f32::consts::TAU * 3_000.0 * t).sin() * 0.2;
                }
            }
            buffer
        }

        for (id, mut whole) in every_effect() {
            whole.prepare(&PrepareContext::new(SR, TOTAL, 2));
            let mut reference = material(TOTAL);
            whole.process(
                &mut reference,
                &ProcessContext::realtime(SR, TOTAL, 0, 120.0, true),
            );

            for block_frames in [1usize, 7, 64, 513] {
                let mut split = registry().create_effect(&id).unwrap();
                split.prepare(&PrepareContext::new(SR, TOTAL, 2));

                let source = material(TOTAL);
                let mut collected = AudioBuffer::stereo(TOTAL, SR);
                let mut scratch = AudioBuffer::stereo(0, SR);
                let mut start = 0;
                while start < TOTAL {
                    let frames = block_frames.min(TOTAL - start);
                    scratch.set_frame_count(frames);
                    for channel in 0..2 {
                        scratch
                            .channel_mut(channel)
                            .copy_from_slice(&source.channel(channel)[start..start + frames]);
                    }
                    split.process(
                        &mut scratch,
                        &ProcessContext::realtime(SR, frames, start as u64, 120.0, true),
                    );
                    for channel in 0..2 {
                        collected.channel_mut(channel)[start..start + frames]
                            .copy_from_slice(scratch.channel(channel));
                    }
                    start += frames;
                }

                for channel in 0..2 {
                    for frame in 0..TOTAL {
                        let expected = reference.channel(channel)[frame];
                        let actual = collected.channel(channel)[frame];
                        assert!(
                            (expected - actual).abs() < 1.0e-4,
                            "{id} in blocks of {block_frames}: channel {channel} frame {frame} \
                             was {actual}, one block gave {expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_effect_tolerates_a_channel_count_prepare_did_not_expect() {
        // The engine is supposed to prepare an effect with the channel count it will hand to
        // `process`, but a mismatch must degrade rather than panic or read out of bounds.
        // Effects with per-channel state process `min(prepared, actual)` channels and leave the
        // rest untouched; nothing may index past either end.
        for (prepared, actual) in [(1usize, 4usize), (6, 2), (2, 1), (1, 2), (6, 1)] {
            for (id, mut effect) in every_effect() {
                effect.prepare(&PrepareContext::new(SR, FRAMES, prepared));
                let mut buffer = AudioBuffer::new(actual, FRAMES, SR);
                for channel in buffer.channels_mut() {
                    for (n, sample) in channel.iter_mut().enumerate() {
                        *sample = ((n % 64) as f32 / 32.0) - 1.0;
                    }
                }
                effect.process(&mut buffer, &context());
                assert!(
                    buffer.channels().iter().flatten().all(|s| s.is_finite()),
                    "{id} prepared for {prepared} channels broke on {actual}"
                );
            }
        }
    }

    #[test]
    fn every_effect_survives_being_processed_before_prepare() {
        // `Effect::prepare` is documented as being called before rendering, but a UI that audits
        // a freshly created plugin must not be able to crash the process by skipping it.
        for (id, mut effect) in every_effect() {
            let mut buffer = AudioBuffer::stereo(64, SR);
            for channel in buffer.channels_mut() {
                for (n, sample) in channel.iter_mut().enumerate() {
                    *sample = (n as f32 * 0.05).sin() * 0.5;
                }
            }
            effect.process(
                &mut buffer,
                &ProcessContext::realtime(SR, 64, 0, 120.0, true),
            );
            assert!(
                buffer.channels().iter().flatten().all(|s| s.is_finite()),
                "{id} misbehaved without a prepare"
            );

            let mut empty = AudioBuffer::stereo(0, SR);
            effect.process(&mut empty, &ProcessContext::realtime(SR, 0, 0, 120.0, true));
        }
    }

    #[test]
    fn every_effect_survives_mono_and_surround_buffers() {
        for channel_count in [1usize, 2, 6] {
            for (id, mut effect) in every_effect() {
                effect.prepare(&PrepareContext::new(SR, FRAMES, channel_count));
                let mut buffer = AudioBuffer::new(channel_count, FRAMES, SR);
                for channel in buffer.channels_mut() {
                    for (n, sample) in channel.iter_mut().enumerate() {
                        *sample = ((n % 64) as f32 / 32.0) - 1.0;
                    }
                }
                effect.process(&mut buffer, &context());
                assert!(
                    buffer.channels().iter().flatten().all(|s| s.is_finite()),
                    "{id} broke on {channel_count} channels"
                );
            }
        }
    }

    #[test]
    fn only_the_time_based_effects_report_a_tail() {
        let registry = registry();
        for id in ["auris.fx.gain", "auris.fx.eq", "auris.fx.distortion"] {
            let mut effect = registry.create_effect(id).unwrap();
            effect.prepare(&PrepareContext::new(SR, FRAMES, 2));
            assert_eq!(effect.tail_frames(), 0, "{id}");
            assert_eq!(effect.latency_frames(), 0, "{id}");
        }
        for id in ["auris.fx.delay", "auris.fx.reverb"] {
            let mut effect = registry.create_effect(id).unwrap();
            effect.prepare(&PrepareContext::new(SR, FRAMES, 2));
            assert!(effect.tail_frames() > 4_800, "{id} reported no tail");
            assert_eq!(effect.latency_frames(), 0, "{id}");
        }
        // The chorus reads at most a few tens of milliseconds back: a tail, but a short one.
        let mut chorus = registry.create_effect("auris.fx.chorus").unwrap();
        chorus.prepare(&PrepareContext::new(SR, FRAMES, 2));
        assert!((1..4_800).contains(&chorus.tail_frames()));
        assert_eq!(chorus.latency_frames(), 0);
    }

    /// What each effect is pictured as. The equaliser is not in it: the window draws that one
    /// over a spectrum of its own.
    const PICTURED: [(&str, ResonanceKind); 20] = [
        ("auris.fx.chorus", ResonanceKind::Modulation),
        ("auris.fx.compressor", ResonanceKind::Dynamics),
        ("auris.fx.delay", ResonanceKind::Echo),
        ("auris.fx.dimension", ResonanceKind::Modulation),
        ("auris.fx.distortion", ResonanceKind::Shaper),
        ("auris.fx.filter", ResonanceKind::Filter),
        ("auris.fx.flanger", ResonanceKind::Modulation),
        ("auris.fx.gain", ResonanceKind::Stereo),
        ("auris.fx.gate", ResonanceKind::Dynamics),
        ("auris.fx.granular", ResonanceKind::Grains),
        ("auris.fx.guitar_amp", ResonanceKind::Shaper),
        ("auris.fx.limiter", ResonanceKind::Dynamics),
        ("auris.fx.multiband", ResonanceKind::Dynamics),
        ("auris.fx.phaser", ResonanceKind::Modulation),
        ("auris.fx.pitch_shift", ResonanceKind::Heads),
        ("auris.fx.reverb", ResonanceKind::Space),
        ("auris.fx.ring_mod", ResonanceKind::Carrier),
        ("auris.fx.spatial", ResonanceKind::Stereo),
        ("auris.fx.trance_gate", ResonanceKind::Dynamics),
        ("auris.fx.transient", ResonanceKind::Dynamics),
    ];

    /// Plays `blocks` blocks of two uneven tones through an effect and answers what came out.
    fn play(effect: &mut dyn Effect, channels: usize, blocks: usize, frames: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        for block in 0..blocks {
            let mut buffer = AudioBuffer::new(channels, frames, SR);
            for (channel, samples) in buffer.channels_mut().iter_mut().enumerate() {
                for (n, sample) in samples.iter_mut().enumerate() {
                    let t = (block * frames + n) as f32 / SR as f32;
                    // Half a second on and half off, so that everything with a tail has one.
                    let loud = if t.fract() < 0.5 { 0.7 } else { 0.0 };
                    let hz = 220.0 + 110.0 * channel as f32;
                    *sample = (std::f32::consts::TAU * hz * t).sin() * loud;
                }
            }
            let start = (block * frames) as u64;
            effect.process(
                &mut buffer,
                &ProcessContext::realtime(SR, frames, start, 120.0, true),
            );
            heard.extend(buffer.channels().iter().flatten());
        }
        heard
    }

    /// Whether everything a frame says is a number.
    fn is_finite(frame: &ResonanceFrame) -> bool {
        let strings = frame.strings.iter().flat_map(|string| {
            string
                .points
                .iter()
                .copied()
                .chain([string.pitch, string.level])
        });
        [frame.input, frame.output]
            .into_iter()
            .chain(strings)
            .chain(frame.response)
            .chain(frame.curve.into_iter().flatten())
            .chain(frame.trace.into_iter().flatten())
            .chain(frame.values)
            .all(f32::is_finite)
    }

    #[test]
    fn every_effect_but_the_equaliser_says_what_it_is_doing_while_it_is_watched() {
        for (id, mut effect) in every_effect() {
            let kind = PICTURED.iter().find(|(pictured, _)| *pictured == id);
            let monitor = effect.resonance_monitor();
            assert_eq!(monitor.is_some(), kind.is_some(), "{id}");
            let (Some(monitor), Some((_, kind))) = (monitor, kind) else {
                assert_eq!(id, "auris.fx.eq");
                continue;
            };
            effect.prepare(&PrepareContext::new(SR, 512, 2));
            play(effect.as_mut(), 2, 20, 512);
            assert_eq!(monitor.published(), 0, "{id} with nobody looking");
            assert_eq!(monitor.read(), None, "{id}");

            monitor.watch(true);
            play(effect.as_mut(), 2, 20, 512);
            let frame = monitor
                .read()
                .unwrap_or_else(|| panic!("{id} said nothing"));
            assert_eq!(frame.kind, *kind, "{id}");
            assert!(is_finite(&frame), "{id}");
            assert!(frame.input > 0.69 && frame.input < 0.71, "{id}");
            assert!(frame.output > 0.0, "{id}");
            assert!(frame.curve_len > 0, "{id} drew nothing");
            // About thirty times a second, and never once a block.
            let published = monitor.published();
            assert!((4..=8).contains(&published), "{id} published {published}");

            monitor.watch(false);
            play(effect.as_mut(), 2, 20, 512);
            assert_eq!(monitor.published(), published, "{id} went on talking");
        }
    }

    #[test]
    fn watching_an_effect_changes_nothing_it_plays() {
        for channels in [1, 2, 6] {
            for wild in [false, true] {
                for ((id, mut alone), (_, mut watched)) in
                    every_effect().into_iter().zip(every_effect())
                {
                    for effect in [&mut alone, &mut watched] {
                        if wild {
                            let settings: Vec<_> = effect
                                .parameters()
                                .iter()
                                .map(|d| (d.id, d.clamp(d.min + (d.max - d.min) * 0.7)))
                                .collect();
                            for (parameter, value) in settings {
                                effect.set_param(parameter, value);
                            }
                        }
                        effect.prepare(&PrepareContext::new(SR, 333, channels));
                    }
                    if let Some(monitor) = watched.resonance_monitor() {
                        monitor.watch(true);
                    }
                    let expected = play(alone.as_mut(), channels, 100, 333);
                    let heard = play(watched.as_mut(), channels, 100, 333);
                    let differs = expected
                        .iter()
                        .zip(&heard)
                        .position(|(a, b)| a.to_bits() != b.to_bits());
                    assert_eq!(differs, None, "{id} on {channels} channels");
                }
            }
        }
    }

    #[test]
    fn a_watched_effect_survives_whatever_it_is_given() {
        for (id, mut effect) in every_effect() {
            let Some(monitor) = effect.resonance_monitor() else {
                continue;
            };
            monitor.watch(true);
            let give = |effect: &mut dyn Effect, channels: usize, frames: usize, sample: f32| {
                let mut buffer = AudioBuffer::new(channels, frames, SR);
                for channel in buffer.channels_mut() {
                    channel.fill(sample);
                }
                effect.process(
                    &mut buffer,
                    &ProcessContext::realtime(SR, frames, 0, 120.0, true),
                );
                if let Some(frame) = monitor.read() {
                    assert!(is_finite(&frame), "{id}: {channels}x{frames} of {sample}");
                }
            };
            // Before it has been prepared, with nothing to do, and with more and fewer channels
            // than it was prepared for.
            give(effect.as_mut(), 2, 64, 0.5);
            give(effect.as_mut(), 2, 0, 0.0);
            effect.prepare(&PrepareContext::new(SR, 4_096, 2));
            for channels in [1, 2, 6] {
                for sample in [0.0, 0.5, 1.0e6, f32::INFINITY, f32::NAN, 0.0] {
                    give(effect.as_mut(), channels, 1, sample);
                    give(effect.as_mut(), channels, 4_096, sample);
                }
            }
            effect.reset();
            give(effect.as_mut(), 2, 4_096, 0.0);
            assert!(monitor.published() > 0, "{id}");
        }
    }
}
