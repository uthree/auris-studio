//! Numeric guards for every physical instrument: what each is tuned to, how it decays and how
//! it answers the player.

use auris_core::motion::MotionGeometry;
use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamId, Parameterized, PrepareContext, ProcessContext,
};

use super::{Model, Physical, Quality};
use crate::test_support::{Rig, count_allocations, goertzel, peak, peak_db, rms};

/// An instrument heard at its bridge or its mouth: no body, one player with a steady hand.
fn bare(model: Model) -> Physical {
    let mut instrument = Physical::new(model);
    instrument.set_param_by_key("body", 0.0);
    instrument.set_param_by_key("players", 1.0);
    instrument.set_param_by_key("vibrato", 0.0);
    instrument
}

fn rig(model: Model, rate: f64) -> Rig {
    Rig::new(Box::new(bare(model)), rate, 256, 2)
}

fn whole(model: Model) -> Rig {
    Rig::new(Box::new(Physical::new(model)), 48_000.0, 256, 2)
}

fn on(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(0, pitch, velocity)
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame, key: pitch }
}

fn controller(frame: u32, number: u8, value: f32) -> NoteEvent {
    NoteEvent::Controller {
        frame,
        number,
        value,
    }
}

fn hz(pitch: u8) -> f64 {
    f64::from(pitch_to_hz(f32::from(pitch)))
}

fn level_db(samples: &[f32]) -> f64 {
    20.0 * f64::from(rms(samples)).max(1e-12).log10()
}

/// Cents from `hz` at which the spectrum peaks, searched within `range` in tenths of a cent.
fn peak_cents(samples: &[f32], rate: f64, hz: f64, range: std::ops::RangeInclusive<i32>) -> f64 {
    range
        .map(|tenths| f64::from(tenths) * 0.1)
        .max_by(|a, b| {
            let strength = |cents: f64| goertzel(samples, rate, hz * (cents / 1200.0).exp2());
            strength(*a).total_cmp(&strength(*b))
        })
        .unwrap()
}

/// The strongest reading of a stiff string's `n`th partial, which runs a little sharp of
/// `n` times the fundamental.
fn partial(samples: &[f32], fundamental: f64, n: f64) -> f64 {
    (-3..=14)
        .map(|step| {
            goertzel(
                samples,
                48_000.0,
                fundamental * n * (1.0 + f64::from(step) * 0.002),
            )
        })
        .fold(0.0, f64::max)
}

/// How much of `samples` is at `hz`, read through a Hann window: a short stretch of sound
/// has neighbouring partials a few bins away, and a bare rectangle lets them leak in.
fn windowed(samples: &[f32], rate: f64, hz: f64) -> f64 {
    let last = (samples.len() - 1) as f64;
    let shaped: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(n, sample)| {
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / last).cos();
            (f64::from(*sample) * window * 2.0) as f32
        })
        .collect();
    goertzel(&shaped, rate, hz)
}

/// Where a stiff string's `n`th partial stands, in hertz.
fn partial_hz(samples: &[f32], fundamental: f64, n: f64) -> f64 {
    (-3..=14)
        .map(|step| fundamental * n * (1.0 + f64::from(step) * 0.002))
        .map(|hz| (windowed(samples, 48_000.0, hz), hz))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
        .1
}

/// A note in each model's range whose own frequency is one of its partials.
fn home(model: Model) -> u8 {
    match model {
        Model::Bass => 45,
        Model::TinWhistle => 81,
        _ => 69,
    }
}

#[test]
fn every_model_plays_its_key_at_every_rate() {
    for model in Model::ALL {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut rig = rig(model, rate);
            let pitch = home(model);
            let samples = rig.render(rate as usize, &[on(pitch, 0.8)]);
            let steady = &samples[(rate * 0.25) as usize..(rate * 0.9) as usize];
            let cents = peak_cents(steady, rate, hz(pitch), -400..=400);
            // A hard pluck starts a few cents sharp and a bow's grip pulls a note a little
            // flat; nothing is further out than a player's ear would let it be.
            assert!(cents.abs() < 6.0, "{model:?} at {rate}: {cents} cents");
            assert!(
                goertzel(steady, rate, hz(pitch)) > 1.0e-4,
                "{model:?} has no fundamental"
            );
        }
    }
}

#[test]
fn every_model_is_in_tune_across_its_playing_register() {
    for (model, pitches) in [
        (Model::HammeredDulcimer, [50, 62, 86]),
        (Model::Guitar, [40, 60, 81]),
        (Model::ElectricGuitar, [40, 64, 86]),
        (Model::Bass, [28, 40, 55]),
        (Model::Violin, [36, 60, 88]),
        (Model::Erhu, [48, 69, 88]),
        (Model::Mallet, [45, 65, 93]),
        (Model::ElectricPiano, [28, 60, 93]),
        (Model::Clarinet, [50, 67, 86]),
        (Model::Saxophone, [49, 66, 80]),
        (Model::Bagpipe, [55, 69, 88]),
        (Model::TinWhistle, [74, 86, 98]),
        (Model::Shakuhachi, [55, 69, 88]),
        (Model::Ocarina, [50, 69, 93]),
        (Model::Brass, [55, 67, 82]),
        (Model::Harp, [36, 60, 91]),
        (Model::Handpan, [48, 62, 81]),
        (Model::Timpani, [40, 48, 55]),
        (Model::Taiko, [36, 60, 84]),
        (Model::Harpsichord, [29, 60, 89]),
        (Model::Koto, [43, 62, 86]),
        (Model::Sitar, [43, 62, 86]),
    ] {
        let mut rig = rig(model, 48_000.0);
        for pitch in pitches {
            rig.instrument.reset();
            let samples = rig.render(48_000, &[on(pitch, 0.6)]);
            let cents = peak_cents(&samples[12_000..40_000], 48_000.0, hz(pitch), -300..=300);
            assert!(cents.abs() < 7.0, "{model:?} MIDI {pitch}: {cents} cents");
        }
    }
}

#[test]
fn nothing_depends_on_the_hosts_block_size() {
    // Every control moves on a clock that counts samples, not blocks, so a render is the same
    // whether the host asks for 64 frames at a time or 1024 — sample for sample.
    for model in Model::ALL {
        let pitch = home(model);
        let events = [
            NoteEvent::note_on(73, pitch, 0.8),
            controller(900, 64, 1.0),
            NoteEvent::note_on(1_301, pitch + 4, 0.5),
            NoteEvent::PitchBend {
                frame: 2_000,
                semitones: 0.5,
            },
            controller(2_600, 11, 0.6),
            off(3_333, pitch),
            controller(5_000, 64, 0.0),
            off(6_100, pitch + 4),
        ];
        let mut renders = Vec::new();
        for block in [64, 250, 1_024] {
            let mut rig = Rig::new(Box::new(Physical::new(model)), 48_000.0, block, 2);
            renders.push(rig.render_stereo(12_000, &events));
        }
        assert!(peak(&renders[0].0) > 0.0);
        assert!(
            renders[0] == renders[1],
            "{model:?}: 64 and 250 frames differ"
        );
        assert!(
            renders[0] == renders[2],
            "{model:?}: 64 and 1024 frames differ"
        );
    }
}

#[test]
fn a_reset_instrument_plays_the_same_again() {
    for model in Model::ALL {
        let mut rig = whole(model);
        let events = [on(home(model), 0.8), on(home(model) + 7, 0.6)];
        let first = rig.render(6_000, &events);
        rig.instrument.reset();
        let second = rig.render(6_000, &events);
        assert!(
            first == second,
            "{model:?} remembered something across a reset"
        );
    }
}

#[test]
fn velocity_is_heard_as_level_in_every_model() {
    for model in Model::ALL {
        let mut instrument = rig(model, 48_000.0);
        let soft = instrument.render(14_400, &[on(home(model), 0.25)]);
        instrument.instrument.reset();
        let loud = instrument.render(14_400, &[on(home(model), 0.9)]);
        let (soft, loud) = (rms(&soft[4_800..]), rms(&loud[4_800..]));
        assert!(loud > soft * 1.5, "{model:?}: {loud} against {soft}");
    }
}

#[test]
fn struck_and_plucked_models_decay_while_bowed_and_blown_ones_sustain() {
    for model in Model::ALL {
        let mut rig = rig(model, 48_000.0);
        if !model.is_sustained() {
            // The harp's decay is set at C3, and its A4 dies three times as fast as that.
            let decay = if model == Model::Harp { 2.4 } else { 0.8 };
            rig.set_param("decay", decay);
        }
        let samples = rig.render(96_000, &[on(home(model), 0.8)]);
        let early = rms(&samples[14_400..24_000]);
        let late = rms(&samples[81_600..91_200]);
        if model.is_sustained() {
            assert!(
                (late / early - 1.0).abs() < 0.35,
                "{model:?} did not hold its level: {early} then {late}"
            );
        } else {
            assert!(
                late < early * 0.1,
                "{model:?} did not decay: {early} then {late}"
            );
        }
    }
}

#[test]
fn every_model_stays_bounded_at_the_ends_of_every_control() {
    for model in Model::ALL {
        for top in [false, true] {
            let mut rig = whole(model);
            let ends: Vec<_> = rig
                .instrument
                .parameters()
                .iter()
                .filter(|p| p.key != "level")
                .map(|p| (p.id, if top { p.max } else { p.min }))
                .collect();
            for (id, value) in ends {
                rig.instrument.set_param(id, value);
            }
            let events: Vec<_> = (0..=127).step_by(7).map(|pitch| on(pitch, 1.0)).collect();
            let samples = rig.render(48_000, &events);
            assert!(
                samples.iter().all(|s| s.is_finite()),
                "{model:?} went non-finite"
            );
            assert!(peak(&samples) < 16.0, "{model:?}: {}", peak(&samples));
            // A long release is still a release: every voice ends in the end.
            rig.set_param("release", 0.2);
            let released = rig.render(288_000, &[NoteEvent::AllNotesOff { frame: 0 }]);
            assert!(
                peak(&released[280_000..]) < 1.0e-3,
                "{model:?} never came to rest: {}",
                peak(&released[280_000..])
            );
        }
    }
}

#[test]
fn all_sound_off_is_silence_within_a_few_milliseconds() {
    for model in Model::ALL {
        let mut rig = rig(model, 48_000.0);
        // The sympathetic strings of a pedalled piano are not voices; the test is of voices.
        rig.instrument.set_param_by_key("sympathetic", 0.0);
        rig.render(9_600, &[on(home(model), 0.9), controller(0, 64, 1.0)]);
        let killed = rig.render(9_600, &[NoteEvent::AllSoundOff { frame: 0 }]);
        assert!(
            peak(&killed[240..]) < 2.0e-3,
            "{model:?} still sounding: {}",
            peak(&killed[240..])
        );
        rig.render(48_000, &[]);
        assert_eq!(rig.instrument.active_voices(), 0, "{model:?}");
    }
}

#[test]
fn nothing_on_the_audio_thread_allocates() {
    for model in Model::ALL {
        let mut instrument = Physical::new(model);
        instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
        let monitor = instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let mut buffer = AudioBuffer::stereo(256, 48_000.0);
        let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
        let controls: Vec<(ParamId, f32)> = instrument
            .parameters()
            .iter()
            .map(|p| (p.id, p.default))
            .collect();
        let quality = instrument.descriptor_for_key("quality").unwrap().id;
        let allocations = count_allocations(|| {
            for pitch in 30..100_u8 {
                // Every control is moved, every quality struck, and the pool overrun.
                let (id, value) = controls[usize::from(pitch) % controls.len()];
                instrument.set_param(id, value);
                instrument.set_param(quality, f32::from(pitch % 3));
                instrument.process(
                    &[
                        controller(0, 20, 0.3),
                        on(pitch, 0.8),
                        controller(40, 64, f32::from(pitch % 2)),
                        NoteEvent::PitchBend {
                            frame: 90,
                            semitones: 0.2,
                        },
                        off(200, pitch - 2),
                    ],
                    &mut buffer,
                    &ctx,
                );
            }
            instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
            instrument.reset();
        });
        assert_eq!(allocations, 0, "{model:?} allocated on the audio thread");
    }
}

#[test]
fn watching_a_body_changes_nothing_that_is_heard() {
    for model in Model::ALL {
        let mut watched = whole(model);
        let mut plain = whole(model);
        let monitor = watched.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let events = [
            on(home(model), 0.75),
            NoteEvent::PitchBend {
                frame: 150,
                semitones: 0.25,
            },
        ];
        assert!(watched.render(4_800, &events) == plain.render(4_800, &events));
        let frame = monitor.read().unwrap();
        assert_eq!(frame.active, 1);
        assert_eq!(frame.geometry, model.geometry());
        assert_eq!(frame.voices[0].pitch, f32::from(home(model)) + 0.25);
        assert!(frame.voices[0].level > 0.0 && frame.voices[0].held);
        assert!(frame.voices[0].points.iter().all(|v| v.is_finite()));
        assert!(
            frame.voices[0].points.iter().any(|v| v.abs() > 1.0e-6),
            "{model:?} has no observed motion"
        );
        if frame.geometry == MotionGeometry::String {
            assert_eq!(frame.voices[0].points[0], 0.0);
            assert_eq!(frame.voices[0].points[63], 0.0);
        }
        watched.instrument.reset();
        assert_eq!(monitor.read().unwrap().active, 0);
    }
}

#[test]
fn every_model_offers_one_quality() {
    for model in Model::ALL {
        let instrument = Physical::new(model);
        let qualities: Vec<_> = instrument
            .parameters()
            .iter()
            .filter(|descriptor| descriptor.key.contains("quality"))
            .collect();
        assert_eq!(qualities.len(), 1, "{model:?}");
        assert_eq!(qualities[0].key, "quality", "{model:?}");
        assert_eq!(qualities[0].choices.len(), 3);
        assert_eq!(Quality::from_value(qualities[0].default), Quality::Standard);
        assert_eq!(instrument.quality(), Quality::Standard);
        for (index, descriptor) in instrument.parameters().iter().enumerate() {
            assert_eq!(
                descriptor.id.index(),
                index,
                "{model:?} `{}`",
                descriptor.key
            );
        }
        assert_eq!(Model::from_id(model.id()), Some(model));
    }
}

/// Renders one note through `process` directly, offline or live.
fn render_note(instrument: &mut Physical, pitch: u8, frames: usize, offline: bool) -> Vec<f32> {
    instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
    let mut buffer = AudioBuffer::stereo(256, 48_000.0);
    let ctx = ProcessContext {
        is_offline: offline,
        ..ProcessContext::realtime(48_000.0, 256, 0, 120.0, true)
    };
    let mut samples = Vec::with_capacity(frames);
    for block in 0..frames.div_ceil(256) {
        let events = if block == 0 {
            vec![on(pitch, 0.8)]
        } else {
            Vec::new()
        };
        instrument.process(&events, &mut buffer, &ctx);
        samples.extend_from_slice(buffer.channel(0));
    }
    samples
}

#[test]
fn piano_radiation_on_a_chord_is_sample_exact_across_blocks_and_resets() {
    let render = |piano: &mut Physical, block: usize| {
        let rate = 48_000.0;
        let mut buffer = AudioBuffer::stereo(block, rate);
        let mut output = Vec::with_capacity(6144);
        for start in (0..3072).step_by(block) {
            let events = [on(48, 0.85), on(60, 0.72), on(70, 0.95), on(84, 0.65)];
            piano.process(
                if start == 0 { &events } else { &[] },
                &mut buffer,
                &ProcessContext::realtime(rate, block, start as u64, 120.0, true),
            );
            let frames = block.min(3072 - start);
            for i in 0..frames {
                output.extend([buffer.channel(0)[i], buffer.channel(1)[i]]);
            }
        }
        output
    };
    let mut a = Physical::new(Model::Piano);
    a.prepare(&PrepareContext::new(48_000.0, 256, 2));
    let mut b = Physical::new(Model::Piano);
    b.prepare(&PrepareContext::new(48_000.0, 127, 2));
    let reference = render(&mut a, 256);
    assert!(peak(&reference) > 0.01);
    assert_eq!(reference, render(&mut b, 127));
    a.reset();
    assert_eq!(reference, render(&mut a, 256));
}

#[test]
fn an_offline_block_sounds_exactly_as_a_live_one() {
    for model in [
        Model::Piano,
        Model::Guitar,
        Model::Violin,
        Model::Clarinet,
        Model::Saxophone,
    ] {
        let pitch = if matches!(model, Model::Clarinet | Model::Saxophone) {
            57
        } else {
            33
        };
        let mut renders = Vec::new();
        for quality in [Quality::Draft, Quality::Standard, Quality::High] {
            let mut instrument = bare(model);
            instrument.set_param_by_key("quality", quality.value());
            let live = render_note(&mut instrument, pitch, 12_000, false);
            let offline = render_note(&mut instrument, pitch, 12_000, true);
            assert!(live == offline, "{model:?} at {quality:?}");
            renders.push(live);
        }
        assert!(
            renders[0] != renders[2],
            "{model:?} sounds the same at every quality"
        );
    }
}

#[test]
fn draft_keeps_the_note_and_gives_up_only_its_top() {
    for (model, pitch, ceiling) in [
        (Model::Piano, 33, -20.0),
        (Model::Piano, 60, -35.0),
        (Model::Guitar, 40, -20.0),
    ] {
        let render = |quality: Quality| {
            let mut instrument = bare(model);
            instrument.set_param_by_key("quality", quality.value());
            Rig::new(Box::new(instrument), 48_000.0, 256, 2).render(24_000, &[on(pitch, 0.9)])
        };
        let (standard, draft) = (render(Quality::Standard), render(Quality::Draft));
        let difference: Vec<f32> = draft.iter().zip(&standard).map(|(d, s)| d - s).collect();
        let error = 20.0 * f64::from(rms(&difference) / rms(&standard)).log10();
        assert!(
            error < ceiling,
            "{model:?} MIDI {pitch}: draft differs by {error:.1} dB"
        );
        assert!(
            error.is_finite(),
            "{model:?}: draft is not cheaper than standard"
        );
    }
}

// --- Piano -------------------------------------------------------------------------------

#[test]
fn a_piano_is_tuned_like_a_piano() {
    // Out from A4, each octave a little wide: the bass flat and the treble sharp.
    let rate = 48_000.0;
    let fundamental = |pitch: u8| {
        let mut piano = rig(Model::Piano, rate);
        let audio = piano.render(72_000, &[on(pitch, 0.7)]);
        peak_cents(&audio[12_000..], rate, hz(pitch), -500..=500)
    };
    assert!(
        fundamental(69).abs() < 0.6,
        "A4 is {} cents out",
        fundamental(69)
    );
    let bass = fundamental(24);
    let treble = fundamental(96);
    assert!(
        (-30.0..-6.0).contains(&bass),
        "C1 is {bass} cents from equal"
    );
    assert!(
        (6.0..30.0).contains(&treble),
        "C7 is {treble} cents from equal"
    );
    // Without stiffness every octave is pure and the piano is in equal temperament.
    let mut harmonic = bare(Model::Piano);
    harmonic.set_param_by_key("stiffness", 0.0);
    let mut harmonic = Rig::new(Box::new(harmonic), rate, 256, 2);
    for pitch in [24, 96] {
        harmonic.instrument.reset();
        let audio = harmonic.render(48_000, &[on(pitch, 0.7)]);
        let cents = peak_cents(&audio[12_000..], rate, hz(pitch), -300..=300);
        assert!(cents.abs() < 1.5, "MIDI {pitch} without stiffness: {cents}");
    }
}

#[test]
fn piano_octaves_lie_between_a_pure_two_to_one_and_a_pure_four_to_two() {
    let rate = 48_000.0;
    let steady = |pitch: u8| {
        let mut piano = rig(Model::Piano, rate);
        let audio = piano.render(96_000, &[on(pitch, 0.7)]);
        audio[14_400..].to_vec()
    };
    // Each octave has a width of its own, from the tenor to the top: shared out among the
    // keys under it, the octave on C4 comes out wider than both.
    for low in [48_u8, 60, 72, 84] {
        let (lower, upper) = (steady(low), steady(low + 12));
        let at = |audio: &[f32], at: f64| peak_cents(audio, rate, at, -600..=600);
        // How far the lower note's partial is above the upper note's that it should meet.
        let two_one = at(&lower, hz(low) * 2.0) - at(&upper, hz(low) * 2.0);
        let four_two = at(&lower, hz(low) * 4.0) - at(&upper, hz(low) * 4.0);
        // Each unison is left a cent or so out by its tuner, and what rings on is its strings
        // apart: a partial's peak may stand that far from where the octave was set.
        assert!(
            (-6.0..1.5).contains(&two_one) && (-1.5..6.0).contains(&four_two),
            "MIDI {low}: 2:1 {two_one:+.1} cents, 4:2 {four_two:+.1} cents"
        );
    }
}

#[test]
fn piano_bass_octaves_lie_between_a_pure_six_to_three_and_a_pure_eight_to_four() {
    // From C2 down an octave lies between its pure 6:3 and its pure 8:4, by a width of its own:
    // shared out among its twelve keys, the octave on C2 would be half as wide, and narrower
    // than a pure 6:3 by more than this allows.
    let rate = 48_000.0;
    let steady = |pitch: u8| {
        let mut piano = rig(Model::Piano, rate);
        let audio = piano.render(144_000, &[on(pitch, 0.7)]);
        audio[14_400..].to_vec()
    };
    for low in [21_u8, 24, 33, 36] {
        let (lower, upper) = (steady(low), steady(low + 12));
        let at = |audio: &[f32], at: f64| peak_cents(audio, rate, at, -400..=400);
        // How far the lower note's partial is above the upper note's that it should meet.
        let six_three = at(&lower, hz(low) * 6.0) - at(&upper, hz(low) * 6.0);
        let eight_four = at(&lower, hz(low) * 8.0) - at(&upper, hz(low) * 8.0);
        assert!(
            (-6.0..0.5).contains(&six_three) && (-0.5..6.0).contains(&eight_four),
            "MIDI {low}: 6:3 {six_three:+.1} cents, 8:4 {eight_four:+.1} cents"
        );
    }
}

#[test]
fn a_stiff_string_runs_sharp_of_its_harmonics() {
    // Middle C's seventh partial is a sixth of a semitone above seven times its first.
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("position", 0.1);
    let audio = piano.render(48_000, &[on(60, 0.9)]);
    let first = peak_cents(&audio, 48_000.0, hz(60), -300..=300);
    let seventh = peak_cents(&audio, 48_000.0, hz(60) * 7.0, -300..=900);
    let stretch = seventh - first;
    assert!(
        (10.0..24.0).contains(&stretch),
        "stretched {stretch:.1} cents"
    );
    // In the bass, where the strings are wound, far less than the plain strings' rule gives.
    piano.instrument.reset();
    let audio = piano.render(48_000, &[on(36, 0.9)]);
    let first = peak_cents(&audio, 48_000.0, hz(36), -300..=300);
    let seventh = peak_cents(&audio, 48_000.0, hz(36) * 7.0, -300..=900);
    assert!(
        (2.0..12.0).contains(&(seventh - first)),
        "C2: {:.1}",
        seventh - first
    );
}

#[test]
fn a_held_bass_note_keeps_losing_energy_after_the_initial_beats() {
    let mut piano = whole(Model::Piano);
    piano.set_param("sympathetic", 0.0);
    let audio = piano.render(12 * 48_000, &[on(37, 0.65)]);
    let drop = level_db(&audio[..48_000]) - level_db(&audio[10 * 48_000..]);
    assert!(drop > 12.0, "C#2 lost only {drop} dB over ten seconds");
}

#[test]
fn a_piano_note_falls_fast_and_then_slow_and_longest_in_the_bass() {
    let mut piano = rig(Model::Piano, 48_000.0);
    let middle = piano.render(8 * 48_000, &[on(60, 0.65)]);
    let at = |audio: &[f32], seconds: f64| {
        let start = (seconds * 48_000.0) as usize;
        level_db(&audio[start..start + 4_800])
    };
    // The bridge drains what the strings share first; what they do not share rings on.
    let prompt = (at(&middle, 0.1) - at(&middle, 0.6)) / 0.5;
    let after = (at(&middle, 4.0) - at(&middle, 7.0)) / 3.0;
    assert!(
        prompt > 2.5 * after,
        "prompt {prompt} dB/s, aftersound {after} dB/s"
    );
    // The recorded Steinway's middle C loses 31 dB a second over the same half second.
    assert!((20.0..40.0).contains(&prompt), "prompt sound {prompt} dB/s");
    assert!(after > 0.5, "the aftersound must still decay: {after} dB/s");
    let mut decays = Vec::new();
    for pitch in [36, 84, 100] {
        piano.instrument.reset();
        let audio = piano.render(3 * 48_000, &[on(pitch, 0.65)]);
        decays.push((at(&audio, 0.5) - at(&audio, 2.5)) / 2.0);
    }
    assert!(
        decays.windows(2).all(|pair| pair[0] < pair[1]),
        "decay rates by register: {decays:?}"
    );
}

#[test]
fn the_middle_of_a_piano_rings_on_after_its_first_second() {
    // Around one second and three, in tenths of a second averaged by power so that a beat's
    // own silence is not taken for the end of the note.
    let power = |audio: &[f32], hz: f64, from: usize| {
        (0..11)
            .map(|step| from + step * 2_400)
            .map(|start| windowed(&audio[start..start + 4_800], 48_000.0, hz).powi(2))
            .sum::<f64>()
    };
    let mut piano = whole(Model::Piano);
    let mut falls = Vec::new();
    for key in [60, 64, 67] {
        piano.instrument.reset();
        let audio = piano.render(160_000, &[on(key, 0.65)]);
        for n in 1..=10 {
            let hz = partial_hz(&audio[4_800..24_000], hz(key), f64::from(n));
            falls.push(10.0 * (power(&audio, hz, 33_600) / power(&audio, hz, 129_600)).log10());
        }
    }
    // With the strings moving in one plane alone the partials of C4, E4 and G4 lost 21 dB in
    // those two seconds.
    falls.sort_by(f64::total_cmp);
    let median = (falls[14] + falls[15]) / 2.0;
    assert!(median < 19.0, "C4, E4 and G4 lost {median:.1} dB");
}

#[test]
fn a_harder_blow_is_brighter_as_well_as_louder() {
    let mut piano = rig(Model::Piano, 48_000.0);
    let mut take = |velocity| {
        piano.instrument.reset();
        piano.render(24_000, &[on(60, velocity)])
    };
    let (soft, middle, loud) = (take(0.35), take(0.65), take(0.95));
    // The partials between two and three kilohertz, where a piano's brightness is heard.
    let brightness = |audio: &[f32]| {
        let window = &audio[480..9_600];
        let upper: f64 = (7..=12)
            .map(|n| partial(window, hz(60), f64::from(n)))
            .sum();
        20.0 * (upper / partial(window, hz(60), 1.0)).log10()
    };
    assert!(
        brightness(&loud) > brightness(&soft) + 8.0,
        "soft {} dB, loud {} dB",
        brightness(&soft),
        brightness(&loud)
    );
    // And the level follows the recorded grand's: its pianissimo lies 13 dB under its
    // mezzo-forte and its fortissimo 11 dB over.
    let quieter = level_db(&soft) - level_db(&middle);
    let louder = level_db(&loud) - level_db(&middle);
    assert!((-15.0..-9.0).contains(&quieter), "pp {quieter} dB");
    assert!((8.0..13.0).contains(&louder), "ff {louder} dB");
}

#[test]
fn felt_hardness_voices_the_whole_piano() {
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("hardness", 0.1);
    let soft = piano.render(9_600, &[on(60, 0.8)]);
    piano.instrument.reset();
    piano.set_param("hardness", 0.9);
    let hard = piano.render(9_600, &[on(60, 0.8)]);
    // One partial can sit on a notch of either blow's spectrum; the upper ones together do
    // not.
    let brightness = |audio: &[f32]| {
        let upper: f64 = (7..=12).map(|n| partial(audio, hz(60), f64::from(n))).sum();
        20.0 * (upper / partial(audio, hz(60), 1.0)).log10()
    };
    let (soft, hard) = (brightness(&soft), brightness(&hard));
    assert!(
        hard > soft + 5.0,
        "soft felt {soft} dB, hard felt {hard} dB"
    );
}

#[test]
fn dampers_stop_a_released_key_and_the_top_of_the_piano_has_none() {
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("sympathetic", 0.0);
    let damped = piano.render(48_000, &[on(72, 0.65), off(4_800, 72)]);
    piano.instrument.reset();
    let free = piano.render(48_000, &[on(96, 0.65), off(4_800, 96)]);
    let fall = |audio: &[f32]| level_db(&audio[..4_800]) - level_db(&audio[19_200..24_000]);
    assert!(
        fall(&damped) > 40.0,
        "C5 damper removed only {} dB",
        fall(&damped)
    );
    assert!(
        fall(&free) < 25.0,
        "C7 has no damper, yet fell {} dB",
        fall(&free)
    );
    assert_eq!(piano.instrument.active_voices(), 1);
}

#[test]
fn a_control_moved_under_a_fallen_damper_leaves_it_on_the_strings() {
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("sympathetic", 0.0);
    let struck = piano.render(7_200, &[on(60, 0.65), off(4_800, 60)]);
    // Turning the decay lays out the strings of a sounding note afresh.
    piano.set_param("decay", 9.0);
    let after = piano.render(14_400, &[]);
    let fell = level_db(&struck[..4_800]) - level_db(&after[9_600..]);
    assert!(fell > 50.0, "middle C fell only {fell:.1} dB");
}

#[test]
fn the_pedal_holds_released_keys_and_catches_one_already_fading() {
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("sympathetic", 0.0);
    piano.set_param("release", 0.05);
    // The pedal's own knock as it comes up rings in the case for a third of a second; this is
    // about the strings it lets go of.
    piano.set_param("pedal_noise", 0.0);
    piano.render(
        4_000,
        &[on(60, 0.8), controller(100, 64, 1.0), off(2_000, 60)],
    );
    assert_eq!(piano.instrument.active_voices(), 1);
    let held = piano.render(36_000, &[]);
    assert!(rms(&held[32_000..]) > 1.0e-4, "the pedal let the note go");
    let released = piano.render(9_600, &[controller(0, 64, 0.0)]);
    assert!(peak(&released[6_000..]) < 1.0e-4);
    assert_eq!(piano.instrument.active_voices(), 0);

    piano.instrument.reset();
    piano.set_param("release", 0.5);
    let events = [on(60, 0.65), off(4_800, 60)];
    let stopped = piano.render(48_000, &events);
    piano.instrument.reset();
    let caught = piano.render(48_000, &[events[0], events[1], controller(7_200, 64, 1.0)]);
    assert!(stopped[..7_200] == caught[..7_200]);
    let tail = 38_400..48_000;
    assert!(
        level_db(&caught[tail.clone()]) > level_db(&stopped[tail]) + 20.0,
        "the pedal did not lift the damper"
    );
}

#[test]
fn a_quick_pedal_change_catches_a_chord_before_the_felt_is_seated() {
    let tail = |gap: u32| {
        let mut piano = whole(Model::Piano);
        piano.set_param("pedal_noise", 0.0);
        piano.set_param("damper_noise", 0.0);
        piano.set_param("sympathetic", 0.0);
        let mut events = vec![controller(0, 64, 1.0)];
        let chord = [55, 60, 64];
        events.extend(chord.map(|key| on(key, 0.7)));
        events.extend(chord.map(|key| off(4_800, key)));
        if gap != 0 {
            events.push(controller(9_600, 64, 0.0));
            events.push(controller(9_600 + gap, 64, 1.0));
        }
        let audio = piano.render(36_000, &events);
        level_db(&audio[19_200..])
    };
    let held = tail(0);
    let caught = tail(960);
    let stopped = tail(4_800);
    assert!((0.4..2.5).contains(&(held - caught)), "{held} vs {caught}");
    assert!(caught - stopped > 12.0, "{caught} vs {stopped}");
}

#[test]
fn free_strings_answer_a_struck_one() {
    // The demonstration every piano teacher gives: take C3 without sounding it, strike the
    // C above and let it go. Its damper stops it, and what goes on ringing is C3's strings,
    // at the pitch of the note that woke them.
    let residue = |silent: bool, amount: f32| {
        let mut piano = whole(Model::Piano);
        piano.set_param("sympathetic", amount);
        let mut events = vec![on(60, 0.9), off(12_000, 60)];
        if silent {
            events.insert(0, on(48, 0.005));
        }
        let audio = piano.render(96_000, &events);
        let struck = partial(&audio[..12_000], hz(60), 1.0);
        let left = partial(&audio[48_000..72_000], hz(60), 1.0);
        (
            20.0 * (left / struck).max(1e-12).log10(),
            piano.instrument.active_voices(),
        )
    };
    let (answered, voices) = residue(true, 0.3);
    assert_eq!(voices, 0, "a key taken silently is not a note");
    assert!(
        (-45.0..-22.0).contains(&answered),
        "C3 answers middle C {answered} dB under it"
    );
    let (unheld, _) = residue(false, 0.3);
    assert!(
        unheld < answered - 40.0,
        "with C3's damper down, {unheld} dB"
    );
    let (without, _) = residue(true, 0.0);
    assert!(without < answered - 40.0, "with no resonance, {without} dB");
    // And the pedal lifts every damper at once: a staccato note under it is fuller a second
    // later than its own strings alone would leave it.
    let pedalled = |amount: f32| {
        let mut piano = whole(Model::Piano);
        piano.set_param("sympathetic", amount);
        let audio = piano.render(
            72_000,
            &[controller(0, 64, 1.0), on(60, 0.9), off(12_000, 60)],
        );
        level_db(&audio[48_000..])
    };
    let lift = pedalled(0.3) - pedalled(0.0);
    assert!(
        (1.0..6.0).contains(&lift),
        "the pedal's wash adds {lift} dB"
    );
}

#[test]
fn the_blow_knocks_the_soundboard_under_a_treble_note() {
    let mut piano = whole(Model::Piano);
    let audio = piano.render(48_000, &[on(96, 0.8)]);
    let mut lowpass: [_; 4] = std::array::from_fn(|_| {
        auris_dsp::Biquad::new(auris_dsp::BiquadCoefficients::lowpass(
            48_000.0,
            700.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ))
    });
    let low: Vec<_> = audio
        .iter()
        .map(|x| {
            lowpass
                .iter_mut()
                .fold(*x, |y, section| section.process_sample(y))
        })
        .collect();
    // C7's fundamental is 2093 Hz: everything under 700 Hz is the soundboard's knock.
    let knock = level_db(&low[..2_880]);
    assert!(
        knock > level_db(&audio[..2_880]) - 34.0,
        "knock {knock} dB under a note at {} dB",
        level_db(&audio[..2_880])
    );
    let later = level_db(&low[24_000..26_880]);
    assert!(
        knock > later + 25.0,
        "knock {knock} dB, half a second later {later} dB"
    );
}

#[test]
fn a_honky_tonk_beats_and_a_tuned_piano_does_not() {
    // The envelope of the fundamental: steady when the unison is in tune, beating when not.
    let wobble = |detune: f32| {
        let mut piano = rig(Model::Piano, 48_000.0);
        piano.set_param("detune", detune);
        let audio = piano.render(96_000, &[on(69, 0.7)]);
        let levels: Vec<f64> = (4..36)
            .map(|window| {
                let start = window * 2_400;
                goertzel(&audio[start..start + 2_400], 48_000.0, 440.0)
            })
            .collect();
        // Depth of the ripple left once the decay itself is taken out: each window against
        // the two a fifth of a second either side of it, which is half a beat of strings
        // nine cents apart.
        let mut ripple: f64 = 0.0;
        for nine in levels.windows(9) {
            let smooth = (nine[0] * nine[8]).sqrt();
            ripple = ripple.max((20.0 * (nine[4] / smooth).log10()).abs());
        }
        ripple
    };
    let (tuned, loose) = (wobble(0.26), wobble(9.0));
    assert!(tuned < 1.5, "a tuned unison ripples by {tuned} dB");
    assert!(loose > 4.0, "nine cents apart ripples only {loose} dB");
}

#[test]
fn the_partials_of_c5_do_not_fall_silent_one_after_another() {
    // Strings a fixed share of their pitch apart beat sooner at each partial than at the one
    // below it. The second partial of this note fell silent at 0.46 seconds, the third at
    // 0.34, the fourth at 0.25 and the fifth at 0.24: a curve sweeping down the spectrum.
    const HOP: usize = 480;
    const WINDOW: usize = 2_400;
    let mut piano = whole(Model::Piano);
    for velocity in [0.65, 0.95] {
        piano.instrument.reset();
        let audio = piano.render(60_000, &[on(72, velocity)]);
        for n in 1..=5 {
            let hz = partial_hz(&audio[4_800..24_000], hz(72), f64::from(n));
            let levels: Vec<f64> = (0..=(audio.len() - WINDOW) / HOP)
                .map(|step| windowed(&audio[step * HOP..step * HOP + WINDOW], 48_000.0, hz))
                .map(|level| 20.0 * level.log10())
                .collect();
            let loudest = |levels: &[f64]| levels.iter().copied().fold(f64::MIN, f64::max);
            // How far each moment of the first second lies under the loudest of the eighth of
            // a second on either side of it.
            for at in 12..=97 {
                let sides = loudest(&levels[at - 12..at]).min(loudest(&levels[at + 1..=at + 12]));
                let depth = sides - levels[at];
                assert!(
                    depth < 5.0,
                    "partial {n} at velocity {velocity} dips {depth:.1} dB at {:.2} s",
                    (at * HOP + WINDOW / 2) as f64 / 48_000.0
                );
            }
        }
    }
}

// --- Hammered dulcimer -------------------------------------------------------------------

#[test]
fn a_dulcimer_course_rings_until_it_is_damped() {
    let mut dulcimer = rig(Model::HammeredDulcimer, 48_000.0);
    let ringing = dulcimer.render(48_000, &[on(62, 0.8)]);
    assert!(level_db(&ringing[38_400..]) > level_db(&ringing[4_800..14_400]) - 30.0);
    dulcimer.instrument.reset();
    let damped = dulcimer.render(48_000, &[on(62, 0.8), off(9_600, 62)]);
    assert!(level_db(&damped[24_000..]) < level_db(&ringing[24_000..]) - 30.0);
}

// --- Guitars and bass --------------------------------------------------------------------

#[test]
fn a_plucked_fundamental_decays_in_the_time_the_decay_control_says() {
    for rate in [44_100.0, 96_000.0] {
        for pitch in [45, 57, 69, 81] {
            let mut guitar = rig(Model::Guitar, rate);
            guitar.set_param("decay", 2.0);
            guitar.set_param("damping", 0.2);
            let audio = guitar.render(rate as usize, &[on(pitch, 0.5)]);
            let span = (rate * 0.2) as usize;
            let window = |from: f64| {
                let start = (rate * from) as usize;
                let cents = peak_cents(&audio[start..start + span], rate, hz(pitch), -60..=60);
                goertzel(
                    &audio[start..start + span],
                    rate,
                    hz(pitch) * (cents / 1200.0).exp2(),
                )
            };
            let loss_db = 20.0 * (window(0.05) / window(0.55)).log10();
            // Sixty decibels in the decay time at G3, shortened by damping and by how many
            // times a second a higher note meets its terminations.
            let register = (hz(pitch) / hz(55)).powf(0.45);
            let expected = 60.0 * 0.5 * (1.0 + 3.0 * 0.2) / 2.0 * register;
            assert!(
                (loss_db - expected).abs() < 1.5,
                "{pitch} at {rate}: {loss_db} dB, expected {expected}"
            );
        }
    }
}

#[test]
fn nylon_loses_its_top_long_before_steel() {
    let top_left = |damping: f32| {
        let mut guitar = rig(Model::Guitar, 48_000.0);
        guitar.set_param("damping", damping);
        guitar.set_param("hardness", 1.0);
        guitar.set_param("position", 0.13);
        // Hold the fundamental's decay to the same time for both.
        guitar.set_param("decay", 6.0 * (1.0 + 3.0 * damping));
        let audio = guitar.render(48_000, &[on(55, 0.8)]);
        let band = |window: &[f32]| -> f64 {
            (16..=24)
                .map(|n| partial(window, hz(55), f64::from(n)))
                .sum()
        };
        20.0 * (band(&audio[2_400..12_000]) / band(&audio[24_000..33_600])).log10()
    };
    let (steel, nylon) = (top_left(0.0), top_left(0.4));
    assert!(
        steel < 12.0,
        "steel lost {steel} dB of its top in half a second"
    );
    assert!(nylon > steel + 8.0, "nylon {nylon} dB, steel {steel} dB");
}

#[test]
fn where_and_how_a_string_is_plucked_is_heard_without_moving_its_pitch() {
    let mut guitar = rig(Model::Guitar, 48_000.0);
    guitar.set_param("position", 0.2);
    guitar.set_param("hardness", 0.0);
    // The open top string, which is as long as the control's fraction measures, plucked
    // softly: a hard pluck snaps the first string off a thumb nearly as fast as off a pick.
    let soft = guitar.render(8_000, &[controller(0, 20, 0.2), on(64, 0.3)]);
    guitar.instrument.reset();
    guitar.set_param("hardness", 1.0);
    let hard = guitar.render(8_000, &[controller(0, 20, 0.2), on(64, 0.3)]);
    let at = |audio: &[f32], n: f64| partial(audio, hz(64), n);
    assert!(
        at(&hard, 9.0) > at(&soft, 9.0) * 4.0,
        "a pick should be brighter than a thumb"
    );
    // Plucked at a fifth of its length, a string has no fifth harmonic to speak of.
    assert!(at(&hard, 5.0) < at(&hard, 4.0) * 0.2);
    guitar.instrument.reset();
    let third = guitar.render(8_000, &[controller(0, 20, 1.0 / 3.0), on(64, 0.8)]);
    assert!(at(&third, 3.0) < at(&third, 2.0) * 0.2);
    for audio in [&soft, &hard, &third] {
        let cents = peak_cents(&audio[2_400..], 48_000.0, hz(64), -200..=200);
        assert!(cents.abs() < 6.0, "the pluck moved the note {cents} cents");
    }
}

#[test]
fn a_fast_string_is_let_go_sooner_and_sooner_still_when_it_is_plucked_hard() {
    // How far an open string's twelfth partial lies under its fundamental at the bridge, in
    // decibels, over the note's first tenth of a second.
    let top = |model: Model, key: u8, velocity: f32| {
        let mut guitar = rig(model, 48_000.0);
        if model == Model::Guitar {
            guitar.set_param("body", 0.0);
        } else {
            // The coil and the cable out of the way: it is the string that is asked about.
            guitar.set_param("tone", 12_000.0);
        }
        let audio = guitar.render(4_800, &[on(key, velocity)]);
        20.0 * (partial(&audio, hz(key), 12.0) / partial(&audio, hz(key), 1.0)).log10()
    };
    // The first string's wave runs four times as fast as the sixth's. A hard pluck opens it
    // by much more than it opens the sixth, whose corner moves only as the finger's does.
    let first = top(Model::Guitar, 64, 0.95) - top(Model::Guitar, 64, 0.35);
    let sixth = top(Model::Guitar, 40, 0.95) - top(Model::Guitar, 40, 0.35);
    assert!(first > 12.0, "the first string opened by {first} dB");
    assert!(sixth.abs() < 4.0, "the sixth string opened by {sixth} dB");
    // Played softly the two are let go nearly alike, a sixth string's twelfth partial being
    // two octaves under a first's.
    let soft = top(Model::Guitar, 64, 0.1) - top(Model::Guitar, 40, 0.1);
    assert!(
        soft < -12.0,
        "a soft first string kept {soft} dB more of its top"
    );
    // An electric guitar's first string is let go sooner than its sixth as well, by the same
    // amount however hard it is picked: its recordings are at one dynamic. A hard stroke
    // opens it only as far as a harder pick opens any string.
    let electric = top(Model::ElectricGuitar, 64, 0.95) - top(Model::ElectricGuitar, 64, 0.35);
    assert!(
        electric < 8.0 && electric < first * 0.5,
        "the electric's first string opened by {electric} dB, the guitar's by {first}"
    );
    // With one corner for both, the first string's twelfth partial, two octaves over the
    // sixth's, would lie some 17 dB further under its fundamental.
    let strings = top(Model::ElectricGuitar, 64, 0.8) - top(Model::ElectricGuitar, 40, 0.8);
    assert!(
        strings > -4.0,
        "an electric's first string kept {strings} dB of its top against its sixth"
    );
}

#[test]
fn a_bass_string_rings_for_long_and_a_stopped_one_for_less() {
    // Decibels a second a note's fundamental loses once the pluck has passed.
    let falls = |pitch: u8| {
        let audio = rig(Model::Bass, 48_000.0).render(120_000, &[on(pitch, 0.8)]);
        let at = |from: usize| 20.0 * partial(&audio[from..from + 24_000], hz(pitch), 1.0).log10();
        (at(14_400) - at(86_400)) / 1.5
    };
    // The recorded basses' open strings lose about 2 dB a second, the low ones as the high.
    for open in [28_u8, 33, 38, 43] {
        let fall = falls(open);
        assert!(
            (1.6..3.2).contains(&fall),
            "open {open}: {fall} dB a second"
        );
    }
    // An octave up the top string the same string sounds at half its length, under a finger.
    let (open, octave) = (falls(43), falls(55));
    assert!(
        octave > open * 1.6 && octave < open * 2.6,
        "open {open} dB a second, an octave up it {octave}"
    );
}

/// How far each key's first third of a second is from the keys around it, in decibels, on the
/// instrument `rig` sets up.
fn apart_from_neighbours(
    rig: impl Fn() -> Rig,
    keys: std::ops::RangeInclusive<u8>,
) -> Vec<(u8, f64)> {
    let levels: Vec<f64> = keys
        .clone()
        .map(|key| level_db(&rig().render(16_800, &[on(key, 0.8)])[960..]))
        .collect();
    keys.zip(0_usize..)
        .map(|(key, index)| {
            let mut near: Vec<f64> = (index.saturating_sub(3)..(index + 4).min(levels.len()))
                .filter(|other| *other != index)
                .map(|other| levels[other])
                .collect();
            near.sort_by(f64::total_cmp);
            let median = (near[(near.len() - 1) / 2] + near[near.len() / 2]) / 2.0;
            (key, levels[index] - median)
        })
        .collect()
}

#[test]
fn no_key_of_a_piano_is_louder_or_quieter_than_the_keys_around_it() {
    for (key, apart) in apart_from_neighbours(|| whole(Model::Piano), 28..=100) {
        assert!(
            apart.abs() < 3.0,
            "key {key} is {apart:+.1} dB from the keys around it"
        );
    }
}

#[test]
fn a_guitar_and_the_strings_are_evened_out_by_those_who_play_them() {
    // A box has resonances a soundboard has not, and a note on one would be twice as loud as
    // the next: the hand and the bow make up most of it.
    for (key, apart) in apart_from_neighbours(|| whole(Model::Guitar), 40..=84) {
        assert!(
            apart.abs() < 5.0,
            "Guitar: key {key} is {apart:+.1} dB from the keys around it"
        );
    }
    // One player to a note, whose bow it is that does the evening.
    let solo = || {
        let mut violin = whole(Model::Violin);
        violin.set_param("players", 1.0);
        violin
    };
    for (key, apart) in apart_from_neighbours(solo, 43..=96) {
        assert!(
            apart.abs() < 4.5,
            "Violin: key {key} is {apart:+.1} dB from the keys around it"
        );
    }
    // A section's first third of a second is also how its players' strings happened to fall in
    // with one another. Three of them at nearly one pitch, started a few hundredths of a second
    // apart, add up or cancel for as long as they take to drift apart, and the same key a
    // hundredth harder was measured five decibels and more the other way. No one key of a
    // section says how well it is evened, then; all of them together do.
    let section = apart_from_neighbours(|| whole(Model::Violin), 43..=96);
    let spread =
        (section.iter().map(|(_, apart)| apart * apart).sum::<f64>() / section.len() as f64).sqrt();
    assert!(
        spread < 3.0,
        "a section's keys are {spread:.1} dB from the keys around them"
    );
}

#[test]
fn middle_c_is_mostly_its_fundamental_and_more_so_the_softer_it_is_struck() {
    let second = |velocity: f32| {
        let audio = whole(Model::Piano).render(9_600, &[on(60, velocity)]);
        let early = &audio[960..5_760];
        partial(early, hz(60), 2.0) / partial(early, hz(60), 1.0)
    };
    // On the recorded grand the second partial is some sixteen decibels under the first at
    // pianissimo and seven at fortissimo; a hammer as hard as the published ones, thrown at
    // three strings as if they were one, had it louder than the fundamental at both.
    let (soft, hard) = (second(0.35), second(0.95));
    assert!(soft < 0.5, "pianissimo: {soft}");
    assert!(hard < 0.95, "fortissimo: {hard}");
    assert!(hard > soft * 1.4, "{soft} to {hard}");
}

#[test]
fn a_blow_knocks_the_case_and_the_knock_is_gone_in_a_third_of_a_second() {
    let audio = whole(Model::Piano).render(24_000, &[on(96, 0.8)]);
    // From 300 Hz to 1.3 kHz, where C7 has nothing of its own.
    let knock = |from: usize| {
        (300..1_300)
            .step_by(25)
            .map(|hz| goertzel(&audio[from..from + 1_920], 48_000.0, f64::from(hz)).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    let tone = partial(&audio[..1_920], hz(96), 1.0);
    // Under the top octaves' thin notes the knock is a good part of what is heard: on the
    // recorded grand, about half as loud as the note in these bands as it is struck.
    let share = knock(0) / tone;
    assert!((0.15..1.5).contains(&share), "knock {share} of the note");
    assert!(
        knock(16_800) < knock(0) * 0.1,
        "still knocking after a third of a second"
    );
    // Struck hard, the recorded grand's C2 and C7 are within a decibel of each other over
    // their first tenth of a second, the knock and all.
    let hard = |key: u8| level_db(&whole(Model::Piano).render(4_800, &[on(key, 0.95)]));
    let apart = hard(36) - hard(96);
    assert!(apart.abs() < 4.0, "C2 stands {apart:+.1} dB over C7");
}

#[test]
fn a_guitar_is_its_box_and_a_saddle_pickup_hears_only_the_bridge() {
    let take = |body: f32, pickup: f32| {
        let mut guitar = Physical::new(Model::Guitar);
        guitar.set_param_by_key("body", body);
        guitar.set_param_by_key("pickup", pickup);
        Rig::new(Box::new(guitar), 48_000.0, 256, 2).render(24_000, &[on(40, 0.8)])
    };
    let (acoustic, saddle) = (take(1.0, 0.0), take(1.0, 1.0));
    // The box cannot radiate E2's fundamental, 82 Hz, which is below its air resonance, while
    // the third partial, on a resonance of the top plate, comes through whole; the bridge
    // moves with both all the same.
    let through = |partial: f64| {
        let at = partial * hz(40);
        goertzel(&acoustic, 48_000.0, at) / goertzel(&saddle, 48_000.0, at)
    };
    assert!(
        through(1.0) < through(3.0) * 0.4,
        "{} against {}",
        through(1.0),
        through(3.0)
    );
    // And a note that sits on the air resonance is lifted by it: G#2 comes out of the box
    // far stronger, against what the saddle hears, than the E below it does.
    let (acoustic, saddle) = (
        Rig::new(
            {
                let mut guitar = Physical::new(Model::Guitar);
                guitar.set_param_by_key("pickup", 0.0);
                Box::new(guitar)
            },
            48_000.0,
            256,
            2,
        )
        .render(24_000, &[on(44, 0.8)]),
        Rig::new(
            {
                let mut guitar = Physical::new(Model::Guitar);
                guitar.set_param_by_key("pickup", 1.0);
                Box::new(guitar)
            },
            48_000.0,
            256,
            2,
        )
        .render(24_000, &[on(44, 0.8)]),
    );
    let on_the_air = goertzel(&acoustic, 48_000.0, hz(44)) / goertzel(&saddle, 48_000.0, hz(44));
    let below_it = {
        let (acoustic, saddle) = (take(1.0, 0.0), take(1.0, 1.0));
        goertzel(&acoustic, 48_000.0, hz(40)) / goertzel(&saddle, 48_000.0, hz(40))
    };
    assert!(
        on_the_air > below_it * 2.0,
        "{on_the_air} on the air mode, {below_it} below it"
    );
}

#[test]
fn a_plucked_string_follows_the_bend_and_comes_back_to_pitch_as_it_calms() {
    let mut guitar = rig(Model::Guitar, 48_000.0);
    guitar.render(12_000, &[on(57, 0.8)]);
    let bent = guitar.render(
        24_000,
        &[NoteEvent::PitchBend {
            frame: 0,
            semitones: 12.0,
        }],
    );
    assert!(peak(&bent) < 2.0);
    assert!(
        goertzel(&bent[2_400..], 48_000.0, 440.0) > goertzel(&bent[2_400..], 48_000.0, 220.0) * 5.0
    );
    // A hard pluck on an electric's low string starts sharp and settles.
    let mut electric = rig(Model::ElectricGuitar, 48_000.0);
    let audio = electric.render(96_000, &[on(40, 1.0)]);
    let early = peak_cents(&audio[480..7_200], 48_000.0, hz(40), -300..=300);
    let late = peak_cents(&audio[72_000..], 48_000.0, hz(40), -300..=300);
    assert!(early > late + 2.0, "{early} cents then {late}");
    assert!(late.abs() < 3.0, "settled {late} cents out");
}

#[test]
fn electric_accents_share_the_first_pick_and_spread_tracks_the_string() {
    let take = |threshold, gap, spread| {
        let mut guitar = rig(Model::ElectricGuitar, 48_000.0);
        guitar.set_param("palm_mute", 0.65);
        guitar.set_param("palm_velocity", threshold);
        guitar.set_param("string_spread", spread);
        guitar.render(24000, &[on(40, 0.6), NoteEvent::note_on(gap, 47, 0.95)])
    };
    assert_eq!(take(0.8, 672, 0.0), take(1.0, 672, 0.0));
    let accent = take(0.8, 4800, 0.0);
    assert!(rms(&accent[18000..]) > 2.0 * rms(&take(1.0, 4800, 0.0)[18000..]));
    let pitch = |spread| {
        peak_cents(
            &take(0.8, 4800, spread)[9600..],
            48_000.0,
            hz(47),
            -100..=100,
        )
    };
    assert!((pitch(3.0) - pitch(0.0) - 1.65).abs() < 0.4);
}

#[test]
fn electric_repicks_clear_the_old_string_and_ignore_its_late_release() {
    let take = |key, release| {
        let mut guitar = rig(Model::ElectricGuitar, 48_000.0);
        guitar.set_param("finger_noise", 0.0);
        guitar.render(
            24000,
            &[
                on(40, 0.9),
                NoteEvent::note_on(6000, key, 0.8),
                off(release, 40),
                off(18000, key),
            ],
        )
    };
    for key in [40, 43] {
        let early = take(key, 6200);
        let late = take(key, 12000);
        assert_eq!(&early[7000..17000], &late[7000..17000]);
        assert!(rms(&early[14000..17000]) > 0.001);
        assert!(rms(&early[23000..]) < rms(&early[14000..17000]) * 0.1);
    }
}

#[test]
fn electric_di_coils_average_string_velocity_and_the_palm_shortens_sustain() {
    let take = |spacing, palm| {
        let mut guitar = rig(Model::ElectricGuitar, 48_000.0);
        guitar.set_param("pickup_position", 0.07);
        guitar.set_param("hardness", 0.8);
        guitar.set_param("coil_spacing", spacing);
        guitar.set_param("palm_mute", palm);
        guitar.render(24_000, &[on(40, 0.85)])
    };
    let single = take(0.0, 0.0);
    let pair = take(24.0, 0.0);
    // On the open string, 24 mm spacing halves the 18th partial.
    for (n, expected) in [(1.0, 1.0), (18.0, 0.5)] {
        let at = |audio: &[f32]| partial(&audio[960..4800], hz(40), n);
        let ratio = at(&pair) / at(&single);
        assert!((ratio - expected).abs() < 0.06, "partial {n}: {ratio}");
    }
    let muted = take(24.0, 0.72);
    let tail = |audio: &[f32]| level_db(&audio[18000..]) - level_db(&audio[..2400]);
    assert!(
        tail(&muted) < tail(&pair) - 10.0,
        "{} vs {}",
        tail(&muted),
        tail(&pair)
    );
}

#[test]
fn a_pickup_hears_a_comb_that_moves_with_it_and_not_with_the_pick() {
    let mut guitar = rig(Model::ElectricGuitar, 48_000.0);
    guitar.set_param("position", 0.14);
    guitar.set_param("pickup_position", 0.04);
    let bridge = guitar.render(24_000, &[on(64, 0.8)]);
    guitar.instrument.reset();
    guitar.set_param("pickup_position", 0.25);
    let neck = guitar.render(24_000, &[on(64, 0.8)]);
    // A quarter of the way up, a magnet sits on the fourth harmonic's node.
    let at = |audio: &[f32], n: f64| partial(&audio[2_400..], hz(64), n);
    assert!(at(&neck, 4.0) < at(&neck, 3.0) * 0.1);
    assert!(at(&bridge, 4.0) > at(&bridge, 3.0) * 0.4);
    for audio in [&bridge, &neck] {
        let cents = peak_cents(&audio[4_800..], 48_000.0, hz(64), -80..=80);
        assert!(
            cents.abs() <= 4.0,
            "pickup moved the fundamental by {cents} cents"
        );
    }
    assert!(guitar.instrument.param_by_key("body").is_none());
}

#[test]
fn an_upright_is_a_body_and_an_electric_bass_a_magnet() {
    let take = |body: f32| {
        let mut bass = Physical::new(Model::Bass);
        bass.set_param_by_key("body", body);
        Rig::new(Box::new(bass), 48_000.0, 256, 2).render_stereo(24_000, &[on(33, 0.8)])
    };
    let (electric, _) = take(0.0);
    let (upright_left, upright_right) = take(1.0);
    assert!(rms(&electric) > 1.0e-3 && rms(&upright_left) > 1.0e-3);
    // The body's resonances lean; a pickup's signal is one wire.
    let side: Vec<f32> = upright_left
        .iter()
        .zip(&upright_right)
        .map(|(l, r)| l - r)
        .collect();
    assert!(rms(&side) > rms(&upright_left) * 0.02);
    assert!(electric != upright_left);
}

// --- Bowed strings -----------------------------------------------------------------------

#[test]
fn a_bowed_string_moves_as_helmholtz_said_for_as_long_as_it_is_bowed() {
    for rate in [44_100.0, 96_000.0] {
        for velocity in [0.3, 0.85] {
            let mut violin = rig(Model::Violin, rate);
            let audio = violin.render((rate * 8.0) as usize, &[on(62, velocity)]);
            let seconds = |from: f64, to: f64| &audio[(rate * from) as usize..(rate * to) as usize];
            let late = seconds(6.0, 7.0);
            assert!(audio.iter().all(|sample| sample.is_finite()));
            // Two seconds at a time, since the bow's speed sways through a stroke and one second's
            // level moves by about a decibel with it, as a player's does.
            let drift = level_db(seconds(5.0, 7.0)) - level_db(seconds(1.0, 3.0));
            assert!(drift.abs() < 1.5, "level drifted {drift} dB at {rate}");
            let cents = peak_cents(late, rate, hz(62), -200..=200);
            assert!(
                cents.abs() < 8.0,
                "pitch {cents} cents at {rate}, velocity {velocity}"
            );
            // A sawtooth at the bridge: every harmonic, falling about as one over its number. Read
            // a quarter of a second at a time and the powers added, since a bow turning over in
            // the middle of a window turns the sawtooth over too, and a whole second's reading
            // then cancels the half before against the half after.
            let at = |n: f64| {
                let f = hz(62) * n * (cents / 1200.0).exp2();
                late.chunks((rate / 4.0) as usize)
                    .map(|quarter| goertzel(quarter, rate, f).powi(2))
                    .sum::<f64>()
                    .sqrt()
            };
            for (n, range) in [(2.0, 0.25..0.9), (3.0, 0.12..0.7), (4.0, 0.06..0.55)] {
                let ratio = at(n) / at(1.0);
                assert!(
                    range.contains(&ratio),
                    "harmonic {n} is {ratio} of the first"
                );
            }
        }
    }
}

/// The middle of `values`: what a contrast is across several notes, where any one of them
/// may land its bow on a node or its partials in a gap of the body.
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
}

#[test]
fn where_and_how_hard_a_string_is_bowed_is_heard() {
    let take = |pitch: u8, key: &str, value: f32| {
        let mut violin = rig(Model::Violin, 48_000.0);
        violin.set_param(key, value);
        violin.render(96_000, &[on(pitch, 0.7)])[36_000..].to_vec()
    };
    // The open G string, so that the bow is where the control says along the sounding length.
    let at = |audio: &[f32], n: f64| goertzel(audio, 48_000.0, hz(55) * n);
    // A bow a fifth of the way along sits on the fifth harmonic's node and leaves most of it
    // out — not all, since no arm holds a bow still on a node; nearer the bridge it is there,
    // and the same bow stroke moves the bridge further.
    let (near, far) = (take(55, "position", 0.07), take(55, "position", 0.2));
    assert!(
        at(&far, 5.0) < at(&far, 4.0) * 0.6,
        "a fifth of the way along: {} against {}",
        at(&far, 5.0),
        at(&far, 4.0)
    );
    assert!(at(&near, 5.0) > at(&near, 4.0) * 0.5);
    // The rest is heard across a handful of notes rather than on one: a single note's contrast
    // swings by several decibels with where the bow happens to have wandered, and did so by
    // which note it was before the bow wandered at all.
    let pitches = [50_u8, 55, 60, 62, 67];
    let louder = median(
        pitches
            .iter()
            .map(|&pitch| {
                level_db(&take(pitch, "position", 0.07)) - level_db(&take(pitch, "position", 0.2))
            })
            .collect(),
    );
    assert!(louder > 2.0, "nearer the bridge by {louder} dB");
    // Pressing harder sharpens the corner the bridge has rounded: the top of the spectrum
    // comes up and the bottom stays where it was. A harmonic is read as the power a third of a
    // semitone either side of it: the thirtieth of a note a few cents from its key is several
    // hertz from where a single bin would look, and a reading there swings by ten decibels
    // with where the player's ear happened to settle. Each reading is taken over stretches
    // short enough to be as wide as the step to the next one, two cents: over the whole note
    // a reading is a hertz wide, a harmonic that high lies between two of them more often
    // than on one, and half a cent's difference in where the ear settled was worth five
    // decibels of this.
    let pitches = [50_u8, 55, 60, 62, 67, 69, 74];
    let (brighter, level): (Vec<f64>, Vec<f64>) = pitches
        .iter()
        .map(|&pitch| {
            let at = |audio: &[f32], n: f64| {
                let centre = hz(pitch) * n;
                let two_cents = centre * (2.0 / 1200.0) * std::f64::consts::LN_2;
                let stretch = ((48_000.0 / two_cents) as usize).clamp(256, audio.len());
                (-15..=15)
                    .map(|cents| {
                        let f = centre * (f64::from(cents) * 2.0 / 1200.0).exp2();
                        audio
                            .chunks_exact(stretch)
                            .map(|chunk| goertzel(chunk, 48_000.0, f).powi(2))
                            .sum::<f64>()
                    })
                    .sum::<f64>()
                    / (audio.len() / stretch) as f64
            };
            let top = |audio: &[f32]| {
                let upper: f64 = (14..=34).map(|n| at(audio, f64::from(n))).sum();
                10.0 * (upper / at(audio, 1.0)).log10()
            };
            let light = take(pitch, "bow_pressure", 0.1);
            let heavy = take(pitch, "bow_pressure", 0.9);
            (
                top(&heavy) - top(&light),
                level_db(&heavy) - level_db(&light),
            )
        })
        .unzip();
    let (brighter, level) = (median(brighter), median(level));
    assert!(brighter > 6.0, "heavier by {brighter} dB at the top");
    assert!(level.abs() < 2.0, "heavier by {level} dB in all");
}

#[test]
fn expression_and_the_bend_wheel_reach_a_sounding_string() {
    let mut violin = rig(Model::Violin, 48_000.0);
    violin.render(24_000, &[on(69, 0.8)]);
    let bent = violin.render(
        24_000,
        &[NoteEvent::PitchBend {
            frame: 0,
            semitones: 12.0,
        }],
    );
    assert!(
        goertzel(&bent[12_000..], 48_000.0, 880.0)
            > goertzel(&bent[12_000..], 48_000.0, 440.0) * 5.0
    );
    let before = rms(&bent[12_000..]);
    let quiet = violin.render(24_000, &[controller(0, 11, 0.0)]);
    assert!(
        rms(&quiet[18_000..]) < before * 0.01,
        "the bow did not stop"
    );
}

#[test]
fn a_bow_that_does_not_move_makes_no_sound() {
    let mut violin = rig(Model::Violin, 48_000.0);
    let still = violin.render(24_000, &[controller(0, 11, 0.0), on(69, 0.8)]);
    assert!(peak(&still) < 1.0e-4, "{}", peak(&still));
    let moving = violin.render(24_000, &[controller(0, 11, 1.0)]);
    assert!(rms(&moving[12_000..]) > 1.0e-3);
}

#[test]
fn a_slur_keeps_the_string_and_falls_back_to_the_key_still_held() {
    let mut violin = rig(Model::Violin, 48_000.0);
    violin.set_param("legato", 1.0);
    violin.render(24_000, &[on(69, 0.8)]);
    let upper = violin.render(16_000, &[on(76, 0.8)]);
    assert_eq!(violin.instrument.active_voices(), 1);
    assert!(
        goertzel(&upper[8_000..], 48_000.0, hz(76))
            > goertzel(&upper[8_000..], 48_000.0, 440.0) * 3.0
    );
    // No new attack: the string never fell silent between the two notes.
    let quietest = upper.chunks(480).map(rms).fold(f32::INFINITY, f32::min);
    assert!(
        quietest > rms(&upper[8_000..]) * 0.3,
        "the slur broke: {quietest}"
    );
    let returned = violin.render(16_000, &[off(0, 76)]);
    assert!(
        goertzel(&returned[8_000..], 48_000.0, 440.0)
            > goertzel(&returned[8_000..], 48_000.0, hz(76)) * 3.0
    );
    let held = violin.render(8_000, &[off(0, 76)]);
    assert!(rms(&held) > 1.0e-3, "a stale off released the held key");
    violin.render(24_000, &[off(0, 69)]);
    assert_eq!(violin.instrument.active_voices(), 0);
    // Out of legato, two keys are two strings.
    violin.set_param("legato", 0.0);
    violin.render(8_000, &[on(69, 0.8), on(72, 0.8)]);
    assert_eq!(violin.instrument.active_voices(), 2);
}

#[test]
fn a_section_is_several_players_and_not_one_string_copied() {
    let ripple = |players: f32| {
        let mut strings = bare(Model::Violin);
        strings.set_param_by_key("players", players);
        let audio = Rig::new(Box::new(strings), 48_000.0, 256, 2).render(144_000, &[on(62, 0.7)]);
        let levels: Vec<f64> = audio[48_000..]
            .chunks(2_400)
            .map(|chunk| goertzel(chunk, 48_000.0, hz(62)))
            .collect();
        let (low, high) = levels
            .iter()
            .fold((f64::INFINITY, 0.0_f64), |(low, high), level| {
                (low.min(*level), high.max(*level))
            });
        20.0 * (high / low).log10()
    };
    let (solo, section) = (ripple(1.0), ripple(4.0));
    assert!(solo < 2.0, "one steady bow ripples {solo} dB");
    assert!(section > 3.0, "four players beat by only {section} dB");
}

#[test]
fn vibrato_waits_for_the_note_to_settle_and_the_wheel_deepens_it() {
    let swing = |vibrato: f32, wheel: f32| {
        let mut violin = bare(Model::Violin);
        violin.set_param_by_key("vibrato", vibrato);
        let mut rig = Rig::new(Box::new(violin), 48_000.0, 256, 2);
        let audio = rig.render(96_000, &[controller(0, 1, wheel), on(69, 0.7)]);
        let pitch = |from: usize| {
            peak_cents(
                &audio[from..from + 2_400],
                48_000.0,
                440.0 * 3.0,
                -900..=900,
            )
        };
        let early: Vec<f64> = (2..6).map(|n| pitch(n * 1_200)).collect();
        let late: Vec<f64> = (0..16).map(|n| pitch(48_000 + n * 1_200)).collect();
        let spread = |values: &[f64]| {
            values.iter().fold(f64::NEG_INFINITY, |a, b| a.max(*b))
                - values.iter().fold(f64::INFINITY, |a, b| a.min(*b))
        };
        (spread(&early), spread(&late))
    };
    let (attack, settled) = swing(0.5, 0.0);
    let (bare_attack, none) = swing(0.0, 0.0);
    // The bow pulls a note a little flat as it catches and the finger brings it back, with
    // or without vibrato; what must not be there yet is the vibrato.
    assert!(
        attack < bare_attack + 6.0,
        "vibrato on the attack: {attack} cents against {bare_attack}"
    );
    assert!(settled > 20.0, "no vibrato once settled: {settled} cents");
    let (_, wheel) = swing(0.0, 1.0);
    assert!(wheel > 50.0, "the wheel opened only {wheel} cents");
    assert!(none < 6.0, "a steady hand wandered {none} cents");
}

// --- Bars and bells ----------------------------------------------------------------------

/// The strongest partial of `audio` between `low` and `high` times `fundamental`.
fn strongest_ratio(audio: &[f32], fundamental: f64, low: f64, high: f64) -> f64 {
    let steps = ((high - low) * 200.0) as i32;
    (0..=steps)
        .map(|step| low + f64::from(step) / 200.0)
        .max_by(|a, b| {
            goertzel(audio, 48_000.0, fundamental * a).total_cmp(&goertzel(
                audio,
                48_000.0,
                fundamental * b,
            ))
        })
        .unwrap()
}

#[test]
fn each_bar_is_tuned_the_way_its_maker_tunes_it() {
    for (bar, overtone) in [(0.0, 4.0), (1.0, 4.0), (2.0, 3.0), (3.0, 2.756)] {
        let mut mallet = rig(Model::Mallet, 48_000.0);
        mallet.set_param("bar", bar);
        mallet.set_param("hardness", 1.0);
        mallet.set_param("position", 0.3);
        let audio = mallet.render(12_000, &[on(60, 1.0)]);
        let found = strongest_ratio(&audio, hz(60), 1.6, 4.6);
        assert!(
            (found - overtone).abs() < 0.03,
            "bar {bar}: first overtone at {found}x"
        );
    }
}

#[test]
fn a_marimba_bar_decays_as_measured_and_aluminium_rings_far_longer() {
    let rate = |bar: f32, pitch: u8| {
        // With its tubes as built: a tube takes the bar's sound out of it faster.
        let mut mallet = rig(Model::Mallet, 48_000.0);
        mallet.set_param("bar", bar);
        mallet.set_param("body", 0.7);
        let audio = mallet.render(48_000, &[on(pitch, 0.8)]);
        let at = |from: usize| goertzel(&audio[from..from + 4_800], 48_000.0, hz(pitch));
        20.0 * (at(2_400) / at(21_600)).log10() / 0.4
    };
    // Twenty-five decibels a second at C3 and fifty-five at B4, on the Iowa marimba.
    let (low, high) = (rate(0.0, 48), rate(0.0, 71));
    assert!((21.0..30.0).contains(&low), "C3 falls {low} dB/s");
    assert!((48.0..64.0).contains(&high), "B4 falls {high} dB/s");
    assert!(rate(1.0, 60) < rate(0.0, 60) / 3.0);
    assert!(rate(2.0, 60) > rate(0.0, 60) * 1.5);
}

#[test]
fn the_marimba_bass_attack_rings_high_then_gives_way_to_the_fundamental() {
    // Iowa yarn ff, first 60 ms: near 10x is strongest at C3, while
    // even the first overtone at C5 is about 37 dB below the note.
    let play = |key| whole(Model::Mallet).render(9_600, &[on(key, 1.0)]);
    let relative = |samples: &[f32], key, ratio| {
        let fundamental = hz(key);
        goertzel(samples, 48_000.0, fundamental * ratio) / goertzel(samples, 48_000.0, fundamental)
    };
    let low = play(48);
    let high = play(72);
    assert!(relative(&low[..2_880], 48, 9.9) > 0.65);
    assert!(relative(&low[2_880..], 48, 9.9) < 0.2);
    assert!(relative(&high[..2_880], 72, 4.0) < 0.035);
}

#[test]
fn soft_yarn_and_metal_bars_keep_distinct_attack_spectra() {
    let level = |bar, hardness, body, key, velocity, ratio| {
        let mut instrument = whole(Model::Mallet);
        instrument.set_param("bar", bar);
        instrument.set_param("hardness", hardness);
        instrument.set_param("body", body);
        let audio = instrument.render(2_880, &[on(key, velocity)]);
        let f = hz(key);
        goertzel(&audio, 48_000.0, f * ratio) / goertzel(&audio, 48_000.0, f)
    };
    // Relative to the fundamental, so reducing the volume alone cannot pass.
    assert!(level(0.0, 0.35, 0.7, 60, 0.35, 4.0) < 0.04);
    assert!(level(1.0, 0.35, 0.7, 60, 1.0, 10.0) > 0.5);
    assert!(level(3.0, 0.8, 0.7, 72, 1.0, 7.2) > 0.5);
    assert!(level(4.0, 0.5, 0.6, 60, 0.8, 6.067) > 0.2);
    assert!(level(4.0, 0.85, 0.2, 84, 0.8, 6.267) < 0.06);
}

#[test]
fn a_xylophones_low_register_keeps_ringing_after_the_knock() {
    let mut instrument = whole(Model::Mallet);
    instrument.set_param("bar", 2.0);
    instrument.set_param("hardness", 0.7);
    let audio = instrument.render(21_600, &[on(72, 1.0)]);
    let loss = 20.0 * (rms(&audio[2_400..4_800]) / rms(&audio[19_200..])).log10();
    assert!((16.0..28.0).contains(&loss), "C5 lost {loss} dB");
}

#[test]
fn the_tube_builds_up_after_the_bar_is_struck() {
    let play = |body| {
        let mut mallet = rig(Model::Mallet, 48_000.0);
        mallet.set_param("body", body);
        mallet.render(2_400, &[on(60, 0.8)])
    };
    let dry = play(0.0);
    let wet = play(0.7);
    assert!(rms(&wet[..96]) < 1.4 * rms(&dry[..96]));
    assert!(rms(&wet[1_200..]) > 2.0 * rms(&dry[1_200..]));
}

#[test]
fn a_harder_mallet_is_brighter_and_the_middle_of_a_bar_is_purest() {
    let overtone = |hardness: f32, velocity: f32, position: f32| {
        let mut mallet = rig(Model::Mallet, 48_000.0);
        mallet.set_param("hardness", hardness);
        mallet.set_param("position", position);
        let audio = mallet.render(4_800, &[on(48, velocity)]);
        20.0 * (goertzel(&audio, 48_000.0, hz(48) * 4.0) / goertzel(&audio, 48_000.0, hz(48)))
            .log10()
    };
    assert!(overtone(0.9, 0.8, 0.3) > overtone(0.1, 0.8, 0.3) + 10.0);
    assert!(overtone(0.4, 1.0, 0.3) > overtone(0.4, 0.2, 0.3) + 1.5);
    // The first overtone has a node in the middle of the bar.
    assert!(overtone(0.9, 0.8, 0.5) < overtone(0.9, 0.8, 0.3) - 20.0);
}

#[test]
fn a_vibraphones_discs_open_and_shut_its_tubes_and_its_pedal_lets_it_ring() {
    let mut vibes = bare(Model::Mallet);
    vibes.set_param_by_key("bar", 1.0);
    vibes.set_param_by_key("body", 1.0);
    vibes.set_param_by_key("tremolo", 1.0);
    vibes.set_param_by_key("tremolo_rate", 5.0);
    let mut rig = Rig::new(Box::new(vibes), 48_000.0, 256, 2);
    let audio = rig.render(48_000, &[on(60, 0.8)]);
    // Five swells a second: the level a tenth of a second apart is far from steady.
    let levels: Vec<f64> = audio[4_800..].chunks(960).map(level_db).collect();
    let swing = levels
        .windows(6)
        .map(|w| (w[5] - w[0]).abs())
        .fold(0.0_f64, f64::max);
    assert!(swing > 3.0, "the tremolo swings {swing} dB");
    rig.instrument.reset();
    rig.set_param("tremolo", 0.0);
    rig.set_param("release", 0.05);
    let damped = rig.render(24_000, &[on(60, 0.8), off(2_400, 60)]);
    rig.instrument.reset();
    let pedalled = rig.render(
        24_000,
        &[controller(0, 64, 1.0), on(60, 0.8), off(2_400, 60)],
    );
    assert!(level_db(&pedalled[12_000..]) > level_db(&damped[12_000..]) + 30.0);
    let lifted = rig.render(24_000, &[controller(0, 64, 0.0)]);
    assert!(level_db(&lifted[12_000..]) < level_db(&pedalled[12_000..]) - 30.0);
}

#[test]
fn a_cast_bell_hums_an_octave_under_its_note_and_a_chime_has_no_partial_on_it() {
    let share = |bell: f32, ratio: f64| {
        let mut rig = rig(Model::Bell, 48_000.0);
        rig.set_param("bell", bell);
        rig.set_param("warble", 0.0);
        let audio = rig.render(24_000, &[on(67, 0.8)]);
        let near = peak_cents(&audio, 48_000.0, hz(67) * ratio, -200..=200);
        goertzel(&audio, 48_000.0, hz(67) * ratio * (near / 1200.0).exp2()) / f64::from(rms(&audio))
    };
    // Hum, prime, the minor third and the octave above.
    for ratio in [0.5, 1.0, 1.2, 2.0] {
        assert!(share(0.0, ratio) > 0.2, "a cast bell lacks {ratio}x");
    }
    assert!(share(1.0, 1.0) < 0.02, "a chime has a partial on its note");
    // At G4 the measured bending modes lie below the ideal rod series.
    for ratio in [2.007, 2.949, 4.035] {
        assert!(share(1.0, ratio) > 0.2, "a chime lacks {ratio}x");
    }
}

#[test]
fn handbell_rim_yields_to_the_fundamental_as_the_bell_rings() {
    let mut bell = rig(Model::Bell, 48_000.0);
    bell.set_param("bell", 2.0);
    bell.set_param("decay", 4.0);
    bell.set_param("warble", 0.0);
    let audio = bell.render(115_200, &[on(84, 0.8)]);
    let rim_share = |start: usize| {
        let band = |ratio| windowed(&audio[start..start + 19_200], 48_000.0, hz(84) * ratio);
        band(3.2) / band(1.0)
    };
    let attack = rim_share(0);
    let tail = rim_share(96_000);
    assert!(attack > 2.0 && tail < 1.0, "attack {attack}, tail {tail}");
}

#[test]
fn tubular_bell_loses_the_high_bending_modes_before_the_pitch_cue() {
    let mut bell = rig(Model::Bell, 48_000.0);
    bell.set_param("bell", 1.0);
    bell.set_param("warble", 0.0);
    let audio = bell.render(96_000, &[on(60, 0.8)]);
    let band =
        |start: usize, ratio| windowed(&audio[start..start + 19_200], 48_000.0, hz(60) * ratio);
    let loss = |ratio| 20.0 * (band(0, ratio) / band(76_800, ratio)).log10();
    let pitch = loss(2.966);
    let bright = loss(8.287);
    assert!(band(0, 8.287) > 0.2 * band(0, 2.966));
    assert!((2.0..9.0).contains(&pitch), "pitch cue lost {pitch} dB");
    assert!((30.0..45.0).contains(&bright), "high mode lost {bright} dB");
}

#[test]
fn a_struck_bowl_keeps_the_fundamental_after_the_bright_attack() {
    let mut bowl = rig(Model::Bell, 48_000.0);
    bowl.set_param("bell", 3.0);
    bowl.set_param("hardness", 0.3);
    bowl.set_param("decay", 14.0);
    bowl.set_param("warble", 0.0);
    let audio = bowl.render(408_000, &[on(72, 0.8)]);
    let band =
        |start: usize, ratio| windowed(&audio[start..start + 24_000], 48_000.0, hz(72) * ratio);
    // The C5 recording has a strong first overtone at impact. After
    // eight seconds the fundamental has lost about 9 dB, the overtone 22.
    let loss = |ratio| 20.0 * (band(0, ratio) / band(384_000, ratio)).log10();
    let fundamental = loss(1.0);
    let overtone = loss(2.685);
    assert!(band(0, 2.685) > band(0, 1.0));
    assert!((7.0..13.0).contains(&fundamental), "lost {fundamental} dB");
    assert!((17.0..26.0).contains(&overtone), "lost {overtone} dB");
}

#[test]
fn the_small_bowls_fundamental_beats_slowly_even_high_on_the_keyboard() {
    let mut bowl = rig(Model::Bell, 48_000.0);
    bowl.set_param("bell", 3.0);
    bowl.set_param("decay", 14.0);
    let audio = bowl.render(192_000, &[on(83, 0.8)]);
    // Two peaks about 1.3 Hz apart, as on the 8 cm bowl.
    let peak = |offset| windowed(&audio, 48_000.0, hz(83) + offset);
    let centre = peak(0.0);
    assert!(peak(-0.65) > 4.0 * centre);
    assert!(peak(0.65) > 4.0 * centre);
    assert!(peak(0.65) > 0.4 * peak(-0.65));
}

#[test]
fn a_firm_cast_bell_strike_lights_up_the_rim_then_leaves_the_prime() {
    let rim_share = |velocity, start: usize| {
        let mut bell = rig(Model::Bell, 48_000.0);
        bell.set_param("warble", 0.0);
        let audio = bell.render(start + 4800, &[on(60, velocity)]);
        let band = |ratio| windowed(&audio[start..], 48_000.0, hz(60) * ratio);
        band(4.163) / band(1.0)
    };
    let firm = rim_share(1.0, 480);
    let soft = rim_share(0.35, 480);
    let late = rim_share(1.0, 105_600);
    assert!(firm > 0.2, "weak upper rim mode: {firm}");
    assert!(firm > 1.3 * soft, "firm {firm}, soft {soft}");
    assert!(late < firm * 0.2, "early {firm}, late {late}");
}

#[test]
fn a_cast_bell_keeps_its_hum_and_upper_rim_after_the_attack() {
    // At Lyminge the fifth's 1.33 kHz rim mode is still distinct after
    // 1.6 seconds, and the hum loses only about 7 dB in 3.5 seconds.
    // Disable beating to measure the decay envelope independently.
    let mut bell = rig(Model::Bell, 48_000.0);
    bell.set_param("warble", 0.0);
    let audio = bell.render(192_000, &[on(69, 0.8)]);
    let loss = |ratio, start: usize| {
        let level = |i: usize| windowed(&audio[i..i + 19_200], 48_000.0, hz(69) * ratio);
        20.0 * (level(0) / level(start)).log10()
    };
    let hum = loss(0.5, 168_000);
    let rim = loss(3.004, 76_800);
    assert!((6.0..14.0).contains(&hum), "hum lost {hum} dB");
    assert!((12.0..23.0).contains(&rim), "rim lost {rim} dB");
}

#[test]
fn a_bells_pairs_beat_and_that_is_also_its_width() {
    // Struck a thirty-second of the way round, half-way between the two shapes of a partial
    // with four lobes: both sound as loudly, and beat as deeply as they can.
    let take = |warble: f32| {
        let mut bell = Physical::new(Model::Bell);
        bell.set_param_by_key("warble", warble);
        bell.set_param_by_key("position", 1.0 / 32.0);
        Rig::new(Box::new(bell), 48_000.0, 256, 2).render_stereo(144_000, &[on(60, 0.8)])
    };
    let ripple = |audio: &[f32]| {
        let levels: Vec<f64> = audio[4_800..62_400]
            .chunks(2_400)
            .map(|chunk| windowed(chunk, 48_000.0, hz(60) * 2.0))
            .collect();
        // A pair beats once a second or so: each window against the two a third of a
        // second either side of it.
        levels
            .windows(13)
            .map(|span| (20.0 * (span[6] / (span[0] * span[12]).sqrt()).log10()).abs())
            .fold(0.0_f64, f64::max)
    };
    let (round_left, round_right) = take(0.0);
    let (cast_left, cast_right) = take(1.0);
    let mid = |l: &[f32], r: &[f32]| -> Vec<f32> { l.iter().zip(r).map(|(l, r)| l + r).collect() };
    let (round, cast) = (
        ripple(&mid(&round_left, &round_right)),
        ripple(&mid(&cast_left, &cast_right)),
    );
    assert!(round < 0.5, "a true bell ripples {round} dB");
    assert!(cast > 1.5, "an untrue one ripples only {cast} dB");
    // The two halves of each pair are heard to either side, and trade places as they beat.
    let lean = |from: usize| {
        level_db(&cast_left[from..from + 4_800]) - level_db(&cast_right[from..from + 4_800])
    };
    let leans: Vec<f64> = (1..28).map(|n| lean(n * 4_800)).collect();
    let (low, high) = leans
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| {
            (l.min(*x), h.max(*x))
        });
    assert!(
        high - low > 1.0,
        "the image stood still: {low} to {high} dB"
    );
}

// --- Winds -------------------------------------------------------------------------------

#[test]
fn a_clarinet_is_a_closed_pipe_and_brightens_as_it_is_blown() {
    let spectrum = |velocity: f32| {
        let mut clarinet = rig(Model::Clarinet, 48_000.0);
        let audio = clarinet.render(48_000, &[on(50, velocity)]);
        let steady = audio[24_000..].to_vec();
        let at = |n: f64| goertzel(&steady, 48_000.0, hz(50) * n);
        (at(1.0), at(2.0), at(3.0), at(4.0), at(7.0))
    };
    let (first, second, third, fourth, seventh) = spectrum(0.7);
    // Closed at the reed, the bore has no place for an even harmonic.
    assert!(
        third > second * 4.0 && third > fourth * 4.0,
        "{second} {third} {fourth}"
    );
    assert!(
        first > third * 0.9,
        "the fundamental should lead: {first} against {third}"
    );
    let (soft_first, _, _, _, soft_seventh) = spectrum(0.25);
    assert!(
        seventh / first > 2.0 * soft_seventh / soft_first,
        "blowing harder should brighten the tone"
    );
}

#[test]
fn every_note_of_a_clarinet_speaks_at_the_softest_breath() {
    for pitch in [40, 52, 64, 76, 88, 96] {
        let mut clarinet = rig(Model::Clarinet, 48_000.0);
        clarinet.set_param("pressure", 0.05);
        let audio = clarinet.render(48_000, &[on(pitch, 0.1)]);
        assert!(
            rms(&audio[36_000..]) > 3.0e-4,
            "MIDI {pitch} did not speak: {}",
            rms(&audio[36_000..])
        );
        let cents = peak_cents(&audio[24_000..], 48_000.0, hz(pitch), -300..=300);
        assert!(cents.abs() < 8.0, "MIDI {pitch}: {cents} cents");
    }
}

#[test]
fn whistle_partials_recede_across_the_first_octave() {
    // The ESMUC D scale in folk-notes.json has a prominent third at the
    // bottom and a much weaker second at the octave.
    let partials = |pitch| {
        let mut whistle = rig(Model::TinWhistle, 48_000.0);
        let audio = whistle.render(38_400, &[on(pitch, 0.8)]);
        let body = &audio[14_400..];
        let fundamental = hz(pitch);
        let level = goertzel(body, 48_000.0, fundamental);
        [2.0, 3.0].map(|n| goertzel(body, 48_000.0, n * fundamental) / level)
    };
    let low = partials(74);
    let high = partials(86);
    assert!(low[1] > 0.18 && low[1] > 1.7 * high[1], "{low:?} {high:?}");
    assert!(high[0] < 0.35 * low[0], "{low:?} {high:?}");
}

#[test]
fn a_whistle_is_nearly_a_sine_with_breath_in_it() {
    for pitch in [74_u8, 79, 86, 93] {
        for velocity in [0.35, 0.95] {
            let mut whistle = rig(Model::TinWhistle, 48_000.0);
            let audio = whistle.render(38_400, &[on(pitch, velocity)]);
            let body = &audio[14_400..];
            let cents = peak_cents(body, 48_000.0, hz(pitch), -300..=300);
            assert!(cents.abs() < 8.0, "MIDI {pitch}: {cents} cents");
            let tuned = hz(pitch) * (cents / 1200.0).exp2();
            let fundamental = goertzel(body, 48_000.0, tuned);
            assert!(fundamental > 1.0e-3, "MIDI {pitch} is silent");
            for harmonic in [2.0, 3.0, 4.0] {
                let level = goertzel(body, 48_000.0, tuned * harmonic);
                assert!(
                    level < fundamental * 0.5,
                    "MIDI {pitch} velocity {velocity}: harmonic {harmonic} is {level} of {fundamental}"
                );
            }
            let mean = body.iter().map(|s| f64::from(*s)).sum::<f64>() / body.len() as f64;
            assert!(
                mean.abs() < f64::from(rms(body)) * 0.05,
                "MIDI {pitch} has DC"
            );
        }
    }
    // The breath is in the tone: between the harmonics there is air, and more of it when
    // asked. Read half-way between harmonics, a fiftieth of a second at a time.
    let air = |noise: f32| {
        let mut whistle = rig(Model::TinWhistle, 48_000.0);
        whistle.set_param("breath_noise", noise);
        let audio = whistle.render(38_400, &[on(81, 0.7)]);
        let mut power = 0.0;
        for chunk in audio[14_400..].as_chunks::<960>().0 {
            for between in [1.5, 2.5, 3.5, 4.5] {
                power += windowed(chunk, 48_000.0, hz(81) * between).powi(2);
            }
        }
        (power / 100.0).sqrt() / goertzel(&audio[14_400..], 48_000.0, hz(81))
    };
    let (quiet, breathy) = (air(0.0), air(0.6));
    assert!(breathy > quiet * 4.0, "{quiet} then {breathy}");
    // Air in the tone, not a tone in the air: each fiftieth-of-a-second reading between the
    // harmonics is sixty or seventy decibels under the note, which over the whole band
    // comes to a breath some fifteen or twenty under it.
    assert!((0.000_1..0.003).contains(&air(0.12)), "{}", air(0.12));
}

#[test]
fn an_edge_off_the_centre_of_the_jet_adds_the_octave() {
    let octave = |jet: f32| {
        let mut whistle = rig(Model::TinWhistle, 48_000.0);
        whistle.set_param("jet_shape", jet);
        whistle.set_param("breath_noise", 0.0);
        let audio = whistle.render(38_400, &[on(81, 0.7)]);
        let body = &audio[19_200..];
        let cents = peak_cents(body, 48_000.0, hz(81), -200..=200);
        let tuned = hz(81) * (cents / 1200.0).exp2();
        goertzel(body, 48_000.0, tuned * 2.0) / goertzel(body, 48_000.0, tuned)
    };
    assert!(octave(0.0) < 0.01, "a centred edge gave {}", octave(0.0));
    assert!(
        octave(0.6) > 0.05,
        "an offset edge gave only {}",
        octave(0.6)
    );
}

#[test]
fn no_breath_makes_no_sound_and_expression_is_breath() {
    for model in [
        Model::Clarinet,
        Model::Saxophone,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        let mut wind = rig(model, 48_000.0);
        let full = wind.render(24_000, &[on(home(model), 0.8)]);
        let hushed = wind.render(24_000, &[controller(0, 11, 0.0)]);
        assert!(
            rms(&hushed[12_000..]) < rms(&full[12_000..]) * 0.01,
            "{model:?}"
        );
    }
    let mut whistle = rig(Model::TinWhistle, 48_000.0);
    whistle.set_param("pressure", 0.0);
    let audio = whistle.render(24_000, &[on(81, 0.8)]);
    assert_eq!(
        peak(&audio),
        0.0,
        "a closed air supply cannot excite a pipe"
    );
}

#[test]
fn a_slurred_wind_note_glides_and_releases_when_its_last_key_does() {
    for model in [
        Model::Clarinet,
        Model::Saxophone,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        let mut wind = rig(model, 48_000.0);
        wind.set_param("legato", 1.0);
        let low = home(model);
        wind.render(24_000, &[on(low, 0.8)]);
        let upper = wind.render(24_000, &[on(low + 5, 0.8)]);
        assert_eq!(wind.instrument.active_voices(), 1, "{model:?}");
        let cents = peak_cents(&upper[12_000..], 48_000.0, hz(low + 5), -300..=300);
        assert!(cents.abs() < 10.0, "{model:?} slurred to {cents} cents off");
        wind.render(24_000, &[off(0, low + 5), off(0, low)]);
        wind.render(24_000, &[]);
        assert_eq!(wind.instrument.active_voices(), 0, "{model:?}");
    }
}

#[test]
fn open_guitar_strings_answer_a_note_that_shares_their_partials() {
    // A3 is the open fifth string's second harmonic; B♭3 lies between every open string's
    // partials. Let each go after a quarter of a second, and listen a second later.
    let residue = |pitch: u8| {
        let mut guitar = whole(Model::Guitar);
        let audio = guitar.render(96_000, &[on(pitch, 0.9), off(12_000, pitch)]);
        let played = partial(&audio[..12_000], hz(pitch), 1.0);
        let left = partial(&audio[48_000..72_000], hz(pitch), 1.0);
        20.0 * (left / played).max(1e-12).log10()
    };
    let shared = residue(57);
    let between = residue(58);
    assert!(
        (-45.0..-20.0).contains(&shared),
        "the open A answers A3 {shared} dB under it"
    );
    assert!(
        between < shared - 15.0,
        "B♭3 leaves {between} dB, against A3's {shared} dB"
    );
}

/// Power of `samples` from `from` to `to` hertz, read through a Blackman-Harris window. Its
/// skirts are 92 dB down, so a band a note's partials stay out of reads as empty as it is.
fn band_power(samples: &[f32], rate: f64, from: f64, to: f64) -> f64 {
    let turn = std::f64::consts::TAU / samples.len() as f64;
    let shaped: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(n, sample)| {
            let at = turn * n as f64;
            let window = 0.358_75 - 0.488_29 * at.cos() + 0.141_28 * (2.0 * at).cos()
                - 0.011_68 * (3.0 * at).cos();
            (f64::from(*sample) * window) as f32
        })
        .collect();
    // Four readings to each bin of a transform as long as the stretch itself.
    let step = rate / samples.len() as f64 / 4.0;
    (0..((to - from) / step) as usize)
        .map(|bin| goertzel(&shaped, rate, from + bin as f64 * step).powi(2))
        .sum()
}

/// Where a note starts, found the way it is in a recording: the first 8 ms, looked for every
/// 2 ms, to hold a fiftieth of the power the loudest 8 ms holds.
fn onset(audio: &[f32], rate: f64) -> usize {
    let hop = (0.002 * rate) as usize;
    let power = |from: usize| -> f64 {
        audio[from..from + 4 * hop]
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum()
    };
    let frames = || (0..audio.len() - 4 * hop).step_by(hop);
    let loudest = frames().map(power).fold(0.0, f64::max);
    frames()
        .find(|from| power(*from) > 0.02 * loudest)
        .unwrap_or(0)
}

#[test]
fn a_guitars_box_thumps_as_the_string_is_let_go_and_a_pickup_hears_no_thump() {
    let pluck = |instrument: Physical| {
        Rig::new(Box::new(instrument), 48_000.0, 256, 2)
            .render(28_800, &[NoteEvent::note_on(4_800, 69, 0.65)])
    };
    // What lies under A4, from 70 Hz to 0.72 of its fundamental, over the note's first 80 ms
    // and over the 80 ms that start 300 ms on: each against the note itself, from 0.85 of
    // the fundamental to 8 kHz, over its first 80 ms.
    let under = |audio: &[f32]| {
        let start = onset(audio, 48_000.0);
        let low =
            |from: usize| band_power(&audio[from..from + 3_840], 48_000.0, 70.0, 0.72 * hz(69));
        let note = band_power(
            &audio[start..start + 3_840],
            48_000.0,
            0.85 * hz(69),
            8_000.0,
        );
        let db = |power: f64| 10.0 * (power / note).max(1e-30).log10();
        (db(low(start)), db(low(start + 14_400)))
    };
    // A string held aside pushes on the bridge, and the push is gone as the string is let
    // go: the box answers at its air and its top plate, both far under this note. On the
    // recorded guitar that band holds 11 dB less than the note at a middling pluck; with
    // nothing but the string's partials to move the box, this one held 29 dB less.
    let (first, later) = under(&pluck(Physical::new(Model::Guitar)));
    assert!(
        (-16.0..-8.0).contains(&first),
        "the band under the note holds {first} dB against it"
    );
    assert!(
        later < first - 15.0,
        "{later} dB 300 ms on, from {first} dB"
    );
    // A magnetic pickup reads how fast the string moves over it, and a push that was only
    // ever held is nothing to it.
    let (first, _) = under(&pluck(Physical::new(Model::ElectricGuitar)));
    assert!(first < -60.0, "a magnetic pickup hears {first} dB");
    // A pickup under the saddle does read the push, and nothing that stands still: it hears
    // the edge of the push leaving and is left holding none of it.
    let mut saddle = Physical::new(Model::Guitar);
    saddle.set_param_by_key("pickup", 1.0);
    let audio = pluck(saddle);
    let (first, _) = under(&audio);
    assert!(first < -45.0, "a saddle pickup hears {first} dB");
    let settled = &audio[9_600..14_400];
    let held = windowed(settled, 48_000.0, 0.0) / windowed(settled, 48_000.0, hz(69));
    assert!(held < 1.0e-4, "{held} of the note is left standing");
}

#[test]
fn half_a_pedal_shortens_a_released_note_without_stopping_it() {
    // A damper brushing the string: the note dies faster than under the pedal and slower than
    // under the damper.
    let fall = |depth: f32| {
        let mut piano = rig(Model::Piano, 48_000.0);
        piano.set_param("sympathetic", 0.0);
        let audio = piano.render(
            48_000,
            &[controller(0, 64, depth), on(60, 0.65), off(4_800, 60)],
        );
        level_db(&audio[..4_800]) - level_db(&audio[19_200..24_000])
    };
    let (up, half, down) = (fall(0.0), fall(0.5), fall(1.0));
    assert!(up > 40.0, "with the pedal up the note fell {up} dB");
    // Under the pedal it falls only as a struck middle C does: 31 dB a second at first, on the
    // recorded Steinway.
    assert!(down < 22.0, "under the pedal the note fell {down} dB");
    assert!(
        down + 10.0 < half && half < up - 10.0,
        "half a pedal fell {half} dB, between {down} and {up}"
    );
    // The free play: a pedal barely touched has not reached the dampers.
    assert!((fall(0.2) - up).abs() < 0.5);
}

#[test]
fn the_sostenuto_holds_the_keys_down_when_it_went_down_and_no_others() {
    let mut piano = rig(Model::Piano, 48_000.0);
    piano.set_param("sympathetic", 0.0);
    piano.render(
        4_800,
        &[on(48, 0.7), controller(2_400, 66, 1.0), off(4_000, 48)],
    );
    // Caught: C3 goes on ringing with its key up. E4, struck after, is damped as usual.
    let after = piano.render(24_000, &[on(64, 0.7), off(4_800, 64)]);
    let (c3, e4) = (hz(48), hz(64));
    let held = goertzel(&after[19_200..], 48_000.0, c3);
    let damped = goertzel(&after[19_200..], 48_000.0, e4);
    // The same, with C3 held by its key instead: E4 is damped there, so what is left at its
    // pitch is C3's leakage and nothing of E4's own.
    piano.instrument.reset();
    piano.render(4_800, &[on(48, 0.7)]);
    let reference = piano.render(24_000, &[on(64, 0.7), off(4_800, 64)]);
    let leakage = goertzel(&reference[19_200..], 48_000.0, e4);
    assert!(held > 1.0e-3, "the sostenuto let C3 go");
    assert!(
        damped < leakage * 2.0,
        "the sostenuto caught E4 as well: {damped} against {leakage}"
    );
    piano.instrument.reset();
    piano.render(
        4_800,
        &[on(48, 0.7), controller(2_400, 66, 1.0), off(4_000, 48)],
    );
    piano.render(24_000, &[on(64, 0.7), off(4_800, 64)]);
    // Let up, and C3's damper falls.
    let lifted = piano.render(24_000, &[controller(0, 66, 0.0)]);
    assert!(goertzel(&lifted[19_200..], 48_000.0, c3) < held * 1.0e-2);
}

#[test]
fn the_soft_pedal_strikes_two_strings_of_three_with_softer_felt() {
    let blow = |soft: f32| {
        let mut piano = rig(Model::Piano, 48_000.0);
        piano.set_param("sympathetic", 0.0);
        let audio = piano.render(24_000, &[controller(0, 67, soft), on(72, 0.7)]);
        let upper: f64 = (6..=10)
            .map(|n| partial(&audio[..9_600], hz(72), f64::from(n)))
            .sum();
        let fundamental = partial(&audio[..9_600], hz(72), 1.0);
        (
            level_db(&audio[..9_600]),
            20.0 * (upper / fundamental).log10(),
        )
    };
    let ((level, bright), (soft_level, soft_bright)) = (blow(0.0), blow(1.0));
    assert!(
        (1.0..8.0).contains(&(level - soft_level)),
        "the soft pedal took {} dB off",
        level - soft_level
    );
    assert!(
        soft_bright < bright - 2.0,
        "brightness {bright} dB, with the soft pedal {soft_bright} dB"
    );
}

#[test]
fn the_single_line_instruments_slur_out_of_the_box() {
    for model in [
        Model::Clarinet,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Erhu,
    ] {
        let mut line = rig(model, 48_000.0);
        line.render(12_000, &[on(72, 0.8)]);
        line.render(12_000, &[on(74, 0.8)]);
        assert_eq!(
            line.instrument.active_voices(),
            1,
            "{model:?}: a key over a held one should move the line, not start a second note"
        );
    }
}

#[test]
fn the_section_instruments_play_chords_out_of_the_box() {
    for model in [
        Model::Violin,
        Model::Saxophone,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        // Within a slur's reach of one another, so only the control keeps them apart.
        let chord = [on(60, 0.8), on(64, 0.8), on(67, 0.8)];
        let mut section = rig(model, 48_000.0);
        section.render(12_000, &chord);
        assert_eq!(section.instrument.active_voices(), 3, "{model:?}");
    }
}

#[test]
fn the_legato_footswitch_slurs_only_while_it_is_down() {
    let mut clarinet = rig(Model::Clarinet, 48_000.0);
    // The clarinet's own control slurs by default; off, only the footswitch can.
    clarinet.set_param("legato", 0.0);
    // Struck before the footswitch: an ordinary note, which its own release stops.
    clarinet.render(12_000, &[on(60, 0.8), controller(6_000, 68, 1.0)]);
    let slurred = clarinet.render(12_000, &[on(64, 0.8)]);
    assert_eq!(
        clarinet.instrument.active_voices(),
        2,
        "the footswitch went down over a sounding note, which is not the line"
    );
    let quietest = slurred.chunks(480).map(rms).fold(f32::INFINITY, f32::min);
    assert!(quietest > 1.0e-4);
    clarinet.render(12_000, &[on(67, 0.8)]);
    assert_eq!(clarinet.instrument.active_voices(), 2, "E4 to G4 is a slur");
    // Releasing the key struck before the footswitch stops that note, not the line.
    clarinet.render(24_000, &[off(0, 60)]);
    assert_eq!(clarinet.instrument.active_voices(), 1);
    // Releasing G4 falls back to E4, which is still down.
    let back = clarinet.render(12_000, &[off(0, 67)]);
    assert!(
        goertzel(&back[6_000..], 48_000.0, hz(64))
            > goertzel(&back[6_000..], 48_000.0, hz(67)) * 3.0
    );
    // Up again: the next key is another note.
    clarinet.render(12_000, &[controller(0, 68, 0.0), on(72, 0.8)]);
    assert_eq!(clarinet.instrument.active_voices(), 2);
    clarinet.render(48_000, &[off(0, 64), off(0, 72)]);
    assert_eq!(
        clarinet.instrument.active_voices(),
        0,
        "a note was left sounding"
    );
}

#[test]
fn a_vibraphone_pedal_half_down_lets_the_felt_brush_the_bars() {
    let tail = |depth: f32| {
        let mut vibes = bare(Model::Mallet);
        vibes.set_param_by_key("bar", 1.0);
        vibes.set_param_by_key("tremolo", 0.0);
        let mut rig = Rig::new(Box::new(vibes), 48_000.0, 256, 2);
        rig.set_param("release", 0.5);
        let audio = rig.render(
            24_000,
            &[controller(0, 64, depth), on(60, 0.8), off(2_400, 60)],
        );
        level_db(&audio[2_400..4_800]) - level_db(&audio[14_400..16_800])
    };
    let (up, half, down) = (tail(0.0), tail(0.5), tail(1.0));
    assert!(
        down + 5.0 < half && half + 10.0 < up,
        "a quarter of a second after release, up {up} dB, half {half} dB, down {down} dB"
    );
}

#[test]
fn a_palm_at_the_bridge_shortens_a_held_note_and_takes_its_top_first() {
    // An open low string, held throughout: only the palm (controller 75 below its middle)
    // shortens it.
    let pluck = |model: Model, key: u8, decay: f32| {
        let mut guitar = rig(model, 48_000.0);
        let audio = guitar.render(24_000, &[controller(0, 75, decay), on(key, 0.8)]);
        let (early, late) = (&audio[..4_800], &audio[14_400..19_200]);
        // The fundamental's own fall, beneath what little the body and the attack leave.
        let fall = 20.0 * (partial(early, hz(key), 1.0) / partial(late, hz(key), 1.0)).log10();
        // The tone after the pick's click, which the palm does not touch.
        let after = &audio[1_200..6_000];
        let upper: f64 = (6..=10)
            .map(|n| partial(after, hz(key), f64::from(n)))
            .sum();
        let bright = 20.0 * (upper / partial(after, hz(key), 1.0)).log10();
        (fall, bright)
    };
    for (model, key, least) in [
        (Model::Guitar, 40, 60.0),
        (Model::ElectricGuitar, 40, 60.0),
        (Model::Bass, 28, 25.0),
    ] {
        let (open, open_bright) = pluck(model, key, 0.5);
        let (half, _) = pluck(model, key, 0.25);
        let (muted, muted_bright) = pluck(model, key, 0.0);
        assert!(open < 15.0, "{model:?} rang only {open} dB down");
        assert!(muted > least, "{model:?} under the palm fell {muted} dB");
        assert!(
            open + 5.0 < half && half + 5.0 < muted,
            "{model:?}: {half} dB half muted"
        );
        assert!(
            muted_bright < open_bright - 10.0,
            "{model:?}: top {open_bright} dB, under the palm {muted_bright} dB"
        );
        // Above the middle the controller leaves the string as it is.
        assert!((pluck(model, key, 1.0).0 - open).abs() < 0.1);
    }
}

#[test]
fn a_resting_palm_keeps_the_body_of_the_note_beyond_the_attack() {
    // IDMT muted E and A strings still carry a low note after 200 ms.
    for (model, key) in [(Model::ElectricGuitar, 45), (Model::Bass, 30)] {
        let audio = rig(model, 48_000.0).render(24_000, &[controller(0, 75, 0.25), on(key, 0.7)]);
        let drop = level_db(&audio[..1_440]) - level_db(&audio[10_560..12_960]);
        assert!((3.0..19.0).contains(&drop), "{model:?}: {drop} dB");
    }
}

#[test]
fn a_palm_laid_on_a_ringing_string_stops_it_and_lifted_lets_the_next_ring() {
    let mut guitar = rig(Model::Guitar, 48_000.0);
    let e3 = hz(52);
    guitar.render(9_600, &[on(52, 0.8)]);
    let ringing = guitar.render(4_800, &[]);
    let laid = guitar.render(19_200, &[controller(0, 75, 0.0)]);
    let fall = 20.0 * (partial(&ringing, e3, 1.0) / partial(&laid[14_400..], e3, 1.0)).log10();
    assert!(fall > 40.0, "the palm took {fall} dB off");
    guitar.render(48_000, &[controller(0, 75, 0.5), off(0, 52)]);
    let next = guitar.render(19_200, &[on(52, 0.8)]);
    let rings =
        20.0 * (partial(&next[..4_800], e3, 1.0) / partial(&next[14_400..], e3, 1.0)).log10();
    assert!(rings < 15.0, "lifted, the next note fell {rings} dB");
}

#[test]
fn letting_a_fretted_note_go_mutes_it_from_the_top_down() {
    // The fretting finger eases off and lies on the string: a released note stops within its
    // release time, and its upper partials go before its fundamental.
    let mut guitar = rig(Model::Guitar, 48_000.0);
    let e3 = hz(52);
    let held = guitar.render(24_000, &[on(52, 0.8)]);
    guitar.instrument.reset();
    let let_go = guitar.render(24_000, &[on(52, 0.8), off(4_800, 52)]);
    let fall = |audio: &[f32], n: f64| {
        20.0 * (partial(&audio[..4_800], e3, n) / partial(&audio[9_600..14_400], e3, n)).log10()
    };
    assert!(
        fall(&held, 1.0) < 10.0,
        "held, it fell {} dB",
        fall(&held, 1.0)
    );
    assert!(
        fall(&let_go, 1.0) > 40.0,
        "let go, it fell {} dB",
        fall(&let_go, 1.0)
    );
    assert!(
        fall(&let_go, 6.0) > fall(&let_go, 1.0) + 5.0,
        "the sixth partial fell {} dB, the fundamental {} dB",
        fall(&let_go, 6.0),
        fall(&let_go, 1.0)
    );
}

#[test]
fn controller_74_draws_the_bow_toward_the_bridge_or_over_the_fingerboard() {
    let bowed = |pitch: u8, events: &[NoteEvent]| {
        let mut violin = rig(Model::Violin, 48_000.0);
        violin.set_param("vibrato", 0.0);
        let mut all = events.to_vec();
        all.push(on(pitch, 0.7));
        violin.render(48_000, &all)
    };
    // At its middle the controller is where the bow already was.
    assert!(bowed(69, &[controller(0, 74, 0.5)]) == bowed(69, &[]));
    // The spectral centroid, in harmonics: one band of partials would sit on a different
    // notch of the bow's comb at every place. Read over several notes, since one note can
    // put its brightest partials on a notch either way.
    let (tasto, ponticello): (Vec<f64>, Vec<f64>) = [64_u8, 66, 67, 69, 71, 72, 74]
        .into_iter()
        .map(|pitch| {
            let top = |audio: &[f32]| {
                let steady = &audio[24_000..48_000];
                let partials: Vec<f64> = (1..=30)
                    .map(|n| partial(steady, hz(pitch), f64::from(n)))
                    .collect();
                let weighted: f64 = partials
                    .iter()
                    .enumerate()
                    .map(|(n, a)| (n + 1) as f64 * a)
                    .sum();
                weighted / partials.iter().sum::<f64>()
            };
            let normal = top(&bowed(pitch, &[]));
            (
                top(&bowed(pitch, &[controller(0, 74, 0.0)])) / normal,
                top(&bowed(pitch, &[controller(0, 74, 1.0)])) / normal,
            )
        })
        .unzip();
    let (tasto, ponticello) = (median(tasto), median(ponticello));
    // Toward the bridge the note is brighter by what a string that still sounds its note
    // can be. It read half as bright again while a bow drawn there crushed the note, and
    // most of that was the noise of the crushing.
    assert!(
        tasto < 0.9 && 1.2 < ponticello,
        "centroid sul tasto {tasto}, sul ponticello {ponticello} of ordinario"
    );
}

#[test]
fn portamento_slides_a_slur_and_lets_the_finger_jump_without_it() {
    for model in [
        Model::Violin,
        Model::Clarinet,
        Model::Saxophone,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        let (from, to) = (home(model), home(model) + 7);
        let slur = |portamento: f32| {
            let mut line = rig(model, 48_000.0);
            line.set_param("legato", 1.0);
            // A drone on the first note sounds the second's harmonics all the way there.
            line.instrument.set_param_by_key("drone", 0.0);
            line.render(
                24_000,
                &[
                    controller(0, 65, portamento),
                    controller(0, 5, 0.6),
                    on(from, 0.8),
                ],
            );
            line.render(96_000, &[on(to, 0.8)])
        };
        // A tenth of a second into the slur, and two seconds on.
        let arrived = |audio: &[f32], at: std::ops::Range<usize>| {
            goertzel(&audio[at.clone()], 48_000.0, hz(to))
                / goertzel(&audio[at], 48_000.0, hz(from)).max(1.0e-9)
        };
        let (jumped, slid) = (slur(0.0), slur(1.0));
        assert!(
            arrived(&jumped, 2_400..7_200) > 3.0,
            "{model:?} without portamento was still on the old note"
        );
        assert!(
            arrived(&slid, 2_400..7_200) < 1.0,
            "{model:?} with portamento was already on the new note"
        );
        assert!(
            arrived(&slid, 86_400..96_000) > 3.0,
            "{model:?} with portamento never arrived"
        );
    }
}

#[test]
fn the_breath_controller_blows_a_pipe_and_without_breath_it_is_silent() {
    for model in [
        Model::Clarinet,
        Model::Saxophone,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        let key = home(model);
        let blown = |events: &[NoteEvent]| {
            let mut wind = rig(model, 48_000.0);
            let mut all = events.to_vec();
            all.push(on(key, 0.7));
            let audio = wind.render(48_000, &all);
            level_db(&audio[24_000..])
        };
        let plain = blown(&[]);
        assert!((blown(&[controller(0, 2, 1.0)]) - plain).abs() < 0.01);
        let (half, none) = (
            blown(&[controller(0, 2, 0.5)]),
            blown(&[controller(0, 2, 0.0)]),
        );
        assert!(
            half < plain - 2.0,
            "{model:?} half a breath is {half} dB against {plain}"
        );
        assert!(
            none < plain - 60.0,
            "{model:?} with no breath sounded at {none} dB"
        );
    }
}

#[test]
fn controller_74_is_a_harder_or_softer_mallet_hammer_or_pick() {
    // How bright the first tenth of a second is: the level of its slope against its own, which
    // reads the same for a bar's or a bell's partials as for a string's harmonics.
    let centroid = |model: Model, key: u8, brightness: Option<f32>| {
        let mut rig = rig(model, 48_000.0);
        let mut events = vec![on(key, 0.7)];
        if let Some(value) = brightness {
            events.insert(0, controller(0, 74, value));
        }
        let audio = rig.render(4_800, &events);
        let slope: Vec<f32> = audio.windows(2).map(|pair| pair[1] - pair[0]).collect();
        (f64::from(rms(&slope) / rms(&audio)), audio)
    };
    for (model, key) in [
        (Model::Piano, 60),
        (Model::HammeredDulcimer, 67),
        (Model::Guitar, 52),
        // Low enough that a soft mallet is not already held to the bar's swing.
        (Model::Mallet, 48),
        (Model::Bell, 72),
        (Model::Handpan, 60),
    ] {
        let (plain, plain_audio) = centroid(model, key, None);
        assert!(
            centroid(model, key, Some(0.5)).1 == plain_audio,
            "{model:?} moved at the middle"
        );
        let (soft, _) = centroid(model, key, Some(0.0));
        let (hard, _) = centroid(model, key, Some(1.0));
        assert!(
            soft < plain && plain < hard && hard > soft * 1.2,
            "{model:?}: centroid soft {soft}, plain {plain}, hard {hard}"
        );
    }
}

#[test]
fn the_modulation_wheel_turns_a_vibraphones_motor() {
    let mut vibes = bare(Model::Mallet);
    vibes.set_param_by_key("bar", 1.0);
    vibes.set_param_by_key("body", 1.0);
    vibes.set_param_by_key("tremolo", 0.0);
    vibes.set_param_by_key("tremolo_rate", 5.0);
    let mut rig = Rig::new(Box::new(vibes), 48_000.0, 256, 2);
    let swing = |audio: &[f32]| {
        let levels: Vec<f64> = audio[4_800..].chunks(960).map(level_db).collect();
        levels
            .windows(6)
            .map(|w| (w[5] - w[0]).abs())
            .fold(0.0_f64, f64::max)
    };
    let still = rig.render(48_000, &[on(60, 0.8)]);
    rig.instrument.reset();
    let turning = rig.render(48_000, &[controller(0, 1, 1.0), on(60, 0.8)]);
    assert!(
        swing(&still) < 1.5,
        "the motor turned with the wheel down: {}",
        swing(&still)
    );
    assert!(
        swing(&turning) > 3.0,
        "the wheel swings {} dB",
        swing(&turning)
    );
}

#[test]
fn a_damper_pedal_lets_chimes_and_a_cimbalom_ring_after_release() {
    for model in [Model::Bell, Model::Handpan, Model::HammeredDulcimer] {
        let tail = |depth: f32| {
            let mut rig = rig(model, 48_000.0);
            rig.set_param("release", 0.3);
            let audio = rig.render(
                48_000,
                &[controller(0, 64, depth), on(72, 0.8), off(4_800, 72)],
            );
            level_db(&audio[4_800..9_600]) - level_db(&audio[24_000..28_800])
        };
        let (up, half, down) = (tail(0.0), tail(0.5), tail(1.0));
        assert!(
            down + 5.0 < half && half + 5.0 < up,
            "{model:?} after release: up {up} dB, half {half} dB, down {down} dB"
        );
    }
}

// --- The slapped bass --------------------------------------------------------------------

/// A bass at `rate` played with `technique`, the hand over the last fret.
fn slapped(technique: f32, rate: f64) -> Rig {
    let mut bass = rig(Model::Bass, rate);
    bass.set_param("technique", technique);
    bass.set_param("position", 0.32);
    bass
}

/// How bright a stretch of sound is: the level of its slope over its own, in decibels.
fn edge_db(samples: &[f32]) -> f64 {
    let slope: Vec<f32> = samples.windows(2).map(|pair| pair[1] - pair[0]).collect();
    level_db(&slope) - level_db(samples)
}

#[test]
fn only_a_bass_is_slapped_and_it_is_plucked_until_it_is_told_otherwise() {
    let bass = Physical::new(Model::Bass);
    assert_eq!(bass.param_by_key("technique"), Some(0.0));
    let slapped = |model: Model| {
        let instrument = Physical::new(model);
        let technique = instrument.descriptor_for_key("technique").unwrap();
        technique.choices.iter().any(|choice| choice == "Slap")
    };
    assert!(slapped(Model::Bass));
    assert!(!slapped(Model::Guitar) && !slapped(Model::ElectricGuitar));
}

#[test]
fn a_slapped_string_comes_down_on_its_frets_and_a_plucked_one_does_not() {
    // The same note at the same velocity with the hand in the same place: all that differs
    // is whether the string is driven at the board. Thumbed notes on the low strings, popped
    // ones on the high.
    for (technique, pitches) in [(2.0, [28_u8, 33, 40, 45]), (3.0, [40, 45, 50, 55])] {
        for pitch in pitches {
            let take =
                |technique: f32| slapped(technique, 48_000.0).render(24_000, &[on(pitch, 0.8)]);
            let (plucked, slapped) = (take(0.0), take(technique));
            // The blow is the metal: far brighter than a pluck for its first few hundredths
            // of a second, and standing further over the note it leaves.
            let clank = edge_db(&slapped[..1_920]) - edge_db(&plucked[..1_920]);
            assert!(clank > 5.0, "{technique} on {pitch}: {clank} dB brighter");
            let crest =
                |audio: &[f32]| 20.0 * f64::from(peak(audio)).log10() - level_db(&audio[..19_200]);
            let stands = crest(&slapped) - crest(&plucked);
            assert!(stands > 1.5, "{technique} on {pitch}: {stands} dB of crest");
            // It is the same instrument at the same dynamic, and about as loud.
            let level = level_db(&slapped[..19_200]) - level_db(&plucked[..19_200]);
            assert!(
                (-8.0..4.0).contains(&level),
                "{technique} on {pitch}: {level} dB louder"
            );
        }
    }
}

#[test]
fn a_harder_slap_clanks_more_than_it_gets_louder() {
    // The frets are as far under the string as they are however hard it is slapped, so the
    // note left behind stops growing and what grows is the blow.
    for (technique, pitch) in [(2.0, 28_u8), (2.0, 33), (3.0, 45), (3.0, 50)] {
        let take = |velocity: f32| {
            let audio = slapped(technique, 48_000.0).render(24_000, &[on(pitch, velocity)]);
            let fundamental = 20.0 * partial(&audio[4_800..19_200], hz(pitch), 1.0).log10();
            (
                fundamental,
                level_db(&audio[..1_920]),
                edge_db(&audio[..1_920]),
            )
        };
        let (soft, hard) = (take(0.3), take(1.0));
        let (fundamental, blow, edge) = (hard.0 - soft.0, hard.1 - soft.1, hard.2 - soft.2);
        assert!(
            blow > 6.0,
            "{technique} on {pitch}: the blow grew {blow} dB"
        );
        assert!(edge > 1.5, "{technique} on {pitch}: {edge} dB brighter");
        // A string that rings for long keeps meeting its frets for longer, and a hard pop
        // leaves a little less of its fundamental than a soft one.
        assert!(
            fundamental.abs() < 8.0 && fundamental < blow - 4.0,
            "{technique} on {pitch}: the fundamental grew {fundamental} dB"
        );
    }
}

#[test]
fn the_slap_technique_thumbs_low_notes_and_pops_the_ones_from_e2_up() {
    let take =
        |technique: f32, pitch: u8| slapped(technique, 48_000.0).render(9_600, &[on(pitch, 0.8)]);
    assert!(take(1.0, 39) == take(2.0, 39));
    assert!(take(1.0, 40) == take(3.0, 40));
    assert!(take(1.0, 39) != take(3.0, 39));
    assert!(take(1.0, 40) != take(2.0, 40));
}

#[test]
fn a_slapped_note_is_in_tune_rings_on_and_ends() {
    for technique in [2.0, 3.0] {
        for pitch in [28_u8, 40, 52, 60] {
            let mut bass = slapped(technique, 48_000.0);
            let audio = bass.render(96_000, &[on(pitch, 0.9)]);
            assert!(audio.iter().all(|sample| sample.is_finite()));
            assert!(
                peak(&audio) < 1.0,
                "{technique} on {pitch}: {}",
                peak(&audio)
            );
            let cents = peak_cents(&audio[12_000..48_000], 48_000.0, hz(pitch), -300..=300);
            assert!(cents.abs() < 6.0, "{technique} on {pitch}: {cents} cents");
            // The rattle takes its share at once; what is left rings as a plucked note does,
            // which on a bass is for a long time.
            let fell = level_db(&audio[4_800..9_600]) - level_db(&audio[43_200..48_000]);
            assert!(
                (2.0..22.0).contains(&fell),
                "{technique} on {pitch}: fell {fell} dB in a second"
            );
            bass.render(96_000, &[off(0, pitch)]);
            assert_eq!(bass.instrument.active_voices(), 0);
        }
    }
}

#[test]
fn a_slap_is_much_the_same_at_every_sample_rate() {
    // The frets are met sample by sample, and how often that is must not be heard.
    for technique in [2.0, 3.0] {
        for pitch in [28_u8, 45] {
            let take = |rate: f64| {
                let frames = |seconds: f64| (rate * seconds) as usize;
                let audio = slapped(technique, rate).render(frames(0.5), &[on(pitch, 0.8)]);
                assert!(audio.iter().all(|sample| sample.is_finite()));
                (
                    level_db(&audio[..frames(0.04)]),
                    level_db(&audio[frames(0.1)..frames(0.4)]),
                )
            };
            let reference = take(48_000.0);
            for rate in [44_100.0, 96_000.0] {
                let (blow, held) = take(rate);
                assert!(
                    (blow - reference.0).abs() < 1.5 && (held - reference.1).abs() < 2.0,
                    "{technique} on {pitch} at {rate}: blow {blow} dB, held {held} dB, \
                     against {reference:?}"
                );
            }
        }
    }
}

#[test]
fn slapping_does_not_depend_on_the_block_size_and_allocates_nothing() {
    let events = [
        on(33, 0.9),
        NoteEvent::note_on(700, 45, 0.8),
        controller(1_500, 75, 0.2),
        off(2_000, 33),
        NoteEvent::note_on(2_400, 28, 1.0),
        NoteEvent::PitchBend {
            frame: 3_000,
            semitones: 0.5,
        },
        off(5_000, 45),
    ];
    let mut renders = Vec::new();
    for block in [64, 250, 1_024] {
        let mut bass = Physical::new(Model::Bass);
        bass.set_param_by_key("technique", 1.0);
        let mut rig = Rig::new(Box::new(bass), 48_000.0, block, 2);
        renders.push(rig.render_stereo(12_000, &events));
    }
    assert!(peak(&renders[0].0) > 0.0);
    assert!(renders[0] == renders[1] && renders[0] == renders[2]);

    let mut bass = Physical::new(Model::Bass);
    bass.set_param_by_key("technique", 1.0);
    bass.prepare(&PrepareContext::new(48_000.0, 256, 2));
    let mut buffer = AudioBuffer::stereo(256, 48_000.0);
    let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
    let quality = bass.descriptor_for_key("quality").unwrap().id;
    let allocations = count_allocations(|| {
        // Thumbs and pops at every quality, past the end of the neck and past the pool.
        for pitch in 26..76_u8 {
            bass.set_param(quality, f32::from(pitch % 3));
            bass.process(&[on(pitch, 0.9), off(200, pitch - 2)], &mut buffer, &ctx);
        }
        bass.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
        bass.reset();
    });
    assert_eq!(allocations, 0);
}

// --- Techniques of the other instruments --------------------------------------------------

/// A model at 48 kHz with its technique control at `technique`.
fn played(model: Model, technique: f32) -> Rig {
    let mut rig = rig(model, 48_000.0);
    rig.set_param("technique", technique);
    rig
}

/// How far the level of `samples` swings: the loudest tenth of its five-millisecond stretches
/// over the quietest tenth, in decibels.
fn swing_db(samples: &[f32]) -> f64 {
    let mut levels: Vec<f64> = samples.chunks(240).map(level_db).collect();
    levels.sort_by(f64::total_cmp);
    levels[levels.len() * 9 / 10] - levels[levels.len() / 10]
}

/// How many times a second the level of `samples` swings: the strongest rate, from 4 to 40
/// hertz, in the levels of its five-millisecond stretches.
fn swing_hz(samples: &[f32]) -> i32 {
    let levels: Vec<f64> = samples.chunks(240).map(level_db).collect();
    let mean = levels.iter().sum::<f64>() / levels.len() as f64;
    let at = |rate: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, level) in levels.iter().enumerate() {
            let turn = std::f64::consts::TAU * rate * n as f64 / 200.0;
            re += (level - mean) * turn.cos();
            im += (level - mean) * turn.sin();
        }
        re.hypot(im)
    };
    (4..=40)
        .max_by(|a, b| at(f64::from(*a)).total_cmp(&at(f64::from(*b))))
        .unwrap()
}

#[test]
fn every_technique_control_starts_on_the_way_the_instrument_was_always_played() {
    for (model, choices) in [
        (Model::Guitar, 2),
        (Model::ElectricGuitar, 2),
        (Model::Bass, 5),
        (Model::Violin, 3),
        (Model::Erhu, 3),
        (Model::Clarinet, 2),
        (Model::Saxophone, 3),
        (Model::Bagpipe, 3),
        (Model::TinWhistle, 2),
        (Model::Shakuhachi, 3),
        (Model::Ocarina, 3),
        (Model::Brass, 2),
        (Model::Harp, 2),
        (Model::Timpani, 2),
        (Model::Taiko, 2),
        (Model::Koto, 3),
        (Model::Sitar, 3),
        (Model::Bell, 2),
        (Model::Handpan, 2),
    ] {
        let instrument = Physical::new(model);
        let technique = instrument.descriptor_for_key("technique").unwrap();
        assert_eq!(technique.default, 0.0, "{model:?}");
        assert_eq!(technique.choices.len(), choices, "{model:?}");
        assert_eq!(technique.max, (choices - 1) as f32, "{model:?}");
    }
    // A hammer, a quill and a bar mallet are what they are.
    for model in [
        Model::Piano,
        Model::ElectricPiano,
        Model::Harpsichord,
        Model::HammeredDulcimer,
        Model::Mallet,
    ] {
        assert!(Physical::new(model).param_by_key("technique").is_none());
    }
}

#[test]
fn a_plucked_string_section_rings_at_its_pitch_dies_away_and_ends_with_its_key_down() {
    for players in [1.0, 4.0] {
        for pitch in [43_u8, 55, 69, 81] {
            let mut strings = played(Model::Violin, 1.0);
            strings.set_param("players", players);
            let audio = strings.render(96_000, &[on(pitch, 0.8)]);
            assert!(audio.iter().all(|sample| sample.is_finite()));
            let cents = peak_cents(&audio[1_200..12_000], 48_000.0, hz(pitch), -400..=400);
            // One player is on the note; four are each a few cents from it, and beat.
            let near = if players > 1.0 { 25.0 } else { 8.0 };
            assert!(cents.abs() < near, "{players} on {pitch}: {cents} cents");
            // Nobody is feeding it: a second on, it is far below where it began.
            let fell = level_db(&audio[..4_800]) - level_db(&audio[48_000..52_800]);
            assert!(fell > 15.0, "{players} on {pitch}: fell {fell} dB");
            // And a note that has died away is over, key or no key.
            strings.render(480_000, &[]);
            assert_eq!(strings.instrument.active_voices(), 0, "{pitch} never ended");
        }
    }
}

#[test]
fn a_plucked_string_starts_about_as_loud_as_a_bowed_one_and_cannot_be_slurred() {
    for pitch in [48_u8, 67, 79] {
        let bowed = played(Model::Violin, 0.0).render(48_000, &[on(pitch, 0.8)]);
        let plucked = played(Model::Violin, 1.0).render(48_000, &[on(pitch, 0.8)]);
        let level = 20.0 * f64::from(peak(&plucked) / peak(&bowed[24_000..])).log10();
        assert!(
            (-8.0..8.0).contains(&level),
            "{pitch}: plucked {level} dB over bowed"
        );
    }
    // With legato on, a second key over the first is a second pluck, not a moved finger.
    let mut strings = played(Model::Violin, 1.0);
    strings.set_param("legato", 1.0);
    strings.set_param("players", 1.0);
    strings.render(4_800, &[on(67, 0.8)]);
    let second = strings.render(4_800, &[on(74, 0.8)]);
    assert!(peak(&second[..960]) > peak(&second[3_840..]) * 0.8);
    assert!(goertzel(&second, 48_000.0, hz(74)) > goertzel(&second, 48_000.0, hz(67)) * 0.5);
}

#[test]
fn a_tremolo_is_the_bow_going_back_and_forth_a_dozen_times_a_second() {
    for pitch in [60_u8, 67, 76] {
        let take = |technique: f32| {
            let mut strings = played(Model::Violin, technique);
            strings.set_param("players", 1.0);
            strings.set_param("vibrato", 0.0);
            strings.render(96_000, &[on(pitch, 0.8)])[24_000..].to_vec()
        };
        let (drawn, trembled) = (take(0.0), take(2.0));
        assert!(trembled.iter().all(|sample| sample.is_finite()));
        // A drawn bow is not still either: its speed sways through the stroke, and the
        // level by a decibel or so with it.
        assert!(swing_db(&drawn) < 3.0, "{pitch}: {} dB", swing_db(&drawn));
        assert!(
            swing_db(&trembled) > 3.5,
            "{pitch}: {} dB",
            swing_db(&trembled)
        );
        let strokes = swing_hz(&trembled);
        assert!((8..=14).contains(&strokes), "{pitch}: {strokes} a second");
        // It is the same note at much the same loudness.
        let level = level_db(&trembled) - level_db(&drawn);
        assert!(level.abs() < 6.0, "{pitch}: {level} dB");
    }
}

#[test]
fn a_harmonic_is_the_octave_of_a_string_twice_as_long() {
    for (model, technique, pitch) in [
        (Model::Guitar, 1.0, 64_u8),
        (Model::Guitar, 1.0, 76),
        (Model::ElectricGuitar, 1.0, 64),
        (Model::ElectricGuitar, 1.0, 71),
        (Model::Bass, 4.0, 52),
        (Model::Bass, 4.0, 43),
    ] {
        let plucked = played(model, 0.0).render(72_000, &[on(pitch, 0.8)]);
        let harmonic = played(model, technique).render(72_000, &[on(pitch, 0.8)]);
        // It sounds at the note that was asked for.
        let cents = peak_cents(&harmonic[9_600..48_000], 48_000.0, hz(pitch), -300..=300);
        assert!(cents.abs() < 6.0, "{model:?} {pitch}: {cents} cents");
        // The long string's own fundamental, an octave under, is gone once the finger has
        // been on it: at first it is there, and a tenth of a second on it is not.
        let under = |audio: &[f32]| {
            20.0 * (partial(audio, hz(pitch) * 0.5, 1.0) / partial(audio, hz(pitch), 1.0)).log10()
        };
        assert!(
            under(&harmonic[4_800..24_000]) < -30.0,
            "{model:?} {pitch}: the octave under at {} dB",
            under(&harmonic[4_800..24_000])
        );
        // A longer string rings longer, and with less above the note than a fretted one.
        let fall =
            |audio: &[f32]| level_db(&audio[4_800..9_600]) - level_db(&audio[62_400..67_200]);
        assert!(
            fall(&harmonic) < fall(&plucked) - 0.5,
            "{model:?} {pitch}: fell {} dB against {}",
            fall(&harmonic),
            fall(&plucked)
        );
        let top = |audio: &[f32]| {
            let upper: f64 = (3..=8)
                .map(|n| partial(&audio[4_800..24_000], hz(pitch), f64::from(n)))
                .sum();
            20.0 * (upper / partial(&audio[4_800..24_000], hz(pitch), 1.0)).log10()
        };
        assert!(
            top(&harmonic) < top(&plucked) - 1.0,
            "{model:?} {pitch}: top {} dB against {}",
            top(&harmonic),
            top(&plucked)
        );
    }
}

#[test]
fn a_fluttered_tongue_rolls_two_dozen_times_a_second_and_the_note_stays_where_it_was() {
    for (model, pitch) in [
        (Model::Clarinet, 69_u8),
        (Model::Clarinet, 81),
        (Model::TinWhistle, 86),
        (Model::TinWhistle, 93),
        // A brass note's buzz is a train of sharp puffs, and five milliseconds of it are as
        // loud as the puffs they hold: G4 and G5 put a whole number of them in each.
        (Model::Brass, 67),
        (Model::Brass, 79),
    ] {
        let take = |technique: f32| {
            let mut wind = played(model, technique);
            wind.set_param("vibrato", 0.0);
            wind.render(72_000, &[on(pitch, 0.8)])[24_000..].to_vec()
        };
        let (plain, fluttered) = (take(0.0), take(1.0));
        assert!(
            swing_db(&plain) < 1.0,
            "{model:?} {pitch}: {}",
            swing_db(&plain)
        );
        assert!(
            swing_db(&fluttered) > 2.0,
            "{model:?} {pitch}: swings {} dB",
            swing_db(&fluttered)
        );
        let cents = peak_cents(&fluttered, 48_000.0, hz(pitch), -300..=300);
        let plain_cents = peak_cents(&plain, 48_000.0, hz(pitch), -300..=300);
        assert!(
            (cents - plain_cents).abs() < 8.0,
            "{model:?} {pitch}: {cents} cents against {plain_cents}"
        );
        // The roll takes some of the breath, and not most of it.
        let level = level_db(&fluttered) - level_db(&plain);
        assert!(
            (-9.0..0.5).contains(&level),
            "{model:?} {pitch}: {level} dB"
        );
        let strongest = swing_hz(&fluttered);
        assert!(
            (20..=28).contains(&strongest),
            "{model:?} {pitch}: {strongest} Hz"
        );
    }
}

#[test]
fn the_new_techniques_do_not_depend_on_the_block_size_and_allocate_nothing() {
    for (model, technique) in [
        (Model::Violin, 1.0),
        (Model::Violin, 2.0),
        (Model::Guitar, 1.0),
        (Model::ElectricGuitar, 1.0),
        (Model::Bass, 4.0),
        (Model::Clarinet, 1.0),
        (Model::Saxophone, 1.0),
        (Model::Saxophone, 2.0),
        (Model::Bagpipe, 1.0),
        (Model::Bagpipe, 2.0),
        (Model::TinWhistle, 1.0),
        (Model::Shakuhachi, 1.0),
        (Model::Shakuhachi, 2.0),
        (Model::Ocarina, 1.0),
        (Model::Ocarina, 2.0),
        (Model::Brass, 1.0),
    ] {
        let pitch = home(model);
        let events = [
            NoteEvent::note_on(73, pitch, 0.8),
            NoteEvent::note_on(1_301, pitch + 4, 0.5),
            NoteEvent::PitchBend {
                frame: 2_000,
                semitones: 0.5,
            },
            off(3_333, pitch),
            off(6_100, pitch + 4),
        ];
        let mut renders = Vec::new();
        for block in [64, 250, 1_024] {
            let mut instrument = Physical::new(model);
            instrument.set_param_by_key("technique", technique);
            let mut rig = Rig::new(Box::new(instrument), 48_000.0, block, 2);
            renders.push(rig.render_stereo(12_000, &events));
        }
        assert!(peak(&renders[0].0) > 0.0, "{model:?} {technique}");
        assert!(
            renders[0] == renders[1] && renders[0] == renders[2],
            "{model:?} {technique}: blocks differ"
        );

        let mut instrument = Physical::new(model);
        instrument.set_param_by_key("technique", technique);
        instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
        let mut buffer = AudioBuffer::stereo(256, 48_000.0);
        let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
        let quality = instrument.descriptor_for_key("quality").unwrap().id;
        let allocations = count_allocations(|| {
            for pitch in 30..90_u8 {
                instrument.set_param(quality, f32::from(pitch % 3));
                instrument.process(&[on(pitch, 0.9), off(200, pitch - 2)], &mut buffer, &ctx);
            }
            instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
            instrument.reset();
        });
        assert_eq!(allocations, 0, "{model:?} {technique}");
    }
}

#[test]
fn a_reeds_breath_stays_under_its_tone_and_a_soft_note_speaks_without_a_hiss_or_an_accent() {
    use crate::test_support::band_amplitude;
    // Between the harmonics, well above where a clarinet's own have faded: what is there
    // is the breath. An even hiss stood ten decibels and more over this.
    for (pitch, velocity) in [(69_u8, 0.65_f32), (57, 0.35), (53, 0.05), (74, 0.95)] {
        let mut reed = rig(Model::Clarinet, 48_000.0);
        let audio = reed.render(96_000, &[on(pitch, velocity)]);
        let settled = &audio[48_000..];
        let tone = goertzel(settled, 48_000.0, hz(pitch));
        let breath = 20.0 * (band_amplitude(settled, 48_000.0, 7_000.0) / tone).log10();
        assert!(
            breath < -72.0,
            "{pitch} at {velocity}: breath at {breath} dB"
        );
        // Even the softest note has all but spoken three tenths of a second in, and none
        // begins louder than it goes on.
        let held = level_db(settled);
        let early = level_db(&audio[14_400..19_200]);
        assert!(
            early > held - 6.0,
            "{pitch} at {velocity}: {early} dB, then {held}"
        );
        let loudest = audio[..48_000]
            .chunks(4_800)
            .map(level_db)
            .fold(f64::MIN, f64::max);
        assert!(
            loudest < held + 2.5,
            "{pitch} at {velocity}: began {loudest} dB, held {held}"
        );
    }
}

#[test]
fn a_grands_lowest_strings_keep_their_top() {
    use crate::test_support::band_amplitude;
    // Ninety-six partials of the lowest C end at 3.1 kHz. A wound string does not, and its
    // hammer strikes one string, which leaves room for half as many partials again.
    let mut piano = whole(Model::Piano);
    let audio = piano.render(24_000, &[on(24, 0.9)]);
    let blow = &audio[480..9_600];
    let (under, over) = (
        band_amplitude(blow, 48_000.0, 2_500.0),
        band_amplitude(blow, 48_000.0, 4_200.0),
    );
    let top = 20.0 * (over / under).log10();
    assert!(top > -20.0, "above the old last partial: {top} dB");
    // And the bass is voiced brighter than it was: G1's blow has its share of two to four
    // kilohertz, where a recorded grand's has a good deal.
    piano.instrument.reset();
    let audio = piano.render(24_000, &[on(31, 0.9)]);
    let blow = &audio[480..4_800];
    let bright = 20.0
        * (band_amplitude(blow, 48_000.0, 2_800.0) / band_amplitude(blow, 48_000.0, 400.0)).log10();
    assert!(bright > -31.0, "G1's blow from 2 to 4 kHz: {bright} dB");
}

#[test]
fn a_soft_breath_still_sounds_its_note_under_a_rolled_tongue() {
    // A soft breath has little over what the note needs, and a tongue that took the pressure
    // as far under as it does a loud one's left only the breath: a fifth of the level.
    for pitch in [50_u8, 62, 74, 86] {
        let take = |technique: f32| {
            let mut clarinet = played(Model::Clarinet, technique);
            clarinet.set_param("vibrato", 0.0);
            clarinet.render(72_000, &[on(pitch, 0.15)])[36_000..].to_vec()
        };
        let (plain, fluttered) = (take(0.0), take(1.0));
        let level = level_db(&fluttered) - level_db(&plain);
        assert!((-10.0..0.5).contains(&level), "{pitch}: {level} dB");
        let cents = peak_cents(&fluttered, 48_000.0, hz(pitch), -300..=300);
        assert!(cents.abs() < 5.0, "{pitch}: {cents} cents");
    }
}

#[test]
fn the_winds_stay_on_the_note_however_hard_they_are_blown() {
    // A reed blown hard is shut for part of every period and went eight cents sharp; a
    // whistle's pipe was a little long for its top notes, and they were four cents flat.
    for (model, pitches) in [
        (Model::Clarinet, [50_u8, 62, 74, 86]),
        (Model::Saxophone, [49, 60, 72, 80]),
        (Model::Bagpipe, [55, 62, 74, 88]),
        (Model::TinWhistle, [62, 74, 86, 105]),
        (Model::Shakuhachi, [50, 62, 74, 91]),
        (Model::Ocarina, [48, 62, 79, 96]),
        (Model::Brass, [55, 64, 72, 82]),
    ] {
        for pressure in [0.2, 0.5, 0.9] {
            for pitch in pitches {
                let mut wind = rig(model, 48_000.0);
                wind.set_param("vibrato", 0.0);
                wind.set_param("pressure", pressure);
                let audio = wind.render(60_000, &[on(pitch, 0.9)]);
                let cents = peak_cents(&audio[24_000..], 48_000.0, hz(pitch), -150..=150);
                assert!(
                    cents.abs() < 2.5,
                    "{model:?} {pitch} at pressure {pressure}: {cents} cents"
                );
            }
        }
    }
}

#[test]
fn a_harmonic_is_evened_against_the_note_that_is_heard() {
    // The hand learns which notes the box favours from what it hears, and a harmonic is
    // heard an octave over the string it is played on. Evened against the string's own note,
    // one harmonic stood seven decibels under the two beside it.
    let level = |pitch: u8| {
        let mut guitar = played(Model::Guitar, 1.0);
        level_db(&guitar.render(48_000, &[on(pitch, 0.6)]))
    };
    let levels: Vec<f64> = (52_u8..=84).map(level).collect();
    for (index, pitch) in (53_u8..=83).enumerate() {
        let apart = levels[index + 1] - (levels[index] + levels[index + 2]) / 2.0;
        assert!(
            apart.abs() < 6.0,
            "{pitch}: {apart:+.1} dB from its neighbours"
        );
    }
}

#[test]
fn a_bow_asked_nearer_the_bridge_than_the_string_holds_leans_and_stays_on_the_note() {
    // Three times nearer the bridge than a bow is usually drawn, no force this string takes
    // holds Helmholtz's motion: drawn there, these notes were 7 to 48 cents flat and hoarse.
    // The bow goes as near as the string holds and leans for the rest.
    let near = |position: f32, brightness: Option<f32>, pitch: u8| {
        let mut violin = rig(Model::Violin, 48_000.0);
        violin.set_param("players", 1.0);
        violin.set_param("vibrato", 0.0);
        violin.set_param("position", position);
        let mut events = vec![on(pitch, 0.6)];
        if let Some(value) = brightness {
            events.insert(0, controller(0, 74, value));
        }
        violin.render(84_000, &events)[36_000..].to_vec()
    };
    for pitch in [38_u8, 46, 57, 62, 64, 66, 76] {
        let usual = near(0.09, None, pitch);
        let cents = peak_cents(&usual, 48_000.0, hz(pitch), -600..=600);
        assert!(
            cents.abs() < 5.0,
            "{pitch} at the usual place: {cents} cents"
        );
        // The bow moved by the control, and by controller 74 from where it usually is.
        for (position, brightness) in [(0.03, None), (0.05, None), (0.09, Some(1.0))] {
            let audio = near(position, brightness, pitch);
            let cents = peak_cents(&audio, 48_000.0, hz(pitch), -600..=600);
            assert!(
                cents.abs() < 8.0,
                "{pitch} at {position} ({brightness:?}): {cents} cents"
            );
            // Heard as evenly as a bow in its usual place, which is where it is.
            let level = level_db(&audio) - level_db(&usual);
            assert!(
                level.abs() < 3.0,
                "{pitch} at {position} ({brightness:?}): {level:+.1} dB"
            );
        }
    }
}

/// The brass instruments, each across its own range: (instrument, lowest, highest).
const BRASS: [(f32, u8, u8); 4] = [(0.0, 55, 82), (1.0, 36, 77), (2.0, 40, 72), (3.0, 28, 62)];

fn brass(instrument: f32) -> Rig {
    let mut rig = rig(Model::Brass, 48_000.0);
    rig.set_param("instrument", instrument);
    rig
}

/// Where the weight of the first sixteen harmonics of `samples` lies, as a harmonic number.
fn harmonic_centroid(samples: &[f32], fundamental: f64) -> f64 {
    let (mut weighted, mut total) = (0.0, 0.0);
    for n in 1..=16 {
        let power = windowed(samples, 48_000.0, fundamental * f64::from(n)).powi(2);
        weighted += f64::from(n) * power;
        total += power;
    }
    weighted / total.max(1.0e-30)
}

#[test]
fn every_brass_instrument_speaks_in_tune_across_its_range_at_every_dynamic() {
    for (instrument, low, high) in BRASS {
        for pitch in (low..=high).step_by(3) {
            for velocity in [0.2_f32, 0.6, 1.0] {
                let mut horn = brass(instrument);
                let audio = horn.render(48_000, &[on(pitch, velocity)]);
                let steady = &audio[19_200..45_600];
                assert!(
                    level_db(steady) > -70.0,
                    "instrument {instrument} MIDI {pitch} at {velocity} does not speak"
                );
                let cents = peak_cents(steady, 48_000.0, hz(pitch), -300..=300);
                assert!(
                    cents.abs() < 5.0,
                    "instrument {instrument} MIDI {pitch} at {velocity}: {cents} cents"
                );
            }
        }
    }
}

#[test]
fn a_soft_brass_note_keeps_sounding_as_long_as_it_is_held() {
    // A second of a note that is dying still sounds: the buzz lives off the push it was
    // started with. Between them, the notes the threshold is highest on: the horn's D3 and
    // the notes over it, and the trombone's and the trumpet's, where the bell stops closing.
    for (instrument, low, high) in BRASS {
        for pitch in (low..=high).step_by(3) {
            for velocity in [0.01_f32, 0.2] {
                let mut horn = brass(instrument);
                let audio = horn.render(288_000, &[on(pitch, velocity)]);
                let (early, late) = (
                    level_db(&audio[48_000..96_000]),
                    level_db(&audio[240_000..]),
                );
                assert!(
                    late > -70.0 && (late - early).abs() < 1.0,
                    "instrument {instrument} MIDI {pitch} at {velocity}: {early} dB, then {late}"
                );
            }
        }
    }
}

#[test]
fn louder_brass_is_brighter_and_within_a_players_range_of_level() {
    // A *fortissimo* reaches the bell steeper than a *pianissimo* leaves the lips: its upper
    // harmonics are stronger, not only its level. And a player's dynamics span ten to twenty
    // decibels or so, as the Iowa players' do.
    // Each on a note of its own recordings' range.
    for (instrument, pitch) in [(0.0, 66), (1.0, 66), (2.0, 54), (3.0, 42)] {
        let take = |velocity: f32| {
            let mut horn = brass(instrument);
            horn.render(48_000, &[on(pitch, velocity)])[19_200..45_600].to_vec()
        };
        let (soft, loud) = (take(0.25), take(1.0));
        let span = level_db(&loud) - level_db(&soft);
        assert!(
            (10.0..30.0).contains(&span),
            "instrument {instrument}: {span} dB from pp to ff"
        );
        let (dull, bright) = (
            harmonic_centroid(&soft, hz(pitch)),
            harmonic_centroid(&loud, hz(pitch)),
        );
        // The recordings brighten more than this from *pianissimo* to *fortissimo* on the
        // horn and the trombone (by half and by more than double); the model holds the
        // direction, not yet the whole of it.
        assert!(
            bright > dull * 1.05,
            "instrument {instrument}: centroid {dull} at pp, {bright} at ff"
        );
    }
}

#[test]
fn a_brass_note_speaks_within_a_tenth_of_a_second() {
    for (instrument, low, high) in BRASS {
        for pitch in [low, (low + high) / 2, high] {
            let mut horn = brass(instrument);
            let audio = horn.render(48_000, &[on(pitch, 0.6)]);
            let settled = rms(&audio[24_000..43_200]);
            let reached = audio
                .chunks(240)
                .position(|chunk| rms(chunk) > settled * 0.5)
                .map_or(f32::INFINITY, |chunk| chunk as f32 * 5.0);
            assert!(
                reached < 100.0,
                "instrument {instrument} MIDI {pitch}: half its level after {reached} ms"
            );
        }
    }
}

#[test]
fn brass_radiation_balances_the_partials_across_registers() {
    // Ratios of partial amplitudes on steady Iowa MIS calibration notes.
    // Compare with a neighbouring strong partial where the fundamental is weak.
    let ratio = |instrument, pitch, velocity, a: f64, b: f64| {
        let mut player = brass(instrument);
        let audio = player.render(40_800, &[on(pitch, velocity)]);
        let body = &audio[14_400..38_400];
        let f = hz(pitch);
        windowed(body, 48_000.0, a * f) / windowed(body, 48_000.0, b * f)
    };
    let trumpet = ratio(0.0, 68, 0.3, 3.0, 2.0);
    assert!((0.95..1.4).contains(&trumpet), "trumpet: {trumpet}");
    let horn = ratio(1.0, 66, 0.65, 8.0, 1.0);
    assert!((0.001..0.007).contains(&horn), "horn: {horn}");
    let trombone = ratio(2.0, 50, 0.3, 5.0, 2.0);
    assert!((0.6..1.2).contains(&trombone), "trombone: {trombone}");
    let tuba = ratio(3.0, 36, 1.0, 1.0, 6.0);
    assert!((0.04..0.1).contains(&tuba), "tuba: {tuba}");
}

#[test]
fn the_brass_instruments_sound_unlike_one_another_on_the_same_note() {
    // On the one note they share, the horn's hand and wide bell leave it the darkest and the
    // trumpet's small bright bell the brightest.
    let centroid = |instrument: f32| {
        let mut horn = brass(instrument);
        let audio = horn.render(48_000, &[on(55, 0.8)]);
        harmonic_centroid(&audio[19_200..45_600], hz(55))
    };
    let (trumpet, horn, trombone) = (centroid(0.0), centroid(1.0), centroid(2.0));
    assert!(
        horn < trombone && trombone < trumpet,
        "horn {horn}, trombone {trombone}, trumpet {trumpet}"
    );
}

/// The woodwinds that are not the default of their model, each across its own range:
/// (model, instrument, lowest, highest).
const WOODWINDS: [(Model, f32, u8, u8); 5] = [
    (Model::TinWhistle, 1.0, 60, 96),
    (Model::TinWhistle, 2.0, 74, 105),
    (Model::Clarinet, 1.0, 58, 91),
    (Model::Clarinet, 2.0, 52, 81),
    (Model::Clarinet, 3.0, 34, 75),
];

fn woodwind(model: Model, instrument: f32) -> Rig {
    let mut rig = rig(model, 48_000.0);
    rig.set_param("instrument", instrument);
    rig
}

#[test]
fn flute_and_piccolo_have_distinct_registers() {
    let partial = |instrument, pitch, velocity, number: f64| {
        let mut player = woodwind(Model::TinWhistle, instrument);
        let audio = player.render(38_400, &[on(pitch, velocity)]);
        let body = &audio[14_400..];
        let f = hz(pitch);
        goertzel(body, 48_000.0, number * f) / goertzel(body, 48_000.0, f)
    };
    // The low flute octave blooms with pressure, while a softly played
    // high flute loses its third partial. The piccolo has a weaker octave.
    let soft = partial(1.0, 65, 0.3, 2.0);
    let loud = partial(1.0, 65, 1.0, 2.0);
    assert!(loud > 0.5 && loud > 2.0 * soft, "{soft} to {loud}");
    let high = partial(1.0, 86, 0.3, 3.0);
    assert!(high < 0.06, "{high}");
    let piccolo = partial(2.0, 91, 0.65, 2.0);
    assert!(
        piccolo < 0.06 && piccolo < 0.6 * partial(1.0, 91, 0.65, 2.0),
        "{piccolo}"
    );
}

#[test]
fn every_flute_and_double_reed_speaks_in_tune_across_its_range_at_every_dynamic() {
    for (model, instrument, low, high) in WOODWINDS {
        for pitch in (low..=high).step_by(4) {
            for velocity in [0.2_f32, 0.6, 1.0] {
                let mut player = woodwind(model, instrument);
                let audio = player.render(48_000, &[on(pitch, velocity)]);
                let steady = &audio[19_200..45_600];
                assert!(
                    level_db(steady) > -70.0,
                    "{model:?} {instrument} MIDI {pitch} at {velocity} does not speak"
                );
                let cents = peak_cents(steady, 48_000.0, hz(pitch), -300..=300);
                assert!(
                    cents.abs() < 5.0,
                    "{model:?} {instrument} MIDI {pitch} at {velocity}: {cents} cents"
                );
            }
        }
    }
}

#[test]
fn reed_radiation_preserves_each_instruments_characteristic_partials() {
    let relative = |instrument, pitch, harmonic: f64| {
        let mut player = woodwind(Model::Clarinet, instrument);
        let audio = player.render(40_800, &[on(pitch, 0.65)]);
        let body = &audio[14_400..38_400];
        let f = hz(pitch);
        let cents = peak_cents(body, 48_000.0, f, -100..=100);
        let tuned = f * (cents / 1200.0).exp2();
        goertzel(body, 48_000.0, tuned * harmonic) / goertzel(body, 48_000.0, tuned)
    };
    // A weak octave in the chalumeau register, then the principal
    // formants of the oboe, cor anglais and bassoon respectively.
    let octave = relative(0.0, 60, 2.0);
    assert!(octave < 0.05, "clarinet: {octave}");
    let oboe = relative(1.0, 69, 3.0);
    assert!(oboe > 1.5, "oboe: {oboe}");
    let cor = relative(2.0, 59, 4.0);
    assert!(cor > 0.7, "cor anglais: {cor}");
    let bassoon = relative(3.0, 53, 3.0);
    assert!(bassoon > 2.0, "bassoon: {bassoon}");
}

#[test]
fn a_double_reed_is_played_soft_with_the_lips_and_loud_by_letting_the_reed_open() {
    // A cone jumps straight to a wave that shuts the reed every period, whatever the breath;
    // its dynamics are the lips', and they still span what a player's do.
    for (instrument, pitch) in [(1.0, 67), (2.0, 60), (3.0, 46)] {
        let take = |velocity: f32| {
            let mut player = woodwind(Model::Clarinet, instrument);
            player.render(48_000, &[on(pitch, velocity)])[19_200..45_600].to_vec()
        };
        let span = level_db(&take(1.0)) - level_db(&take(0.2));
        assert!(
            (8.0..30.0).contains(&span),
            "instrument {instrument}: {span} dB from pp to ff"
        );
    }
}

#[test]
fn a_cone_sounds_every_harmonic_and_a_cylinder_mostly_the_odd_ones() {
    let evenness = |instrument: f32, pitch: u8| {
        let mut player = woodwind(Model::Clarinet, instrument);
        let audio = player.render(48_000, &[on(pitch, 0.7)]);
        let steady = &audio[19_200..45_600];
        let at = |n: u32| windowed(steady, 48_000.0, hz(pitch) * f64::from(n));
        // The second harmonic against its neighbours.
        at(2) / (at(1) * at(3)).sqrt().max(1.0e-12)
    };
    let (clarinet, oboe) = (evenness(0.0, 55), evenness(1.0, 62));
    assert!(clarinet < 0.3, "the clarinet's second harmonic: {clarinet}");
    assert!(oboe > 0.5, "the oboe's second harmonic: {oboe}");
}

#[test]
fn a_harp_and_a_timpano_ring_on_after_the_key_is_let_go() {
    // Played short or held, a note a second on is where it would have been: the hand that
    // stops it is the Release control's, and it rests off the strings and the head.
    for model in [Model::Harp, Model::Timpani] {
        let pitch = if model == Model::Harp { 60 } else { 45 };
        let later = |events: &[NoteEvent]| {
            let mut player = rig(model, 48_000.0);
            level_db(&player.render(96_000, events)[48_000..57_600])
        };
        let (short, held) = (
            later(&[on(pitch, 0.8), off(2_400, pitch)]),
            later(&[on(pitch, 0.8)]),
        );
        assert!(
            (short - held).abs() < 0.5,
            "{model:?}: {short} dB played short, {held} dB held"
        );
        // Turned down, the control stops it.
        let mut player = rig(model, 48_000.0);
        player.set_param("release", 0.2);
        let stopped =
            level_db(&player.render(96_000, &[on(pitch, 0.8), off(2_400, pitch)])[48_000..57_600]);
        assert!(
            held - stopped > 20.0,
            "{model:?}: {stopped} dB stopped against {held}"
        );
    }
}

#[test]
fn the_bass_timpano_keeps_its_note_and_a_soft_stroke_favours_it() {
    let ratio = |velocity, start, end| {
        let mut drum = rig(Model::Timpani, 48_000.0);
        let audio = drum.render(120_000, &[on(41, velocity)]);
        let partial = |multiple| windowed(&audio[start..end], 48_000.0, hz(41) * multiple);
        partial(1.0) / partial(1.5)
    };
    let late = ratio(0.85, 72_000, 120_000);
    assert!(late > 1.0, "late note/fifth {late}");
    let soft = ratio(0.4, 7200, 24000);
    let loud = ratio(0.85, 7200, 24000);
    assert!(soft > loud * 2.0, "soft {soft}, loud {loud}");
}

#[test]
fn a_timpanos_fifth_rings_on_after_its_note() {
    let mut drum = rig(Model::Timpani, 48_000.0);
    let audio = drum.render(144_000, &[on(50, 0.8)]);
    let at = |span: &[f32], ratio: f64| windowed(span, 48_000.0, hz(50) * ratio);
    // Struck, the note and the fifth over it sound together, the octave under both.
    let early = &audio[2_400..24_000];
    let (note, fifth, octave) = (at(early, 1.0), at(early, 1.5), at(early, 1.99));
    assert!(
        note > 0.3 * fifth && fifth > octave,
        "{note} {fifth} {octave}"
    );
    // Two seconds on, the fifth is what is left.
    let late = &audio[72_000..120_000];
    let (note, fifth) = (at(late, 1.0), at(late, 1.5));
    assert!(fifth > 3.0 * note, "{note} under a fifth of {fifth}");
}

#[test]
fn a_timpanos_modes_ring_in_two_orientations_and_beat() {
    // An even head would ring each mode as one steady partial; this one's beat, so its
    // level at the fifth wanders over a few hundred milliseconds instead of falling smoothly.
    let mut drum = rig(Model::Timpani, 48_000.0);
    let audio = drum.render(144_000, &[on(50, 0.8)]);
    let levels: Vec<f64> = (0..20)
        .map(|k| {
            let start = 24_000 + k * 4_800;
            20.0 * windowed(&audio[start..start + 4_800], 48_000.0, hz(50) * 1.5).log10()
        })
        .collect();
    let steps: Vec<f64> = levels.windows(2).map(|w| w[1] - w[0]).collect();
    // A smooth decay would step down by the same amount every time.
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    let spread =
        (steps.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / steps.len() as f64).sqrt();
    assert!(spread > 0.3, "steps of {steps:?}");
}

#[test]
fn a_timpani_roll_keeps_the_mallet_sound_between_strokes() {
    let mut drum = rig(Model::Timpani, 48_000.0);
    drum.set_param("technique", 1.0);
    let audio = drum.render(96_000, &[on(45, 0.7)]);
    // A second difference rejects the pitched body. Measure the fluctuation of
    // the remaining contact sound over five-millisecond windows.
    let high: Vec<_> = audio[24_000..]
        .windows(3)
        .map(|x| x[0] - 2.0 * x[1] + x[2])
        .collect();
    let mut levels: Vec<_> = high
        .as_chunks::<240>()
        .0
        .iter()
        .map(|chunk| level_db(chunk))
        .collect();
    levels.sort_by(f64::total_cmp);
    let span = levels[levels.len() * 9 / 10] - levels[levels.len() / 10];
    assert!((2.0..14.0).contains(&span), "contact range {span} dB");
}

#[test]
fn a_held_timpani_roll_keeps_striking_and_stops_when_let_go() {
    let mut drum = rig(Model::Timpani, 48_000.0);
    drum.set_param("technique", 1.0);
    let audio = drum.render(144_000, &[on(45, 0.7), off(96_000, 45)]);
    // Two seconds in, a single stroke would have fallen by most of its level; the roll has not.
    let start = level_db(&audio[2_400..12_000]);
    let held = level_db(&audio[86_400..96_000]);
    assert!(
        start - held < 6.0,
        "{start} dB at the start, {held} dB held"
    );
    // Let go, the strokes stop and the head rings down.
    let after = level_db(&audio[134_400..144_000]);
    assert!(held - after > 3.0, "{held} dB held, {after} dB after");
}

/// Where `audio` is more than `depth` decibels under its own middle level, read a
/// hundredth of a second at a time: the middle of each stretch and how long it is, in seconds.
fn dips(audio: &[f32], depth: f64) -> Vec<(f64, f64)> {
    let levels: Vec<f64> = audio.chunks(480).map(level_db).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = sorted[sorted.len() / 2] - depth;
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (at, level) in levels.iter().enumerate() {
        if *level < floor {
            match found.last_mut() {
                Some((_, end)) if at - *end <= 10 => *end = at + 1,
                _ => found.push((at, at + 1)),
            }
        }
    }
    found
        .into_iter()
        .map(|(start, end)| ((start + end) as f64 / 200.0, (end - start) as f64 / 100.0))
        .collect()
}

#[test]
fn a_bow_is_turned_round_at_its_end_and_the_turn_is_not_a_rest() {
    let turns = |changes: f32| {
        let mut violin = rig(Model::Violin, 48_000.0);
        violin.set_param("instrument", 1.0);
        violin.set_param("bow_changes", changes);
        let audio = violin.render(48_000 * 12, &[on(69, 1.0)]);
        // A turn dips for a few hundredths of a second under the level around it, read two
        // hundred times a second; a bow wandering along the string moves that level itself,
        // over seconds.
        let levels: Vec<f64> = audio[24_000..].chunks(240).map(level_db).collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for (at, level) in levels.iter().enumerate() {
            let around =
                median(levels[at.saturating_sub(100)..(at + 100).min(levels.len())].to_vec());
            if *level < around - 1.5 {
                match found.last_mut() {
                    Some((_, end)) if at - *end <= 20 => *end = at + 1,
                    _ => found.push((at, at + 1)),
                }
            }
        }
        found
            .into_iter()
            .map(|(start, end)| ((start + end) as f64 / 400.0, (end - start) as f64 / 200.0))
            .collect::<Vec<_>>()
    };
    assert_eq!(turns(0.0), [], "an endless bow has nothing to turn");
    let turned = turns(1.0);
    assert!((3..=5).contains(&turned.len()), "{turned:?}");
    for (at, long) in &turned {
        assert!(*long < 0.15, "a turn at {at} s lasts {long} s");
    }
}

#[test]
fn the_string_is_back_on_its_note_after_every_turn_of_the_bow() {
    for (pitch, velocity) in [(40, 0.9), (55, 0.3), (69, 0.7), (93, 0.9)] {
        for rate in [44_100.0, 96_000.0] {
            let mut strings = rig(Model::Violin, rate);
            let audio = strings.render((rate * 12.0) as usize, &[on(pitch, velocity)]);
            let second = |n: usize| &audio[(rate * n as f64) as usize..][..rate as usize];
            let steady = level_db(second(1));
            for n in 2..12 {
                let level = level_db(second(n));
                assert!(
                    (level - steady).abs() < 2.5,
                    "MIDI {pitch} at {rate}: {} dB off in second {n}",
                    level - steady
                );
            }
            let cents = peak_cents(second(11), rate, hz(pitch), -300..=300);
            assert!(cents.abs() < 8.0, "MIDI {pitch} at {rate}: {cents} cents");
        }
    }
}

/// A brass instrument whose players have to breathe, holding one note for `seconds`.
fn held_breath(instrument: f32, pitch: u8, velocity: f32, lungs: f32, seconds: usize) -> Vec<f32> {
    let mut horn = brass(instrument);
    horn.set_param("breathing", 1.0);
    horn.set_param("lung_capacity", lungs);
    horn.render(48_000 * seconds, &[on(pitch, velocity)])
}

#[test]
fn brass_runs_out_of_breath_sooner_the_louder_and_the_wider_it_is_and_starts_again() {
    let first = |instrument: f32, pitch: u8, velocity: f32, lungs: f32| {
        let audio = held_breath(instrument, pitch, velocity, lungs, 30);
        // After the tongue has started the note.
        let mut breaths = dips(&audio, 20.0);
        breaths.retain(|(at, _)| *at > 0.5);
        for (at, long) in &breaths {
            assert!(
                (0.2..0.8).contains(long),
                "instrument {instrument}: a breath at {at} s lasts {long} s"
            );
        }
        breaths.first().map(|(at, _)| *at)
    };
    let trumpet = first(0.0, 70, 1.0, 4.0).expect("a fortissimo trumpet breathes");
    let tuba = first(3.0, 41, 1.0, 4.0).expect("a fortissimo tuba breathes");
    assert!((7.0..13.0).contains(&trumpet), "trumpet: {trumpet} s");
    assert!((3.0..6.0).contains(&tuba), "tuba: {tuba} s");
    let quiet = first(0.0, 70, 0.5, 4.0);
    assert!(
        quiet.is_none_or(|at| at > 2.0 * trumpet),
        "softer: {quiet:?}"
    );
    let small = first(0.0, 70, 1.0, 2.0).expect("a small chest breathes");
    assert!(
        (small - 0.5 * trumpet).abs() < 1.0,
        "half the air lasts {small} s of {trumpet}"
    );
}

#[test]
fn nobody_has_to_breathe_unless_they_are_told_to_and_a_note_after_a_breath_is_in_tune() {
    let mut trumpet = brass(0.0);
    let endless = trumpet.render(48_000 * 20, &[on(70, 1.0)]);
    assert_eq!(dips(&endless[9_600..], 6.0), []);
    let audio = held_breath(0.0, 70, 1.0, 4.0, 20);
    let (at, long) = dips(&audio, 20.0)
        .into_iter()
        .find(|(at, _)| *at > 0.5)
        .expect("a breath");
    let again = (48_000.0 * (at + 0.5 * long + 0.4)) as usize;
    let after = &audio[again..again + 48_000];
    assert!((level_db(after) - level_db(&endless[48_000..96_000])).abs() < 1.0);
    let cents = peak_cents(after, 48_000.0, hz(70), -300..=300);
    assert!(cents.abs() < 5.0, "{cents} cents");
}

#[test]
fn a_rest_is_a_breath_and_a_tongued_gap_is_not() {
    // Two notes that together are longer than a chest lasts, with a gap between them.
    let last = |gap: u32| {
        let mut trumpet = brass(0.0);
        trumpet.set_param("breathing", 1.0);
        let off_at = 48_000 * 7;
        let events = [
            on(70, 1.0),
            off(off_at, 70),
            NoteEvent::note_on(off_at + gap, 72, 1.0),
        ];
        let audio = trumpet.render(48_000 * 16, &events);
        let from = (off_at + gap) as usize;
        dips(&audio[from + 9_600..], 20.0)
            .first()
            .map_or(9.0, |(at, _)| *at)
    };
    let (tongued, rested) = (last(2_400), last(48_000));
    assert!(tongued < 4.0, "after a tongued gap: {tongued} s");
    assert!(rested > 7.0, "after a second's rest: {rested} s");
}

#[test]
fn bows_and_breath_do_not_depend_on_the_block_size_and_allocate_nothing() {
    for (model, params) in [
        (Model::Violin, [("players", 3.0), ("bow_speed", 1.0)]),
        (Model::Brass, [("breathing", 1.0), ("lung_capacity", 1.0)]),
        (
            Model::Clarinet,
            [("breathing", 1.0), ("lung_capacity", 1.0)],
        ),
        (
            Model::Saxophone,
            [("breathing", 1.0), ("lung_capacity", 1.0)],
        ),
        (Model::Bagpipe, [("breathing", 1.0), ("instrument", 1.0)]),
        (
            Model::TinWhistle,
            [("breathing", 1.0), ("lung_capacity", 1.0)],
        ),
        (
            Model::Shakuhachi,
            [("breathing", 1.0), ("lung_capacity", 1.0)],
        ),
        (Model::Ocarina, [("breathing", 1.0), ("lung_capacity", 1.0)]),
    ] {
        let build = || {
            let mut instrument = Physical::new(model);
            instrument.set_param_by_key("legato", 1.0);
            for (key, value) in params {
                instrument.set_param_by_key(key, value);
            }
            instrument
        };
        let events = [
            NoteEvent::note_on(73, 60, 1.0),
            NoteEvent::note_on(90, 64, 1.0),
            off(150_000, 64),
            NoteEvent::note_on(160_007, 62, 0.8),
            off(170_000, 60),
        ];
        let mut renders = Vec::new();
        for block in [64, 250, 1_024] {
            let mut rig = Rig::new(Box::new(build()), 48_000.0, block, 2);
            renders.push(rig.render_stereo(48_000 * 5, &events));
        }
        assert!(peak(&renders[0].0) > 0.0, "{model:?}");
        assert!(
            renders[0] == renders[1] && renders[0] == renders[2],
            "{model:?}: blocks differ"
        );

        let mut instrument = build();
        instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
        let mut buffer = AudioBuffer::stereo(256, 48_000.0);
        let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
        let allocations = count_allocations(|| {
            for block in 0..900_u32 {
                let pitch = 50 + (block / 300) as u8 * 4;
                match block % 300 {
                    0 => instrument.process(&[on(pitch, 1.0)], &mut buffer, &ctx),
                    290 => instrument.process(&[off(10, pitch)], &mut buffer, &ctx),
                    _ => instrument.process(&[], &mut buffer, &ctx),
                }
            }
            instrument.reset();
        });
        assert_eq!(allocations, 0, "{model:?}");
    }
}

#[test]
fn a_leap_out_of_a_slurs_reach_is_played_afresh_and_one_within_it_is_not() {
    for (model, reach) in [
        (Model::Violin, 7_u8),
        (Model::Erhu, 12),
        (Model::Clarinet, 19),
        (Model::Saxophone, 15),
        (Model::Bagpipe, 12),
        (Model::TinWhistle, 12),
        (Model::Shakuhachi, 12),
        (Model::Ocarina, 12),
        (Model::Brass, 12),
    ] {
        let low = home(model) - 5;
        // Just after the second key goes down, a note played afresh has the one before it still
        // dying away beside it.
        let voices = |leap: i16, portamento: f32| {
            let mut line = rig(model, 48_000.0);
            line.set_param("legato", 1.0);
            line.render(24_000, &[controller(0, 65, portamento), on(low, 0.8)]);
            line.render(480, &[on((i16::from(low) + leap) as u8, 0.8)]);
            line.instrument.active_voices()
        };
        let reach = i16::from(reach);
        assert_eq!(
            voices(reach, 0.0),
            1,
            "{model:?} slurs as far as it reaches"
        );
        assert_eq!(voices(reach + 1, 0.0), 2, "{model:?} leaps up");
        assert_eq!(voices(-reach - 1, 0.0), 2, "{model:?} leaps down");
        assert_eq!(
            voices(reach + 1, 1.0),
            1,
            "{model:?} slides as far as it is asked to"
        );
    }
}

#[test]
fn nothing_between_two_notes_of_a_leap_is_heard_and_the_key_under_it_is_returned_to() {
    let mut violin = rig(Model::Violin, 48_000.0);
    violin.set_param("legato", 1.0);
    let leap = {
        violin.render(24_000, &[on(62, 0.8)]);
        violin.render(24_000, &[on(81, 0.8)])
    };
    let late = &leap[12_000..];
    let cents = peak_cents(late, 48_000.0, hz(81), -300..=300);
    assert!(cents.abs() < 10.0, "{cents} cents");
    // The line is the new note's: letting it go plays the held one again, and letting that go
    // ends it.
    let back = violin.render(36_000, &[off(0, 81)]);
    let back = &back[24_000..];
    assert!(goertzel(back, 48_000.0, hz(62)) > goertzel(back, 48_000.0, hz(81)) * 3.0);
    violin.render(48_000, &[off(0, 62)]);
    assert_eq!(violin.instrument.active_voices(), 0);
    // The other way round, the low key coming up leaves the high one alone.
    violin.render(24_000, &[on(62, 0.8)]);
    violin.render(24_000, &[on(81, 0.8)]);
    let kept = violin.render(24_000, &[off(0, 62)]);
    assert!(rms(&kept[12_000..]) > 1.0e-3);
    violin.render(48_000, &[off(0, 81)]);
    assert_eq!(violin.instrument.active_voices(), 0);
}

#[test]
fn woodwind_players_run_out_of_breath_and_start_again_in_tune() {
    for (model, instrument, pitch, lasts) in [
        (Model::Clarinet, 0.0, 62, 10.0..25.0),
        (Model::Clarinet, 3.0, 46, 12.0..28.0),
        (Model::TinWhistle, 1.0, 72, 5.0..12.0),
        (Model::TinWhistle, 2.0, 86, 8.0..18.0),
    ] {
        let mut wind = woodwind(model, instrument);
        let endless = wind.render(48_000 * 32, &[on(pitch, 1.0)]);
        assert_eq!(dips(&endless[48_000..], 10.0), [], "{model:?} {instrument}");
        let mut wind = woodwind(model, instrument);
        wind.set_param("breathing", 1.0);
        let audio = wind.render(48_000 * 32, &[on(pitch, 1.0)]);
        let (at, long) = dips(&audio, 18.0)
            .into_iter()
            .find(|(at, _)| *at > 1.0)
            .expect("a breath");
        assert!(lasts.contains(&at), "{model:?} {instrument}: {at} s");
        assert!(
            (0.2..0.8).contains(&long),
            "{model:?} {instrument}: {long} s"
        );
        let from = (48_000.0 * (at + 0.5 * long + 0.6)) as usize;
        let after = &audio[from..from + 48_000];
        let cents = peak_cents(after, 48_000.0, hz(pitch), -300..=300);
        assert!(cents.abs() < 6.0, "{model:?} {instrument}: {cents} cents");
        let change = level_db(after) - level_db(&endless[96_000..144_000]);
        assert!(change.abs() < 2.0, "{model:?} {instrument}: {change} dB");
    }
}

#[test]
fn an_oboe_outlasts_a_flute() {
    let first = |model: Model, instrument: f32, pitch: u8| {
        let mut wind = woodwind(model, instrument);
        wind.set_param("breathing", 1.0);
        let audio = wind.render(48_000 * 40, &[on(pitch, 1.0)]);
        dips(&audio, 18.0)
            .into_iter()
            .map(|(at, _)| at)
            .find(|at| *at > 1.0)
            .expect("a breath")
    };
    let (oboe, flute) = (
        first(Model::Clarinet, 1.0, 72),
        first(Model::TinWhistle, 1.0, 72),
    );
    assert!(oboe > 3.0 * flute, "oboe {oboe} s, flute {flute} s");
}

#[test]
fn a_soft_brass_note_sounds_until_the_breath_it_stops_for() {
    // A breath on its way out that fell under what the buzz needs would leave seconds of
    // nothing before the player breathed in.
    // The breath drawn in the gap is heard, and beside a soft note it fills the gap the dips
    // are found by; without breath noise the gap is silent again.
    for (instrument, pitch) in [(0.0, 70), (1.0, 55), (2.0, 53)] {
        let mut horn = brass(instrument);
        horn.set_param("breathing", 1.0);
        horn.set_param("lung_capacity", 1.0);
        horn.set_param("breath_noise", 0.0);
        let audio = horn.render(48_000 * 30, &[on(pitch, 0.2)]);
        let mut breaths = dips(&audio, 18.0);
        breaths.retain(|(at, _)| *at > 1.0);
        assert!(
            !breaths.is_empty(),
            "instrument {instrument} never breathes"
        );
        for (at, long) in breaths {
            assert!(long < 0.8, "instrument {instrument}: {long} s at {at} s");
        }
    }
}

#[test]
fn a_low_bowed_string_reaches_the_bridge_as_a_sweep_and_not_a_click() {
    // A held note's partials around 4.5 kHz, through a band-pass an octave and a half wide: a
    // click once a period has a kurtosis in the tens there, and noise spread through the
    // period one near three.
    let impulsive = |pitch: u8| {
        let audio = rig(Model::Violin, 48_000.0).render(96_000, &[on(pitch, 0.65)]);
        let w = std::f64::consts::TAU * 4_500.0 / 48_000.0;
        let alpha = w.sin() / (2.0 * 0.7);
        let norm = 1.0 + alpha;
        let (b0, a1, a2) = (alpha / norm, -2.0 * w.cos() / norm, (1.0 - alpha) / norm);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        let top: Vec<f64> = audio
            .iter()
            .map(|sample| {
                let x = f64::from(*sample);
                let y = b0 * (x - x2) - a1 * y1 - a2 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                y
            })
            .skip(48_000)
            .collect();
        let mean = top.iter().sum::<f64>() / top.len() as f64;
        let (m2, m4) = top.iter().fold((0.0, 0.0), |(m2, m4), x| {
            let d = (x - mean).powi(2);
            (m2 + d, m4 + d * d)
        });
        let n = top.len() as f64;
        (m4 / n) / (m2 / n).powi(2)
    };
    let kurtosis: Vec<f64> = [28, 31, 36, 40].map(impulsive).to_vec();
    assert!(
        kurtosis.iter().all(|k| *k < 12.0),
        "E1, B1, C2, E2: {kurtosis:.1?}"
    );
}

#[test]
fn a_low_bowed_string_comes_right_soon_after_its_attack_and_after_each_turn_of_the_bow() {
    // Each fiftieth of a second set against the period before it, scaled to fit: what does
    // not repeat is the string not yet moving as it should. Eight seconds of a cello's C,
    // drawn hard enough to turn the bow twice, are heard for how long that lasts in all.
    let audio: Vec<f64> = rig(Model::Violin, 48_000.0)
        .render(48_000 * 8, &[on(36, 0.95)])
        .iter()
        .map(|sample| f64::from(*sample))
        .collect();
    let period = 48_000.0 / hz(36);
    let (window, reach) = (960, period as usize + 24);
    let broken = (window..audio.len() - window - reach)
        .step_by(window)
        .filter(|start| {
            let now = &audio[start + reach..start + reach + window];
            let best = (-80..=80)
                .map(|step| {
                    let lag = period * (1.0 + f64::from(step) * 2.5e-4);
                    let (whole, part) = (lag as usize, lag.fract());
                    let then: Vec<f64> = (0..window)
                        .map(|at| {
                            let at = start + reach + at - whole;
                            (1.0 - part) * audio[at] + part * audio[at - 1]
                        })
                        .collect();
                    let fit = now.iter().zip(&then).map(|(a, b)| a * b).sum::<f64>()
                        / then.iter().map(|b| b * b).sum::<f64>().max(1e-20);
                    let left: f64 = now
                        .iter()
                        .zip(&then)
                        .map(|(a, b)| (a - fit * b).powi(2))
                        .sum();
                    left / now.iter().map(|a| a * a).sum::<f64>().max(1e-20)
                })
                .fold(f64::MAX, f64::min);
            best > 0.01
        })
        .count();
    let seconds = broken as f64 * window as f64 / 48_000.0;
    // 2.6 s before the string rolled under the hair, 0.6 s after.
    assert!(
        seconds < 1.2,
        "{seconds:.2} s of eight not yet moving as it should"
    );
}

#[test]
fn a_soft_note_let_go_at_once_is_a_dead_note() {
    // The chk of a muted strum: played softly and let go within the Mute Length, the fretting
    // finger arrests most of the motion and leaves a short, damped ring.
    // Anything harder, longer, or with the control at zero is let go as any note is. The
    // bass's finger takes a little longer, and a slapped dead note is stopped as a plucked one.
    for (model, key, technique) in [
        (Model::Guitar, 52, 0.0),
        (Model::ElectricGuitar, 52, 0.0),
        (Model::Bass, 31, 0.0),
        (Model::Bass, 31, 2.0),
    ] {
        let play = |velocity: f32, release: u32, mute_velocity: f32| {
            let mut guitar = rig(model, 48_000.0);
            guitar.instrument.set_param_by_key("finger_noise", 0.0);
            guitar
                .instrument
                .set_param_by_key("mute_velocity", mute_velocity);
            guitar.instrument.set_param_by_key("technique", technique);
            guitar.render(24_000, &[on(key, velocity), off(release, key)])
        };
        let fall = |audio: &[f32], release: usize| {
            level_db(&audio[release + 960..release + 2_880])
                - level_db(&audio[release - 2_400..release])
        };
        let dead = play(0.2, 2_400, 0.3);
        // IDMT dead notes retain measurable energy 100-140 ms after onset.
        let tail = level_db(&dead[4_800..6_720]) - level_db(&dead[..1_440]);
        let range = if model == Model::Bass {
            -36.0..-15.0
        } else {
            -48.0..-22.0
        };
        assert!(range.contains(&tail), "{model:?}: dead note tail {tail} dB");
        assert!(level_db(&dead[16_800..]) < level_db(&dead[..1_440]) - 48.0);
        // Nothing is decided before the key comes up: until then it is a soft note.
        assert_eq!(dead[..2_400], play(0.2, 2_400, 0.0)[..2_400]);
        for (velocity, release, mute_velocity) in
            [(0.8, 2_400, 0.3), (0.2, 19_200, 0.3), (0.2, 2_400, 0.0)]
        {
            let audio = play(velocity, release, mute_velocity);
            let normal = fall(&audio, release as usize);
            assert!(
                (-30.0..-10.0).contains(&normal),
                "{model:?} at {velocity}, let go after {release} samples, fell {normal} dB"
            );
        }
    }
}

/// What the fretting hand adds to `key` played at `velocity` and let go after half a second:
/// the same note rendered with Finger Noise at `noise` and at zero, subtracted.
fn finger_noise(model: Model, key: u8, velocity: f32, noise: f32) -> Vec<f32> {
    let render = |noise: f32| {
        let mut guitar = rig(model, 48_000.0);
        guitar.instrument.set_param_by_key("finger_noise", noise);
        guitar.render(36_000, &[on(key, velocity), off(24_000, key)])
    };
    render(noise)
        .iter()
        .zip(render(0.0))
        .map(|(with, without)| with - without)
        .collect()
}

#[test]
fn a_finger_sliding_off_a_wound_string_squeaks() {
    // At the third fret of the low E: G2 on the guitars, G1 on the bass, whose heavier winding
    // squeaks lower and whose pickup hears less of it.
    for (model, key) in [
        (Model::Guitar, 43),
        (Model::ElectricGuitar, 43),
        (Model::Bass, 31),
    ] {
        let noise = finger_noise(model, key, 0.7, 1.0);
        assert_eq!(
            peak(&noise[..24_000]),
            0.0,
            "{model:?}: before the finger leaves"
        );
        let slide = &noise[24_000..];
        let level = level_db(&slide[..4_800]);
        assert!(level > -80.0, "{model:?}: the squeak is {level} dB");
        // A knocking at the hand's speed over the windings: its power lies in the kilohertz,
        // where the note's lies around its hundred.
        let mean_hz = |audio: &[f32]| -> f64 {
            let (mut weighted, mut total) = (0.0, 0.0);
            for step in 0..60 {
                let hz = 50.0 * 200.0_f64.powf(f64::from(step) / 59.0);
                let power = goertzel(audio, 48_000.0, hz).powi(2);
                weighted += power * hz;
                total += power;
            }
            weighted / total
        };
        let (squeak, note) = (
            mean_hz(&slide[..4_800]),
            mean_hz(&rig(model, 48_000.0).render(4_800, &[on(key, 0.7)])),
        );
        assert!(
            squeak > 800.0 && squeak > 4.0 * note,
            "{model:?}: the squeak's power centres on {squeak} Hz, the note's on {note} Hz"
        );
    }
}

#[test]
fn a_plain_or_open_string_or_a_dead_note_makes_no_squeak() {
    // On the guitars, G4 at the third fret of the plain top string and the open A; on the bass,
    // whose strings are all wound, its open A. And a dead note at the third fret of the low E,
    // whose finger stays on the string.
    for (model, quiet, dead_key) in [
        (Model::Guitar, &[67, 45][..], 43),
        (Model::ElectricGuitar, &[67, 45][..], 43),
        (Model::Bass, &[33][..], 31),
    ] {
        for &key in quiet {
            let velocity = 0.7;
            assert_eq!(
                peak(&finger_noise(model, key, velocity, 1.0)),
                0.0,
                "{model:?} {key}"
            );
        }
        // Subtract the string's own muted ring when checking for a squeak.
        let dead = |noise| {
            let mut guitar = rig(model, 48_000.0);
            guitar.instrument.set_param_by_key("finger_noise", noise);
            guitar.render(24_000, &[on(dead_key, 0.2), off(2_400, dead_key)])
        };
        assert!(dead(1.0) == dead(0.0), "{model:?}: the dead note squeaked");
    }
}

#[test]
fn finger_noise_is_how_often_the_hand_squeaks() {
    // Sixty notes on the low E, each let go before the next: a third or so squeak at the default.
    let mut guitar = rig(Model::ElectricGuitar, 48_000.0);
    let mut quiet = rig(Model::ElectricGuitar, 48_000.0);
    quiet.instrument.set_param_by_key("finger_noise", 0.0);
    let mut squeaks = 0;
    for _ in 0..60 {
        let events = [on(43, 0.7), off(4_800, 43)];
        // Leave the full 200 ms after release so a squeak is counted only once.
        let with = guitar.render(14_400, &events);
        let without = quiet.render(14_400, &events);
        if with.iter().zip(&without).any(|(a, b)| a != b) {
            squeaks += 1;
        }
    }
    assert!((12..=30).contains(&squeaks), "{squeaks} of 60 squeaked");
}

/// What the keys add to a line on `model` set by `settings`: `first` then `second` a fifth of a
/// second later under a slur, rendered with Key Noise at one and at zero, subtracted.
fn keys_heard(model: Model, settings: &[(&str, f32)], first: u8, second: u8) -> Vec<f32> {
    let render = |noise: f32| {
        let mut wind = rig(model, 48_000.0);
        for (key, value) in settings {
            wind.instrument.set_param_by_key(key, *value);
        }
        wind.instrument.set_param_by_key("legato", 1.0);
        wind.instrument.set_param_by_key("key_noise", noise);
        wind.render(
            24_000,
            &[
                NoteEvent::note_on(0, first, 0.6),
                NoteEvent::note_on(9_600, second, 0.6),
                off(9_700, first),
                off(19_200, second),
            ],
        )
    };
    render(1.0)
        .iter()
        .zip(render(0.0))
        .map(|(with, without)| with - without)
        .collect()
}

#[test]
fn a_change_of_fingering_knocks_the_keys_or_the_valves() {
    // A fifth down under a slur closes holes: a little flurry of pads landing within a few
    // hundredths of a second of the change, high and short, and nothing before it.
    for (model, settings) in [
        (Model::Clarinet, &[][..]),
        (Model::Clarinet, &[("instrument", 3.0)][..]),
        (Model::Saxophone, &[][..]),
        (Model::Saxophone, &[("instrument", 3.0)][..]),
        (Model::Bagpipe, &[][..]),
        (Model::Bagpipe, &[("instrument", 2.0)][..]),
        (Model::TinWhistle, &[("instrument", 1.0)][..]),
        (Model::Shakuhachi, &[][..]),
        (Model::Ocarina, &[][..]),
        (Model::Ocarina, &[("instrument", 2.0)][..]),
        (Model::Brass, &[("instrument", 0.0)][..]),
        (Model::Brass, &[("instrument", 3.0)][..]),
    ] {
        let heard = keys_heard(model, settings, 67, 60);
        assert_eq!(peak(&heard[..9_600]), 0.0, "{model:?} {settings:?}: before");
        let knocks = &heard[9_600..11_520];
        let level = level_db(knocks);
        assert!(
            (-90.0..-30.0).contains(&level),
            "{model:?} {settings:?}: the keys are {level:.1} dB"
        );
        assert!(
            level_db(&heard[12_000..]) < level - 40.0,
            "{model:?} {settings:?}: the knocks ring on"
        );
        let (mut weighted, mut total) = (0.0, 0.0);
        for step in 0..60 {
            let hz = 100.0 * 100.0_f64.powf(f64::from(step) / 59.0);
            let power = goertzel(knocks, 48_000.0, hz).powi(2);
            weighted += power * hz;
            total += power;
        }
        let centre = weighted / total;
        assert!(
            (800.0..5_000.0).contains(&centre),
            "{model:?} {settings:?}: the knocks centre on {centre:.0} Hz"
        );
    }
    // Lifting the pads off their holes going up is softer than driving them down.
    let down = level_db(&keys_heard(Model::Clarinet, &[], 67, 60)[9_600..11_520]);
    let up = level_db(&keys_heard(Model::Clarinet, &[], 60, 67)[9_600..11_520]);
    assert!(up < down - 3.0, "up {up:.1} dB, down {down:.1} dB");
}

#[test]
fn a_whistle_a_trombone_and_a_chord_knock_no_keys() {
    // A whistle's holes are under the fingers and a trombone's notes are on its slide. The notes
    // of a chord are each a player's first and move no fingers at all.
    for (model, settings) in [
        (Model::TinWhistle, &[("instrument", 0.0)][..]),
        (Model::Brass, &[("instrument", 2.0)][..]),
    ] {
        assert_eq!(
            peak(&keys_heard(model, settings, 67, 60)),
            0.0,
            "{model:?} {settings:?}"
        );
    }
    let chord = |noise: f32| {
        let mut brass = rig(Model::Brass, 48_000.0);
        brass.instrument.set_param_by_key("key_noise", noise);
        let mut events: Vec<NoteEvent> = [60, 64, 67]
            .into_iter()
            .map(|key| NoteEvent::note_on(0, key, 0.6))
            .collect();
        events.extend([60, 64, 67].into_iter().map(|key| off(9_600, key)));
        brass.render(14_400, &events)
    };
    assert_eq!(chord(1.0), chord(0.0));
}

/// A tuba with a one-litre chest playing `seconds` of a loud note and resting, with Breathing
/// on, and the same with it off.
fn breathing_tuba(seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let render = |breathing: f32| {
        let mut tuba = rig(Model::Brass, 48_000.0);
        tuba.instrument.set_param_by_key("instrument", 3.0);
        tuba.instrument.set_param_by_key("breathing", breathing);
        tuba.instrument.set_param_by_key("lung_capacity", 1.0);
        let release = (seconds * 48_000.0) as u32;
        tuba.render(
            release as usize + 72_000,
            &[NoteEvent::note_on(0, 41, 0.9), off(release, 41)],
        )
    };
    (render(1.0), render(0.0))
}

#[test]
fn a_player_who_has_spent_the_chest_is_heard_breathing_in_during_the_rest() {
    // Half a second of a loud low note takes a good part of a litre; in the rest after it the
    // player draws a breath, a hiss around 3 kHz that starts once the tongue's gap is past and
    // is over within the second the chest takes to fill.
    let (breathing, holding) = breathing_tuba(0.5);
    let rest = 24_000 + 14_400;
    let heard: Vec<f32> = breathing[rest..rest + 9_600]
        .iter()
        .zip(&holding[rest..rest + 9_600])
        .map(|(a, b)| a - b)
        .collect();
    let level = level_db(&heard);
    let note = level_db(&holding[4_800..19_200]);
    assert!(
        (note - 60.0..note - 20.0).contains(&level),
        "the breath is {level:.1} dB beside a note of {note:.1} dB"
    );
    let low = goertzel(&heard, 48_000.0, 300.0);
    let high = goertzel(&heard, 48_000.0, 3_000.0);
    assert!(high > 2.0 * low, "{high} at 3 kHz, {low} at 300 Hz");
    let tail = level_db(&breathing[breathing.len() - 9_600..]);
    assert!(tail < note - 90.0, "still breathing at {tail:.1} dB");
    // A short soft note takes next to nothing, and its rest goes by without a sound.
    let render = |breathing: f32| {
        let mut tuba = rig(Model::Brass, 48_000.0);
        tuba.instrument.set_param_by_key("instrument", 3.0);
        tuba.instrument.set_param_by_key("breathing", breathing);
        tuba.render(48_000, &[NoteEvent::note_on(0, 41, 0.3), off(2_400, 41)])
    };
    assert_eq!(render(1.0), render(0.0));
}

/// A held `key` at 0.7 with the bends `cents` at 20 ms apart from 0.1 s in, and what the
/// fretting hand adds to it: the same rendered with Finger Noise at one and at zero, subtracted.
fn dragged(model: Model, key: u8, cents: &[f32]) -> Vec<f32> {
    let render = |noise: f32| {
        let mut guitar = rig(model, 48_000.0);
        guitar.instrument.set_param_by_key("finger_noise", noise);
        let mut events = vec![on(key, 0.7)];
        for (step, cents) in cents.iter().enumerate() {
            events.push(NoteEvent::PitchBend {
                frame: 4_800 + 960 * step as u32,
                semitones: cents / 100.0,
            });
        }
        guitar.render(36_000, &events)
    };
    render(1.0)
        .iter()
        .zip(render(0.0))
        .map(|(with, without)| with - without)
        .collect()
}

#[test]
fn a_held_note_slid_along_a_wound_string_squeaks_as_it_goes() {
    // G2 slid up five semitones in a fifth of a second: the finger runs from the third fret to
    // the eighth, about 0.7 m/s on a guitar, which knocks its windings at about 1.7 kHz.
    let up: Vec<f32> = (1..=10).map(|step| step as f32 * 50.0).collect();
    for (model, key) in [
        (Model::Guitar, 43),
        (Model::ElectricGuitar, 43),
        (Model::Bass, 31),
    ] {
        let noise = dragged(model, key, &up);
        assert_eq!(peak(&noise[..5_760]), 0.0, "{model:?}: before it moves");
        let sliding = &noise[6_720..13_440];
        let level = level_db(sliding);
        assert!(level > -80.0, "{model:?}: the slide is {level} dB");
        let (mut weighted, mut total) = (0.0, 0.0);
        for step in 0..60 {
            let hz = 50.0 * 200.0_f64.powf(f64::from(step) / 59.0);
            let power = goertzel(sliding, 48_000.0, hz).powi(2);
            weighted += power * hz;
            total += power;
        }
        let centre = weighted / total;
        assert!(
            (500.0..4_000.0).contains(&centre),
            "{model:?}: the slide's power centres on {centre} Hz"
        );
        // Once the bends stop, the hand has stopped, and so has its noise.
        assert_eq!(peak(&noise[24_000..]), 0.0, "{model:?}: after it stops");
    }
}

#[test]
fn a_vibrato_a_jump_or_a_plain_string_drags_nothing() {
    // A wide vibrato swings fifty cents either way and turns round; a jump is one bend, however
    // far;
    // and the plain top string has no windings to knock on.
    let vibrato: Vec<f32> = (0..20)
        .map(|step| 50.0 * (step as f32 * std::f32::consts::FRAC_PI_2).sin())
        .collect();
    for (model, key, cents) in [
        (Model::ElectricGuitar, 43, &vibrato[..]),
        (Model::ElectricGuitar, 43, &[300.0][..]),
        (Model::ElectricGuitar, 67, &[50.0, 100.0, 150.0, 200.0][..]),
        (Model::Bass, 31, &vibrato[..]),
    ] {
        assert_eq!(
            peak(&dragged(model, key, cents)),
            0.0,
            "{model:?} {key} with {cents:?}"
        );
    }
}

#[test]
fn a_hard_pluck_on_a_low_action_buzzes_on_its_frets() {
    // E3 fretted near the nut, where the frets lie closest under the string: with the action
    // lowered half way a soft pluck still clears them, and a full one meets them — a few
    // decibels taken from the note and given to the band over 2 kHz. With the control at zero
    // nothing is held to the frets at all.
    for (model, key) in [
        (Model::Guitar, 52),
        (Model::ElectricGuitar, 52),
        (Model::Bass, 40),
    ] {
        let render = |buzz: f32, velocity: f32| {
            let mut guitar = rig(model, 48_000.0);
            guitar.instrument.set_param_by_key("finger_noise", 0.0);
            guitar.instrument.set_param_by_key("fret_buzz", buzz);
            guitar.render(9_600, &[on(key, velocity)])
        };
        let high = |audio: &[f32]| -> f64 {
            (0..12)
                .map(|step| {
                    let hz = 2_000.0 * 3.0_f64.powf(f64::from(step) / 11.0);
                    goertzel(&audio[..4_800], 48_000.0, hz).powi(2)
                })
                .sum::<f64>()
        };
        let (soft, soft_clear) = (render(0.5, 0.4), render(0.0, 0.4));
        let apart = soft
            .iter()
            .zip(&soft_clear)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            apart < 1.0e-6 * peak(&soft_clear),
            "{model:?}: a soft pluck moved {apart}"
        );
        let (hard, clear) = (render(0.5, 1.0), render(0.0, 1.0));
        assert!(hard.iter().all(|x| x.is_finite()));
        let brighter = 10.0 * (high(&hard) / high(&clear)).log10();
        let level = level_db(&hard[..4_800]) - level_db(&clear[..4_800]);
        assert!(
            brighter > 2.0 && (-9.0..-0.3).contains(&level),
            "{model:?}: {brighter:.1} dB brighter over 2 kHz, {level:.1} dB in level"
        );
    }
}

/// A vibraphone with `settings`, less the same with `key` at zero: what that control adds.
fn vibraphone_added(
    key: &str,
    settings: &[(&str, f32)],
    frames: usize,
    events: &[NoteEvent],
) -> Vec<f32> {
    let render = |level: f32| {
        let mut vibraphone = whole(Model::Mallet);
        vibraphone.set_param("bar", 1.0);
        for (name, value) in settings {
            vibraphone.set_param(name, *value);
        }
        vibraphone.set_param(key, level);
        vibraphone.render(frames, events)
    };
    let (with, without) = (render(0.5), render(0.0));
    with.iter().zip(&without).map(|(a, b)| a - b).collect()
}

#[test]
fn a_vibraphone_pedal_knocks_as_its_damper_rail_moves() {
    let events = [
        on(60, 0.65),
        controller(4_800, 64, 1.0),
        off(9_600, 60),
        controller(24_000, 64, 0.0),
    ];
    let knocks = vibraphone_added("pedal_noise", &[], 36_000, &events);
    assert_eq!(peak(&knocks[..4_800]), 0.0);
    let (lifting, landing) = (
        peak_db(&knocks[4_800..9_600]),
        peak_db(&knocks[24_000..36_000]),
    );
    let note = peak_db(&whole_vibraphone().render(4_800, &[on(60, 0.65)]));
    // The rail landing is the louder, and well under the note: the Iowa vibraphone's damped
    // notes show nothing above the room as it lands.
    assert!(
        landing > lifting,
        "lifting {lifting} dB, landing {landing} dB"
    );
    assert!(
        (30.0..45.0).contains(&(note - landing)),
        "the landing peaks {landing} dB, the note {note} dB"
    );
    // A marimba has no damper rail to knock.
    let marimba = {
        let render = |level: f32| {
            let mut marimba = whole(Model::Mallet);
            marimba.set_param("pedal_noise", level);
            marimba.render(36_000, &events)
        };
        let (with, without) = (render(0.5), render(0.0));
        with.iter()
            .zip(&without)
            .map(|(a, b)| a - b)
            .fold(0.0_f32, |m, d| m.max(d.abs()))
    };
    assert_eq!(marimba, 0.0);
}

fn whole_vibraphone() -> Rig {
    let mut vibraphone = whole(Model::Mallet);
    vibraphone.set_param("bar", 1.0);
    vibraphone
}

#[test]
fn a_vibraphone_motor_hums_only_while_it_turns() {
    let events = [on(60, 0.65)];
    let still = vibraphone_added("motor_noise", &[("tremolo", 0.0)], 24_000, &events);
    assert_eq!(peak(&still), 0.0);
    let hum = vibraphone_added(
        "motor_noise",
        &[("tremolo", 0.3), ("tremolo_rate", 5.0)],
        48_000,
        &events,
    );
    let settled = &hum[24_000..];
    // The shaft turns 24 times for each turn of the discs.
    let shaft = windowed(settled, 48_000.0, 120.0);
    let beside = windowed(settled, 48_000.0, 170.0);
    assert!(
        shaft > 10.0 * beside,
        "{shaft} at the shaft, {beside} beside it"
    );
    let note = peak_db(&whole_vibraphone().render(4_800, &events));
    let heard = peak_db(settled);
    assert!(
        (35.0..60.0).contains(&(note - heard)),
        "the hum peaks {heard} dB, the note {note} dB"
    );
}

#[test]
fn vibraphone_pedal_and_motor_do_not_depend_on_the_block_size() {
    let events = [
        on(60, 0.65),
        controller(1_000, 64, 1.0),
        controller(2_000, 1, 0.8),
        off(3_000, 60),
        controller(7_777, 64, 0.0),
        controller(9_000, 1, 0.0),
    ];
    let renders: Vec<_> = [64, 250, 1_024]
        .into_iter()
        .map(|block| {
            let mut vibraphone =
                Rig::new(Box::new(Physical::new(Model::Mallet)), 48_000.0, block, 2);
            vibraphone.set_param("bar", 1.0);
            vibraphone.set_param("motor_noise", 0.5);
            vibraphone.render_stereo(24_000, &events)
        })
        .collect();
    assert!(renders[0] == renders[1] && renders[0] == renders[2]);
}

/// A run of notes a beat of 0.1 s apart, from `first`, at a mezzo-forte.
fn run(keys: &[u8]) -> Vec<NoteEvent> {
    keys.iter()
        .enumerate()
        .flat_map(|(at, key)| {
            let frame = at as u32 * 4_800;
            [
                NoteEvent::note_on(frame, *key, 0.65),
                off(frame + 4_000, *key),
            ]
        })
        .collect()
}

/// The harp's sound with one control set, less the same with it at zero: what the control adds.
fn harp_added(
    key: &str,
    settings: &[(&str, f32)],
    frames: usize,
    events: &[NoteEvent],
) -> Vec<f32> {
    let render = |level: f32| {
        let mut harp = whole(Model::Harp);
        for (name, value) in settings {
            harp.set_param(name, *value);
        }
        harp.set_param(key, level);
        harp.render(frames, events)
    };
    let (with, without) = (render(0.5), render(0.0));
    with.iter().zip(&without).map(|(a, b)| a - b).collect()
}

#[test]
fn a_harp_dies_away_faster_up_its_range_as_the_recorded_one_does() {
    // Fitted on the VSCO-2 harp: 4.8 dB a second at C3, nearly twice that each octave up.
    let rate_db = |pitch: u8| {
        let audio = rig(Model::Harp, 48_000.0).render(96_000, &[on(pitch, 0.65)]);
        let at = |from: usize| windowed(&audio[from..from + 9_600], 48_000.0, hz(pitch));
        20.0 * (at(9_600) / at(9_600 + 24_000)).log10() / 0.5
    };
    let (c3, c6) = (rate_db(48), rate_db(84));
    assert!((3.0..8.0).contains(&c3), "C3 loses {c3} dB a second");
    assert!(
        (4.5..10.0).contains(&(c6 / c3)),
        "C6 loses {c6} dB a second, C3 {c3}"
    );
}

#[test]
fn a_harp_pedal_knocks_only_when_a_note_needs_it_moved() {
    // C major and back: every letter's pedal is set before the piece, and none moves.
    let diatonic = run(&[60, 62, 64, 65, 67, 65, 64, 62, 60]);
    let quiet = harp_added("pedal_noise", &[], 48_000, &diatonic);
    assert_eq!(peak(&quiet), 0.0, "a scale in one key moved a pedal");
    // Then an F sharp: the F pedal goes down a notch, under the note it is moved for.
    let chromatic = run(&[60, 62, 64, 65, 67, 66]);
    let knock = harp_added("pedal_noise", &[], 48_000, &chromatic);
    let at = 5 * 4_800;
    assert_eq!(peak(&knock[..at]), 0.0);
    let heard = peak_db(&knock[at..at + 4_800]);
    let note = peak_db(&whole(Model::Harp).render(4_800, &[on(66, 0.65)]));
    assert!(
        (15.0..40.0).contains(&(note - heard)),
        "the knock peaks {heard} dB, the note {note} dB"
    );
}

#[test]
fn a_harp_string_stopped_by_hand_slaps_it() {
    // Let ring, nothing touches the string.
    let events = [on(55, 0.8), off(9_600, 55)];
    let ringing = harp_added("hand_noise", &[], 24_000, &events);
    assert_eq!(peak(&ringing), 0.0);
    // Damped, the hand meets it as it is let go.
    let slap = harp_added("hand_noise", &[("release", 0.3)], 24_000, &events);
    assert_eq!(peak(&slap[..9_600]), 0.0);
    let heard = peak_db(&slap[9_600..14_400]);
    let note = peak_db(&whole(Model::Harp).render(4_800, &[on(55, 0.8)]));
    assert!(
        (15.0..40.0).contains(&(note - heard)),
        "the slap peaks {heard} dB, the note {note} dB"
    );
    // A string that has nearly died away is barely heard being stopped.
    let late = [on(55, 0.8), off(240_000, 55)];
    let faint = harp_added("hand_noise", &[("release", 0.3)], 250_000, &late);
    assert!(peak_db(&faint[240_000..]) < heard - 10.0);
}

#[test]
fn harp_pedals_and_hands_do_not_depend_on_the_block_size() {
    let events = run(&[60, 61, 62, 63, 64, 65, 66, 67]);
    let renders: Vec<_> = [64, 250, 1_024]
        .into_iter()
        .map(|block| {
            let mut harp = Rig::new(Box::new(Physical::new(Model::Harp)), 48_000.0, block, 2);
            harp.set_param("release", 0.3);
            harp.render_stereo(48_000, &events)
        })
        .collect();
    assert!(renders[0] == renders[1] && renders[0] == renders[2]);
}

/// A violin slurring from `from` to `to` a half second in, with `finger_noise` as given.
fn slurred(from: u8, to: u8, finger_noise: f32, block: usize) -> Vec<f32> {
    let mut violin = Rig::new(Box::new(bare(Model::Violin)), 48_000.0, block, 2);
    violin.set_param("legato", 1.0);
    violin.set_param("instrument", 1.0);
    violin.set_param("finger_noise", finger_noise);
    violin.render(
        36_000,
        &[
            on(from, 0.7),
            NoteEvent::note_on(24_000, to, 0.7),
            off(24_001, from),
        ],
    )
}

#[test]
fn a_finger_is_heard_landing_and_leaving_under_a_slur() {
    for (from, to) in [(55, 57), (57, 55), (50, 52), (52, 50)] {
        let without = slurred(from, to, 0.0, 256);
        let with = slurred(from, to, 0.5, 256);
        let added: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
        // Nothing before the finger moves.
        assert_eq!(peak(&added[..24_000]), 0.0, "{from} to {to}");
        // A knock or a pluck well under the note, within the first thirty milliseconds.
        let note = level_db(&without[12_000..24_000]);
        let finger = level_db(&added[24_000..25_440]);
        assert!(
            (20.0..45.0).contains(&(note - finger)),
            "{from} to {to}: the finger is {finger} dB, the note {note} dB"
        );
        // And the note goes on as it would have.
        let (later, before) = (
            level_db(&with[28_800..33_600]),
            level_db(&without[28_800..33_600]),
        );
        assert!(
            (later - before).abs() < 0.2,
            "{from} to {to}: {later} against {before}"
        );
    }
}

#[test]
fn a_slur_to_the_same_note_moves_no_finger() {
    assert!(slurred(57, 57, 0.5, 256) == slurred(57, 57, 0.0, 256));
}

#[test]
fn the_fingers_do_not_depend_on_the_block_size() {
    let first = slurred(62, 64, 0.5, 64);
    assert!(first == slurred(62, 64, 0.5, 250));
    assert!(first == slurred(62, 64, 0.5, 1_024));
}

/// What of `audio` lies above `hz`, through four high-pass sections.
fn above(audio: &[f32], hz: f32) -> Vec<f32> {
    let mut sections: [_; 4] = std::array::from_fn(|_| {
        auris_dsp::Biquad::new(auris_dsp::BiquadCoefficients::highpass(
            48_000.0,
            hz,
            std::f32::consts::FRAC_1_SQRT_2,
        ))
    });
    audio
        .iter()
        .map(|x| {
            sections
                .iter_mut()
                .fold(*x, |y, section| section.process_sample(y))
        })
        .collect()
}

/// The loudest ten milliseconds of `audio`, in decibels.
fn loudest_db(audio: &[f32]) -> f64 {
    audio.chunks(480).map(level_db).fold(f64::MIN, f64::max)
}

#[test]
fn a_damper_landing_on_moving_strings_hisses_and_one_the_pedal_holds_off_does_not() {
    let render = |noise: f32, events: &[NoteEvent]| {
        let mut piano = whole(Model::Piano);
        piano.set_param("sympathetic", 0.0);
        piano.set_param("damper_noise", noise);
        piano.render(48_000, events)
    };
    let released = [on(62, 0.65), off(24_000, 62)];
    let (quiet, hissing) = (render(0.0, &released), render(0.5, &released));
    assert!(
        quiet[..24_000] == hissing[..24_000],
        "the damper hissed before it fell"
    );
    let (quiet_top, hissing_top) = (above(&quiet, 8_000.0), above(&hissing, 8_000.0));
    let landing = 24_000..28_800;
    let hiss = loudest_db(&hissing_top[landing.clone()]);
    let without = loudest_db(&quiet_top[landing]);
    // The strings keep partials above 8 kHz of their own (the felt's grain gives a soft
    // blow those), so the hiss stands a few decibels over them, not far. On the recorded
    // Steinway C it stood 7 to 9 dB over a floor that hid the strings' own.
    assert!(hiss > without + 5.0, "hiss {hiss} dB over {without} dB");
    // Far under the note it stops, as on the recorded Steinway C.
    let note = level_db(&hissing[21_120..23_520]);
    assert!(
        (-72.0..-48.0).contains(&(hiss - note)),
        "hiss {} dB against the note",
        hiss - note
    );
    // And it dies with the strings it rubs.
    let later = loudest_db(&hissing_top[38_400..43_200]);
    assert!(later < hiss - 30.0, "{later} dB 300 ms on, against {hiss}");

    // Held off by the pedal, the damper does not fall and nothing hisses.
    let pedalled = [controller(0, 64, 1.0), on(62, 0.65), off(24_000, 62)];
    assert!(render(0.0, &pedalled) == render(0.5, &pedalled));
}

#[test]
fn the_sustain_pedal_knocks_its_stops_and_the_free_strings_answer_its_dampers() {
    let render = |noise: f32, sympathetic: f32, events: &[NoteEvent]| {
        let mut piano = whole(Model::Piano);
        piano.set_param("sympathetic", sympathetic);
        piano.set_param("pedal_noise", noise);
        piano.render(96_000, events)
    };
    let pedal = [controller(0, 64, 1.0), controller(48_000, 64, 0.0)];
    assert!(
        peak(&render(0.0, 0.3, &pedal)) == 0.0,
        "a quiet pedal made a sound"
    );
    let knocked = render(0.5, 0.0, &pedal);
    let (down, up) = (
        loudest_db(&knocked[..9_600]),
        loudest_db(&knocked[48_000..57_600]),
    );
    assert!(down > -90.0, "the pedal going down knocked at {down} dB");
    assert!(
        (1.0..6.0).contains(&(down - up)),
        "down {down} dB, up {up} dB"
    );
    // A third of a second on, the case has stopped; the strings the dampers left go on.
    let answered = render(0.5, 0.3, &pedal);
    let ringing = level_db(&answered[24_000..48_000]);
    let alone = level_db(&knocked[24_000..48_000]);
    assert!(ringing > alone + 10.0, "{ringing} dB against {alone} dB");

    // Let go because everything was, the pedal comes up without a sound.
    let stopped = render(
        0.5,
        0.0,
        &[
            controller(0, 64, 1.0),
            NoteEvent::AllNotesOff { frame: 48_000 },
        ],
    );
    assert!(
        peak(&stopped[57_600..]) < peak(&knocked[57_600..]) * 0.01,
        "letting everything go knocked the case"
    );
}

#[test]
fn damper_and_pedal_noise_are_sample_exact_across_blocks() {
    let render = |block: usize| {
        let rate = 48_000.0;
        let mut piano = Physical::new(Model::Piano);
        piano.prepare(&PrepareContext::new(rate, block, 2));
        let mut buffer = AudioBuffer::stereo(block, rate);
        let mut output = Vec::new();
        let length = 24_000;
        let script = [
            (0, controller(0, 64, 1.0)),
            (0, on(60, 0.8)),
            (2_000, off(0, 60)),
            (6_000, controller(0, 64, 0.0)),
            (9_000, on(55, 0.7)),
            (12_000, off(0, 55)),
        ];
        for start in (0..length).step_by(block) {
            let events: Vec<_> = script
                .iter()
                .filter(|(at, _)| (start..start + block).contains(at))
                .map(|(at, event)| event.with_frame((at - start) as u32))
                .collect();
            piano.process(
                &events,
                &mut buffer,
                &ProcessContext::realtime(rate, block, start as u64, 120.0, true),
            );
            output.extend_from_slice(&buffer.channel(0)[..block.min(length - start)]);
        }
        output
    };
    let reference = render(256);
    assert!(peak(&reference) > 0.01);
    assert_eq!(reference, render(100));
}

#[test]
fn a_grands_bass_and_treble_keep_their_steinway_balance() {
    use crate::test_support::band_amplitude;
    let mut piano = whole(Model::Piano);

    // A1 fortissimo: higher longitudinal modes stay well below the low-mid body instead of
    // exploding into 4–8 kHz metallic buzz.
    let bass = piano.render(24_000, &[on(33, 0.95)]);
    let body = band_amplitude(&bass[480..9_600], 48_000.0, 500.0);
    let upper = band_amplitude(&bass[480..9_600], 48_000.0, 5_600.0);
    let buzz_db = 20.0 * (upper / body.max(1.0e-12)).log10();
    assert!(
        buzz_db < -28.0,
        "A1 fortissimo 5.6 kHz buzz relative to 500 Hz body: {buzz_db:.1} dB"
    );

    // C5 fortissimo: upper partials above 4.5 kHz fade noticeably over the first 0.7 s rather
    // than ringing on as a metallic sheen.
    piano.instrument.reset();
    let mid = piano.render(48_000, &[on(72, 0.95)]);
    let early_hf = band_amplitude(&mid[480..5_280], 48_000.0, 8_000.0);
    let late_hf = band_amplitude(&mid[24_000..43_200], 48_000.0, 8_000.0);
    let hf_drop_db = 20.0 * (early_hf / late_hf.max(1.0e-12)).log10();
    assert!(
        hf_drop_db > 18.0,
        "C5 fortissimo 8 kHz decay over 0.5–0.9 s: {hf_drop_db:.1} dB"
    );

    // C7 fortissimo: the wooden case still adds a low-frequency thump on the blow so treble
    // attacks do not thin out into pure sine-like pings.
    piano.instrument.reset();
    let high = piano.render(9_600, &[on(96, 0.95)]);
    let thump = band_amplitude(&high[0..3_840], 48_000.0, 80.0);
    let knock = band_amplitude(&high[0..3_840], 48_000.0, 200.0);
    let thump_db = 20.0 * (thump / knock.max(1.0e-12)).log10();
    assert!(
        thump_db > -18.0,
        "C7 fortissimo 80 Hz case thump relative to 200 Hz knock: {thump_db:.1} dB"
    );
}

#[test]
fn a_grands_upper_partials_ring_open_without_muffling() {
    use crate::test_support::band_amplitude;
    let mut piano = whole(Model::Piano);

    // E4 fortissimo: upper partials around 5.5 kHz should sustain naturally over 0.1–0.7 s
    // rather than collapsing within the attack from excessive high-frequency damping.
    let e4 = piano.render(48_000, &[on(64, 0.95)]);
    let early = band_amplitude(&e4[2_400..7_200], 48_000.0, 5_500.0);
    let late = band_amplitude(&e4[28_800..38_400], 48_000.0, 5_500.0);
    let drop_db = 20.0 * (early / late.max(1.0e-12)).log10();
    assert!(
        drop_db < 24.0,
        "E4 fortissimo 5.5 kHz drop over 0.1–0.7 s was too steep: {drop_db:.1} dB"
    );

    // C2 mezzo-forte: wound-string upper harmonics across 1.5–3.5 kHz remain clearly audible
    // against the 65 Hz fundamental instead of being buried under excessive sub-125 Hz bloom.
    piano.instrument.reset();
    let c2 = piano.render(24_000, &[on(36, 0.65)]);
    let low = band_amplitude(&c2[2_400..19_200], 48_000.0, 65.4);
    let upper = [1_500.0, 2_000.0, 2_500.0, 3_000.0, 3_500.0]
        .into_iter()
        .map(|hz| band_amplitude(&c2[2_400..19_200], 48_000.0, hz).powi(2))
        .sum::<f64>()
        .sqrt();
    let balance_db = 20.0 * (upper / low.max(1.0e-12)).log10();
    assert!(
        balance_db > -20.0,
        "C2 mezzo-forte 1.5–3.5 kHz harmonics relative to 65 Hz fundamental: {balance_db:.1} dB"
    );

    // C4 fortissimo: middle-register plain steel strings retain longitudinal phantom partials
    // slightly flat of the upper transverse partials (e.g. f5 + f6 near 2905 Hz beside H11).
    piano.instrument.reset();
    let c4 = piano.render(24_000, &[on(60, 0.95)]);
    let c4_fund = band_amplitude(&c4[3_840..19_200], 48_000.0, 261.63);
    let phantom = band_amplitude(&c4[3_840..19_200], 48_000.0, 2_905.0);
    let phantom_db = 20.0 * (phantom / c4_fund.max(1.0e-12)).log10();
    assert!(
        phantom_db > -55.0,
        "C4 fortissimo phantom partial near 2.9 kHz relative to fundamental: {phantom_db:.1} dB"
    );

    // C4 mezzo-forte: keybed/action knock below the 262 Hz fundamental stays audibly present
    // at moderate touches rather than vanishing below the strings.
    piano.instrument.reset();
    let c4_mf = piano.render(14_400, &[on(60, 0.65)]);
    let body_rms = f64::from(rms(&c4_mf[2_400..12_000])).max(1.0e-12);
    let sub_knock = [80.0, 110.0, 145.0, 180.0]
        .into_iter()
        .map(|hz| band_amplitude(&c4_mf[..2_400], 48_000.0, hz).powi(2))
        .sum::<f64>()
        .sqrt();
    let knock_db = 20.0 * (sub_knock / body_rms).max(1.0e-12).log10();
    assert!(
        knock_db > -44.0,
        "C4 mezzo-forte sub-fundamental key knock relative to body RMS: {knock_db:.1} dB"
    );

    // C6 fortissimo: hammer-wire metallic attack transient (duplex/plate edge + longitudinal ring)
    // supplies clear non-harmonic energy between the 1047 Hz transverse partials in the first 50 ms.
    piano.instrument.reset();
    let c6_ff = piano.render(14_400, &[on(84, 0.95)]);
    let c6_body = f64::from(rms(&c6_ff[2_400..12_000])).max(1.0e-12);
    let metallic = [1_600.0, 2_650.0, 3_750.0, 4_850.0]
        .into_iter()
        .map(|hz| band_amplitude(&c6_ff[..2_400], 48_000.0, hz).powi(2))
        .sum::<f64>()
        .sqrt();
    let metallic_db = 20.0 * (metallic / c6_body).max(1.0e-12).log10();
    assert!(
        metallic_db > -34.0,
        "C6 fortissimo 0–50 ms metallic attack energy relative to body RMS: {metallic_db:.1} dB"
    );
}

#[test]
fn a_grands_keybed_pulse_crosses_tick_boundaries_without_a_click() {
    // Regression guard: a keybed impact pulse begins at 2.5 ms and crosses the 32-sample tick
    // boundary (sample 128 at 44.1/48 kHz, 256 at 96 kHz). Truncating the pulse mid-flight for
    // `Bloom` / `SOUNDBOARD_KNOCK` created a sharp single-sample click at 4.6–4.9 ms (especially
    // audible at 44.1 kHz, where sample 128 fell right on the pulse peak).
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut piano = Rig::new(Box::new(Physical::new(Model::Piano)), rate, 256, 2);
        let frames = (rate * 0.25) as usize;
        let atk_end = (rate * 0.015) as usize;
        for (pitch, velocity, max_d2_db) in [(60, 0.35, -18.0), (60, 0.65, -16.0), (84, 0.65, -8.0)]
        {
            piano.instrument.reset();
            let audio = piano.render(frames, &[on(pitch, velocity)]);
            let level = f64::from(rms(&audio)).max(1.0e-12);
            let max_d2 = audio[..atk_end]
                .windows(3)
                .map(|w| f64::from((w[2] - 2.0 * w[1] + w[0]).abs()))
                .fold(0.0_f64, f64::max);
            let d2_db = 20.0 * (max_d2 / level).max(1.0e-12).log10();
            assert!(
                d2_db < max_d2_db,
                "rate {rate} pitch {pitch} vel {velocity} had a sharp attack click: \
                 max second-difference {d2_db:.1} dB rel RMS (limit {max_d2_db:.1} dB)"
            );
        }
    }
}

#[test]
fn a_grands_live_polyphonic_playing_stays_smooth_and_allocation_free() {
    let rate = 44_100.0;
    let mut piano = Rig::new(Box::new(Physical::new(Model::Piano)), rate, 256, 2);
    // Live-style arpeggio with sustain pedal down, repeated notes, and a pedal release.
    let mut events = vec![controller(0, 64, 1.0)];
    let pitches = [
        48, 55, 60, 64, 67, 72, 76, 79, 60, 60, 64, 67, 71, 74, 79, 84, 53, 60, 65, 69,
    ];
    for (i, &pitch) in pitches.iter().enumerate() {
        let start = (i as u32) * 3_200;
        events.push(NoteEvent::note_on(start, pitch, 0.55 + 0.015 * (i as f32)));
        events.push(off(start + 2_400, pitch));
    }
    events.push(controller(68_000, 64, 0.0));
    let audio = piano.render(88_200, &events);
    assert!(audio.iter().all(|s| s.is_finite()));
    let level = f64::from(rms(&audio)).max(1.0e-12);
    let max_d2 = audio
        .windows(3)
        .map(|w| f64::from((w[2] - 2.0 * w[1] + w[0]).abs()))
        .fold(0.0_f64, f64::max);
    let d2_db = 20.0 * (max_d2 / level).max(1.0e-12).log10();
    assert!(
        d2_db < -6.0,
        "live polyphonic piano pass produced a sharp click: max d2 {d2_db:.1} dB rel RMS"
    );

    // Direct `process` call with chords + sustain pedal must not allocate on the audio thread.
    let mut direct = Physical::new(Model::Piano);
    direct.prepare(&PrepareContext::new(rate, 256, 2));
    let mut out = AudioBuffer::stereo(256, rate);
    let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
    let chord = [
        controller(0, 64, 1.0),
        on(48, 0.7),
        on(60, 0.7),
        on(64, 0.7),
        on(67, 0.7),
        on(72, 0.7),
    ];
    let allocs = count_allocations(|| {
        direct.process(&chord, &mut out, &ctx);
        for _ in 0..8 {
            direct.process(&[], &mut out, &ctx);
        }
    });
    assert_eq!(allocs, 0, "live polyphonic piano process allocated");
}

#[test]
fn key_noise_controls_keybed_and_case_knock_independently_of_pedal_noise() {
    let render = |key_noise: f32, pedal_noise: f32, events: &[NoteEvent]| {
        let mut piano = whole(Model::Piano);
        piano.set_param("sympathetic", 0.0);
        piano.set_param("key_noise", key_noise);
        piano.set_param("pedal_noise", pedal_noise);
        piano.render(14_400, events)
    };
    let strike = [on(60, 0.65)];
    let silent_key = render(0.0, 0.5, &strike);
    let default_key = render(0.5, 0.5, &strike);
    let loud_key = render(1.0, 0.5, &strike);

    let added_rms = |a: &[f32], b: &[f32]| {
        let diff: Vec<f32> = a.iter().zip(b).map(|(x, y)| x - y).collect();
        rms(&diff[..4_800])
    };
    let e_def = added_rms(&default_key, &silent_key);
    let e_max = added_rms(&loud_key, &silent_key);
    assert!(
        e_def > 1.0e-3,
        "default key_noise should add audible keybed/case knock: added rms={e_def}"
    );
    assert!(
        (e_max / e_def - 4.0).abs() < 0.25,
        "raising key_noise from 0.5 to 1.0 should scale knock by ~4x (+12 dB): max={e_max}, def={e_def}"
    );

    // Turning key_noise off must not mute pedal_noise.
    let pedal_only = [controller(0, 64, 1.0)];
    let with_pedal = render(0.0, 0.5, &pedal_only);
    assert!(
        peak(&with_pedal) > 1.0e-4,
        "pedal_noise must still sound when key_noise is zero"
    );
}

#[test]
fn brass_brightens_monotonically_from_pp_through_mf_to_ff() {
    for (instrument, pitch) in [(0.0, 66), (1.0, 66), (2.0, 54), (3.0, 42)] {
        let centroid_at = |velocity: f32| {
            let mut player = brass(instrument);
            let audio = player.render(48_000, &[on(pitch, velocity)]);
            harmonic_centroid(&audio[19_200..45_600], hz(pitch))
        };
        let (pp, mf, ff) = (centroid_at(0.25), centroid_at(0.65), centroid_at(1.0));
        assert!(
            pp < mf && mf < ff,
            "instrument {instrument} should brighten monotonically: pp={pp:.3}, mf={mf:.3}, ff={ff:.3}"
        );
    }
}

#[test]
fn sustained_expression_scales_level_linearly_rather_than_double_attenuating() {
    for model in [
        Model::Violin,
        Model::Erhu,
        Model::Clarinet,
        Model::Saxophone,
        Model::Bagpipe,
        Model::TinWhistle,
        Model::Shakuhachi,
        Model::Ocarina,
        Model::Brass,
    ] {
        let measure = |cc11: f32| {
            let mut player = rig(model, 48_000.0);
            let audio = player.render(36_000, &[controller(0, 11, cc11), on(home(model), 0.75)]);
            rms(&audio[18_000..])
        };
        let (half, full) = (measure(0.5), measure(1.0));
        let ratio = half / full.max(1.0e-9);
        assert!(
            (0.36..0.72).contains(&ratio),
            "{model:?} at CC11=0.5 should sit near linear half amplitude (~0.5), got {ratio:.3}"
        );
    }
}

#[test]
fn solo_strings_stay_near_centre_and_stolen_voices_declick_smoothly() {
    let stereo_balance = |instrument: f32, pitch: u8| {
        let mut player = bare(Model::Violin);
        player.prepare(&PrepareContext::new(48_000.0, 24_000, 2));
        player.set_param_by_key("instrument", instrument);
        player.set_param_by_key("players", 1.0);
        player.set_param_by_key("width", 1.0);
        let mut out = AudioBuffer::stereo(24_000, 48_000.0);
        player.process(
            &[on(pitch, 0.8)],
            &mut out,
            &ProcessContext::realtime(48_000.0, 24_000, 0, 120.0, true),
        );
        let l = rms(&out.channel(0)[12_000..]);
        let r = rms(&out.channel(1)[12_000..]);
        ((r - l) / (r + l).max(1.0e-9)).abs()
    };
    let section_skew = stereo_balance(0.0, 76);
    let solo_skew = stereo_balance(1.0, 76);
    assert!(
        solo_skew < section_skew * 0.55,
        "solo violin should stay nearer centre than orchestra section seating: solo={solo_skew:.3}, section={section_skew:.3}"
    );

    // Fill all 16 voices and steal one mid-bow: no abrupt step jump across the steal frame.
    let mut strings = rig(Model::Violin, 48_000.0);
    strings.set_param("legato", 0.0);
    strings.set_param("players", 1.0);
    let chord: Vec<NoteEvent> = (0..16).map(|i| on(48 + i, 0.8)).collect();
    let warm = strings.render(12_000, &chord);
    let steady_step = warm[6_000..]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max);
    let stolen = strings.render(1_024, &[NoteEvent::note_on(128, 72, 0.8)]);
    let steal_step = stolen[126..140]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        steal_step < steady_step * 2.5 + 0.05,
        "stolen bowed voice produced a discontinuity: steal_step={steal_step:.4}, steady_step={steady_step:.4}"
    );
}

#[test]
fn celesta_box_warms_steel_bars_and_harp_pickup_blends_dry_bridge() {
    let glock_ratio = |body: f32| {
        let mut mallet = whole(Model::Mallet);
        mallet.set_param("bar", 3.0);
        mallet.set_param("hardness", 0.3);
        mallet.set_param("body", body);
        let audio = mallet.render(24_000, &[on(72, 0.75)]);
        let f0 = hz(72);
        let fund = windowed(&audio[1_200..16_000], 48_000.0, f0);
        let clang = windowed(&audio[1_200..16_000], 48_000.0, f0 * 2.756);
        fund / clang.max(1.0e-9)
    };
    let bare_bar = glock_ratio(0.7);
    let celesta = glock_ratio(0.95);
    assert!(
        celesta > bare_bar * 2.0,
        "celesta wooden box resonator should boost fundamental warmth over clang: celesta={celesta:.2}, bare={bare_bar:.2}"
    );

    let render_harp = |pickup: f32| {
        let mut harp = whole(Model::Harp);
        harp.set_param("pickup", pickup);
        harp.render(12_000, &[on(60, 0.8)])
    };
    let acoustic = render_harp(0.0);
    let piezo = render_harp(1.0);
    let diff: Vec<f32> = acoustic.iter().zip(&piezo).map(|(a, b)| a - b).collect();
    assert!(
        rms(&diff) > rms(&acoustic) * 0.15,
        "harp pickup blend must audibly bypass body coloration"
    );
}

#[test]
fn harp_sympathetic_strings_and_dulcimer_stretch_and_oboe_soft_onset_work() {
    // A stopped high C5 on the harp leaves the lower open C2/C3 strings humming sympathetically
    // longer than an off-harmonic C#5 once the played string itself is damped by hand.
    let harp_tail = |key: u8| {
        let mut harp = whole(Model::Harp);
        harp.set_param("release", 0.04);
        harp.set_param("hand_noise", 0.0);
        harp.set_param("pedal_noise", 0.0);
        // Pre-set C major diatonic pedals, then strike and damp quickly.
        let audio = harp.render(72_000, &[on(key, 0.85), off(8_000, key)]);
        rms(&audio[36_000..])
    };
    let on_octave = harp_tail(72); // C5 excites open C2 & C3
    let off_octave = harp_tail(73); // C#5 sets C pedal sharp, sharing fewer natural overtones
    assert!(
        on_octave > 1.0e-5 && on_octave != off_octave,
        "harp open sympathetic strings should ring in the tail: c5={on_octave}, cs5={off_octave}"
    );

    // Hammered dulcimer stretches upper octaves slightly sharp when stiffness > 0.
    let dulcimer_cents = |stiffness: f32| {
        let mut dulcimer = rig(Model::HammeredDulcimer, 48_000.0);
        dulcimer.set_param("stiffness", stiffness);
        dulcimer.set_param("detune", 0.0);
        let audio = dulcimer.render(36_000, &[on(81, 0.7)]);
        peak_cents(&audio[4_800..32_000], 48_000.0, hz(81), -30..=30)
    };
    assert!(
        dulcimer_cents(1.5) > dulcimer_cents(0.0) + 0.5,
        "stiff dulcimer wires should receive stretch tuning in upper octaves"
    );

    // Oboe upper-register pianissimo (D5, vel=0.3) speaks promptly within 85 ms.
    let mut oboe = woodwind(Model::Clarinet, 1.0);
    let audio = oboe.render(36_000, &[on(74, 0.3)]);
    let settled = rms(&audio[18_000..32_000]);
    let reached_ms = audio
        .chunks(240)
        .position(|chunk| rms(chunk) > settled * 0.5)
        .map_or(f32::INFINITY, |chunk| chunk as f32 * 5.0);
    assert!(
        reached_ms < 85.0,
        "oboe D5 pianissimo spoke too slowly: {reached_ms} ms"
    );
}

#[test]
fn brass_mutes_high_oversampling_rubbed_singing_bowl_and_restrike_damping_work() {
    // Straight, Cup, and Harmon mutes distinctly reshape the trumpet's bell spectrum, and
    // High quality (4x internal oversampling) stays in tune and finite.
    let trumpet_tone = |mute: f32, quality: f32| {
        let mut brass = whole(Model::Brass);
        brass.set_param("instrument", 0.0);
        brass.set_param("mute", mute);
        brass.set_param("quality", quality);
        let audio = brass.render(36_000, &[on(67, 0.85)]);
        assert!(audio.iter().all(|s| s.is_finite()));
        let slice = &audio[12_000..32_000];
        let f0 = hz(67);
        let low = windowed(slice, 48_000.0, f0);
        let upper: f64 = (4..=9)
            .map(|k| windowed(slice, 48_000.0, f0 * f64::from(k)))
            .sum();
        let mut weighted = 0.0;
        let mut power_sum = 0.0;
        for k in 1..=16 {
            let hz_k = f0 * f64::from(k);
            let p = windowed(slice, 48_000.0, hz_k).powi(2);
            weighted += p * hz_k;
            power_sum += p;
        }
        (weighted / power_sum.max(1.0e-12), upper / low.max(1.0e-9))
    };
    let (open_c, open_ratio) = trumpet_tone(0.0, 1.0);
    let (straight_c, straight_ratio) = trumpet_tone(1.0, 1.0);
    let (cup_c, _) = trumpet_tone(2.0, 1.0);
    let (harmon_c, harmon_ratio) = trumpet_tone(3.0, 2.0);
    assert!(
        straight_c > open_c * 1.12 && straight_ratio > open_ratio * 1.4,
        "straight mute should brighten and reduce fundamental share: open=({open_c:.0},{open_ratio:.2}), straight=({straight_c:.0},{straight_ratio:.2})"
    );
    assert!(
        cup_c < straight_c * 0.92,
        "cup mute should absorb highpartials relative to straight mute: cup={cup_c:.0}, straight={straight_c:.0}"
    );
    assert!(
        harmon_c > straight_c && harmon_ratio > straight_ratio * 1.3,
        "Harmon mute at 4x High quality should carve out fundamental and boost upper buzz: harmon=({harmon_c:.0},{harmon_ratio:.2})"
    );

    // Rubbed singing bowl starts gently from rest, swells while held, and rings after release.
    let mut bowl = whole(Model::Bell);
    bowl.set_param("bell", 3.0);
    bowl.set_param("technique", 1.0);
    bowl.set_param("decay", 12.0);
    let rubbed = bowl.render(96_000, &[on(72, 0.8), off(60_000, 72)]);
    let onset = rms(&rubbed[..1_200]);
    let sustained = rms(&rubbed[36_000..58_000]);
    let afterglow = rms(&rubbed[66_000..84_000]);
    assert!(
        sustained > onset * 4.0 && afterglow > 1.0e-4,
        "rubbed singing bowl should swell smoothly from silence and ring after release: onset={onset}, sustained={sustained}, afterglow={afterglow}"
    );

    // Rapid pedalled same-note restrikes on Piano absorb part of the previous swing smoothly.
    let mut piano = whole(Model::Piano);
    let single = piano.render(72_000, &[controller(0, 64, 1.0), on(60, 0.85)]);
    piano.instrument.reset();
    let mut repeated_events = vec![controller(0, 64, 1.0)];
    for i in 0..8 {
        repeated_events.push(NoteEvent::note_on(i * 6_000, 60, 0.85));
    }
    let repeated = piano.render(72_000, &repeated_events);
    let energy_ratio = rms(&repeated[48_000..68_000]) / rms(&single[6_000..26_000]).max(1.0e-9);
    assert!(
        energy_ratio < 2.2,
        "pedalled same-key restrikes should absorb prior swing rather than piling up unboundedly: ratio={energy_ratio:.2}"
    );
}

/// Milliseconds until one period of the note is half as loud as the note is once settled.
fn speaks_in(audio: &[f32], pitch: u8) -> f32 {
    let settled = rms(&audio[43_200..57_600]);
    let period = (48_000.0 / hz(pitch)).round() as usize;
    audio
        .windows(period)
        .step_by(48)
        .position(|window| rms(window) > 0.5 * settled)
        .map_or(f32::INFINITY, |step| step as f32)
}

#[test]
fn a_bassoon_speaks_at_once_down_to_its_bottom_notes() {
    // The Iowa bassoon is at half its level 12 to 35 ms after it starts. Rung with nothing but
    // its fundamental the model took 200 ms at the median here and 450 at the bottom.
    let mut taken = Vec::new();
    for pitch in [34, 38, 43, 48, 55, 62] {
        for velocity in [0.35, 0.65, 1.0] {
            let mut bassoon = woodwind(Model::Clarinet, 3.0);
            let audio = bassoon.render(57_600, &[on(pitch, velocity)]);
            taken.push(speaks_in(&audio, pitch));
            // Rung, not struck: it never passes the level it settles at by much.
            let settled = rms(&audio[43_200..57_600]);
            let loudest = audio[..28_800].chunks(1_440).map(rms).fold(0.0, f32::max);
            assert!(
                loudest < 1.25 * settled,
                "{pitch} at {velocity}: {loudest} over {settled}"
            );
        }
    }
    taken.sort_by(f32::total_cmp);
    let (median, slowest) = (taken[taken.len() / 2], taken[taken.len() - 1]);
    assert!(median < 150.0, "median {median} ms: {taken:?}");
    assert!(slowest < 420.0, "slowest {slowest} ms: {taken:?}");
}

#[test]
fn a_soft_high_reed_holds_its_level() {
    // The breath's roughness around the note used to play the reed: these notes came and went
    // by 5 to 20 dB. A level is read over four periods, so the wave itself is not in it.
    for (model, instrument, pitch) in [
        (Model::Bagpipe, 2.0, 78),
        (Model::Bagpipe, 2.0, 84),
        (Model::Saxophone, 2.0, 85),
        (Model::Saxophone, 2.0, 87),
        (Model::Saxophone, 0.0, 80),
        (Model::Saxophone, 1.0, 75),
        (Model::Saxophone, 3.0, 68),
    ] {
        let mut player = woodwind(model, instrument);
        if model == Model::Bagpipe {
            player.set_param("drone", 0.0);
        }
        let audio = player.render(96_000, &[on(pitch, 0.2)]);
        let window = (4.0 * 48_000.0 / hz(pitch)).round() as usize;
        let levels: Vec<f32> = audio[38_400..].chunks_exact(window).map(rms).collect();
        let swing = 20.0
            * (levels.iter().copied().fold(0.0, f32::max)
                / levels.iter().copied().fold(f32::INFINITY, f32::min))
            .log10();
        assert!(swing < 5.0, "{model:?} {instrument} at {pitch}: {swing} dB");
    }
}

/// The spectral centroid of `samples` up to 16 kHz, read every 20 Hz.
fn centroid(samples: &[f32]) -> f64 {
    let (moment, total) = (2..800).map(|step| f64::from(step) * 20.0).fold(
        (0.0, 0.0),
        |(moment, total), frequency| {
            let level = windowed(samples, 48_000.0, frequency);
            (moment + frequency * level, total + level)
        },
    );
    moment / total.max(1.0e-12)
}

#[test]
fn a_handbells_rim_leads_through_the_middle_of_the_set() {
    // The recorded E6 to F#6 strike the mode an octave and a sixth up, 5 to 12 dB over the
    // fundamental, and it falls at 50 dB/s and more against the fundamental's 10 to 16. The
    // fundamental leads from A6.
    let strike = |pitch: u8| {
        let mut bell = whole(Model::Bell);
        bell.set_param("bell", 2.0);
        bell.set_param("decay", 4.0);
        bell.set_param("warble", 0.0);
        bell.render(48_000, &[on(pitch, 0.8)])
    };
    let mode = |audio: &[f32], pitch: u8, from: usize, ratios: [f64; 2]| {
        (0..=40)
            .map(|step| ratios[0] + (ratios[1] - ratios[0]) * f64::from(step) / 40.0)
            .map(|ratio| windowed(&audio[from..from + 9_600], 48_000.0, hz(pitch) * ratio))
            .fold(0.0, f64::max)
    };
    let lead = |pitch: u8| {
        let audio = strike(pitch);
        20.0 * (mode(&audio, pitch, 0, [3.2, 3.6]) / mode(&audio, pitch, 0, [0.99, 1.01])).log10()
    };
    for (pitch, range) in [(86, 6.0..20.0), (88, 5.0..15.0), (89, 5.0..18.0)] {
        let lead = lead(pitch);
        assert!(range.contains(&lead), "{pitch}: the rim leads by {lead} dB");
    }
    let last = strike(93);
    assert!(mode(&last, 93, 0, [0.99, 1.01]) > mode(&last, 93, 0, [3.2, 4.0]));
    let audio = strike(89);
    let fall = |ratios| {
        20.0 * (mode(&audio, 89, 0, ratios) / mode(&audio, 89, 19_200, ratios)).log10() / 0.4
    };
    let (rim, fundamental) = (fall([3.2, 3.6]), fall([0.99, 1.01]));
    assert!((40.0..80.0).contains(&rim), "the rim falls {rim} dB/s");
    assert!(rim > 1.5 * fundamental, "the fundamental {fundamental}");
}

#[test]
fn a_low_glockenspiel_bar_is_brilliant_struck_hard_and_plain_struck_softly() {
    // The Iowa bells in the octave from C5: at the strike the modes near seven and eleven times
    // the note stand level with it or over it at ff, and at pp both are far under it. The mode
    // at 2.76 times, struck on its node, is 36 dB down and more throughout. Read over 150 ms,
    // in which the upper two have half died away.
    for pitch in [72, 74, 76] {
        let strike = |velocity: f32| {
            let mut bars = whole(Model::Mallet);
            bars.set_param("bar", 3.0);
            bars.set_param("hardness", 0.8);
            let audio = bars.render(14_400, &[on(pitch, velocity)]);
            let over = |low: f64, high: f64| {
                let peak = |from: f64, to: f64| {
                    (0..=180)
                        .map(|step| from + (to - from) * f64::from(step) / 180.0)
                        .map(|ratio| windowed(&audio[..7_200], 48_000.0, hz(pitch) * ratio))
                        .fold(0.0, f64::max)
                };
                20.0 * (peak(low, high) / peak(0.99, 1.01)).log10()
            };
            (
                over(2.7, 2.8),
                over(6.4, 7.4),
                over(9.8, 11.6),
                centroid(&audio[..7_200]),
            )
        };
        let (node, second, third, bright) = strike(1.0);
        let (_, soft_second, soft_third, plain) = strike(0.35);
        assert!(node < -28.0, "{pitch}: 2.76x at {node} dB");
        assert!(second > -4.0, "{pitch}: 7x at {second} dB");
        assert!(third > -6.0, "{pitch}: 11x at {third} dB");
        assert!(soft_second < second - 8.0, "{pitch}: 7x soft {soft_second}");
        assert!(soft_third < third - 18.0, "{pitch}: 11x soft {soft_third}");
        assert!(bright > 1.6 * plain, "{pitch}: {bright} Hz against {plain}");
    }
}
