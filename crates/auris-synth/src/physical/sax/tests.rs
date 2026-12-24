//! Numeric guards for the four saxophones: their tuning, their dynamics, the ways they are
//! blown and what they cost.

use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
};

use super::super::{Model, Physical, Quality};
use super::{aperture, reed_flow, threshold};
use crate::level_reference::{REFERENCE_LUFS, VELOCITY, melody, render};
use crate::test_support::{Rig, band_amplitude, count_allocations, goertzel, peak, peak_db, rms};

/// Each horn's name, the lowest and highest note written for it as it sounds, and where a tune
/// on it starts.
const HORNS: [(&str, u8, u8, u8); 4] = [
    ("Alto", 49, 80, 60),
    ("Tenor", 44, 75, 53),
    ("Soprano", 56, 87, 67),
    ("Baritone", 36, 68, 41),
];

const NORMAL: f32 = 0.0;
const GROWL: f32 = 1.0;
const SUBTONE: f32 = 2.0;

/// Horn number `horn` with a steady hand and a chest that never empties.
fn steady(horn: usize) -> Physical {
    let mut instrument = Physical::new(Model::Saxophone);
    for (key, value) in [
        ("instrument", horn as f32),
        ("vibrato", 0.0),
        ("breathing", 0.0),
    ] {
        assert!(instrument.set_param_by_key(key, value), "{key}");
    }
    instrument
}

fn rig(instrument: Physical) -> Rig {
    Rig::new(Box::new(instrument), 48_000.0, 256, 2)
}

fn on(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(0, pitch, velocity)
}

fn hz(pitch: u8) -> f64 {
    f64::from(pitch_to_hz(f32::from(pitch)))
}

fn db(samples: &[f32]) -> f64 {
    20.0 * f64::from(rms(samples)).max(1.0e-12).log10()
}

/// Cents from `pitch` at which a held note's fundamental peaks, to a twentieth of one: a coarse
/// search and a fine one inside it.
fn cents_off(samples: &[f32], pitch: u8) -> f64 {
    let best = |from: f64, step: f64, count: i32| {
        (-count..=count)
            .map(|n| from + step * f64::from(n))
            .max_by(|a, b| {
                let at =
                    |cents: f64| goertzel(samples, 48_000.0, hz(pitch) * (cents / 1200.0).exp2());
                at(*a).total_cmp(&at(*b))
            })
            .unwrap()
    };
    let near = best(0.0, 2.0, 30);
    best(near, 0.05, 40)
}

/// How much of `samples` is at `hz`, through a Hann window, which keeps a note's own harmonics
/// out of what is measured between them.
fn windowed(samples: &[f32], hz: f64) -> f64 {
    let last = (samples.len() - 1) as f64;
    let shaped: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(n, sample)| {
            let turn = std::f64::consts::TAU * n as f64 / last;
            (f64::from(*sample) * (1.0 - turn.cos())) as f32
        })
        .collect();
    goertzel(&shaped, 48_000.0, hz)
}

/// Levels of the first `count` harmonics of `pitch`.
fn harmonics(samples: &[f32], pitch: u8, count: usize) -> Vec<f64> {
    (1..=count)
        .map(|n| windowed(samples, hz(pitch) * n as f64))
        .collect()
}

/// Where the power of the harmonics under 10 kHz centres, in hertz.
fn centroid(samples: &[f32], pitch: u8) -> f64 {
    let levels = harmonics(samples, pitch, (10_000.0 / hz(pitch)) as usize);
    let (mut weighted, mut total) = (0.0, 0.0);
    for (index, level) in levels.iter().enumerate() {
        weighted += level * level * hz(pitch) * (index + 1) as f64;
        total += level * level;
    }
    weighted / total
}

/// Half a second of a note half a second in, played on `horn` in `technique`.
fn held(horn: usize, technique: f32, pitch: u8, velocity: f32) -> Vec<f32> {
    let mut instrument = steady(horn);
    instrument.set_param_by_key("technique", technique);
    rig(instrument).render(48_000, &[on(pitch, velocity)])[24_000..].to_vec()
}

#[test]
fn the_controls_are_what_a_saved_project_names() {
    let instrument = Physical::new(Model::Saxophone);
    assert_eq!(instrument.descriptor().id, "auris.physical.saxophone");
    assert_eq!(instrument.descriptor().name, "Physical Saxophone");
    let own: Vec<_> = super::descriptors()
        .iter()
        .map(|param| (param.key.to_string(), param.name.to_string(), param.default))
        .collect();
    let expected = [
        ("pressure", "Breath Pressure", 0.55),
        ("reed_stiffness", "Reed Stiffness", 0.48),
        ("breath_noise", "Breath Noise", 0.14),
        ("attack", "Attack", 0.035),
        ("release", "Release", 0.07),
        ("vibrato", "Vibrato", 0.10),
        ("legato", "Legato", 0.0),
        ("technique", "Technique", 0.0),
        ("instrument", "Instrument", 0.0),
    ];
    for (found, wanted) in own.iter().zip(expected) {
        assert_eq!((found.0.as_str(), found.1.as_str(), found.2), wanted);
    }
    let rest: Vec<_> = own[9..].iter().map(|param| param.0.as_str()).collect();
    assert_eq!(rest, ["breathing", "lung_capacity", "key_noise"]);
    let choices = |key: &str| instrument.descriptor_for_key(key).unwrap().choices.to_vec();
    assert_eq!(choices("instrument"), HORNS.map(|horn| horn.0));
    assert_eq!(choices("technique"), ["Normal", "Growl", "Subtone"]);
}

#[test]
fn a_curved_facing_shuts_the_reed_gradually_and_a_flat_one_at_once() {
    // At the pressure that would shut a flat reed, one on a curved facing still has a slit.
    let (soft, hard) = (aperture(0.9, 1.0).0, aperture(0.03, 1.0).0);
    assert!((soft - 0.45).abs() < 1.0e-6 && hard < 0.02, "{soft} {hard}");
    for lay in [0.03_f32, 0.3, 0.9] {
        let mut before = f32::INFINITY;
        for step in -20..=60 {
            let across = step as f32 * 0.05;
            let (open, slope) = aperture(lay, across);
            assert!(open > 0.0 && open < before && slope < 0.0);
            before = open;
        }
    }
}

#[test]
fn the_reeds_flow_balances_the_pressure_it_leaves() {
    for embouchure in [0.05_f32, 0.28, 0.5] {
        for lay in [0.03_f32, 0.9] {
            let mut guess = 0.0;
            for step in -40..=60 {
                let unloaded = step as f32 * 0.05;
                let (flow, root) = reed_flow(embouchure, lay, unloaded, guess);
                guess = root;
                let left = root * root.abs() + flow - unloaded;
                assert!(
                    left.abs() < 1.0e-4,
                    "{embouchure} {lay} {unloaded}: {left} unaccounted for"
                );
            }
        }
    }
}

#[test]
fn a_leakier_horn_needs_more_breath_to_sound() {
    let mut before = 0.0;
    for lost in [0.05, 0.10, 0.20, 0.30] {
        let needed = threshold(0.56, 0.3, lost);
        assert!(needed > before && (0.3..0.9).contains(&needed), "{needed}");
        before = needed;
    }
}

#[test]
fn every_horn_is_in_tune_across_its_range_at_every_dynamic() {
    let mut worst = [0.0_f64; 4];
    for (horn, (name, low, high, _)) in HORNS.into_iter().enumerate() {
        for pitch in (low..=high).step_by(4).chain([high]) {
            for (velocity, pressure) in [
                (0.2, 0.55),
                (0.6, 0.55),
                (1.0, 0.55),
                (0.9, 0.2),
                (0.9, 0.9),
            ] {
                let mut instrument = steady(horn);
                instrument.set_param_by_key("pressure", pressure);
                let audio = rig(instrument).render(48_000, &[on(pitch, velocity)]);
                let settled = &audio[16_000..];
                assert!(db(settled) > -60.0, "{name} {pitch} at {velocity}: silent");
                let cents = cents_off(settled, pitch);
                worst[horn] = worst[horn].max(cents.abs());
                assert!(
                    cents.abs() < 4.0,
                    "{name} {pitch} at velocity {velocity}, pressure {pressure}: {cents:.2} cents"
                );
            }
        }
    }
    println!("furthest off the note, in cents: {worst:.2?}");
}

#[test]
fn every_horn_plays_in_tune_well_outside_its_own_range() {
    for (horn, (name, ..)) in HORNS.into_iter().enumerate() {
        for pitch in [28_u8, 36, 48, 60, 72, 84, 96] {
            for velocity in [0.3, 1.0] {
                let audio = held(horn, NORMAL, pitch, velocity);
                let cents = cents_off(&audio, pitch);
                assert!(
                    cents.abs() < 4.5,
                    "{name} {pitch} at {velocity}: {cents:.2} cents"
                );
            }
        }
    }
}

#[test]
fn the_whole_keyboard_and_the_widest_bends_stay_finite_and_bounded() {
    let mut top = 0.0_f32;
    for (horn, (name, ..)) in HORNS.into_iter().enumerate() {
        for technique in [NORMAL, GROWL, SUBTONE] {
            for pitch in (0..=127_u8).step_by(9).chain([127]) {
                let mut instrument = steady(horn);
                instrument.set_param_by_key("technique", technique);
                instrument.set_param_by_key("pressure", 1.0);
                let bend = |frame, semitones| NoteEvent::PitchBend { frame, semitones };
                let audio = rig(instrument).render(
                    12_000,
                    &[on(pitch, 1.0), bend(3_000, 24.0), bend(7_000, -24.0)],
                );
                top = top.max(peak(&audio));
                assert!(
                    audio.iter().all(|sample| sample.is_finite()) && peak(&audio) < 2.0,
                    "{name} {pitch} in technique {technique} peaks at {}",
                    peak(&audio)
                );
            }
        }
    }
    println!("loudest peak anywhere: {top:.2}");
}

#[test]
fn nonsense_from_the_host_is_survived() {
    let keys: Vec<_> = super::descriptors()
        .iter()
        .map(|param| param.key.to_string())
        .collect();
    for rate in [8_000.0, 22_050.0, 192_000.0, f64::MAX] {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
            let mut instrument = Physical::new(Model::Saxophone);
            instrument.prepare(&PrepareContext::new(rate, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, rate);
            let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
            instrument.process(&[on(60, 0.8)], &mut buffer, &ctx);
            for key in &keys {
                instrument.set_param_by_key(key, value);
                let bend = NoteEvent::PitchBend {
                    frame: 10,
                    semitones: value,
                };
                instrument.process(&[bend, on(72, value)], &mut buffer, &ctx);
                let finite = buffer
                    .iter_channels()
                    .all(|channel| channel.iter().all(|sample| sample.is_finite()));
                assert!(finite, "{key} at {value}, {rate} Hz");
            }
        }
    }
}

#[test]
fn a_horn_brightens_and_swells_the_harder_it_is_blown() {
    for (horn, (name, low, high, _)) in HORNS.into_iter().enumerate() {
        for pitch in [low + 5, u8::midpoint(low, high), high - 4] {
            let takes = [0.25, 0.65, 1.0].map(|velocity| held(horn, NORMAL, pitch, velocity));
            let [pp, mf, ff] = takes.each_ref().map(|take| centroid(take, pitch));
            assert!(
                pp * 1.03 < mf && mf * 1.03 < ff,
                "{name} {pitch}: pp {pp:.0} Hz, mf {mf:.0} Hz, ff {ff:.0} Hz"
            );
            let span = db(&takes[2]) - db(&takes[0]);
            assert!((10.0..25.0).contains(&span), "{name} {pitch}: {span} dB");
        }
    }
}

#[test]
fn a_loud_note_has_every_harmonic_and_no_buzz_on_top() {
    for (horn, (name, low, _, _)) in HORNS.into_iter().enumerate() {
        let pitch = low + 9;
        let audio = held(horn, NORMAL, pitch, 1.0);
        let levels = harmonics(&audio, pitch, (18_000.0 / hz(pitch)) as usize);
        let loudest = levels.iter().copied().fold(0.0, f64::max);
        // Even and odd alike: a cone, where a clarinet has every other one missing.
        for n in [1, 2, 3, 4] {
            let level = 20.0 * (levels[n - 1] / loudest).log10();
            assert!(level > -14.0, "{name} {pitch}: H{n} is at {level:.1} dB");
        }
        let power = |levels: &[f64]| levels.iter().map(|level| level * level).sum::<f64>();
        let split = (5_000.0 / hz(pitch)) as usize;
        let top = 10.0 * (power(&levels[split..]) / power(&levels)).log10();
        assert!(top < -30.0, "{name} {pitch}: {top:.1} dB above 5 kHz");
    }
}

#[test]
fn a_soft_note_is_warm() {
    for (horn, (name, low, high, _)) in HORNS.into_iter().enumerate() {
        let pitch = u8::midpoint(low, high) + 2;
        let levels = harmonics(&held(horn, NORMAL, pitch, 0.2), pitch, 12);
        let warm = levels[..2].iter().map(|level| level * level).sum::<f64>();
        let rest = levels[4..].iter().map(|level| level * level).sum::<f64>();
        assert!(
            warm > 10.0 * rest,
            "{name} {pitch}: {:.1} dB between the first two and those past the fourth",
            10.0 * (warm / rest).log10()
        );
    }
}

/// How strong the strongest pair of sidebands a growl of 55 to 95 Hz puts beside the
/// fundamental is, against it, and how far away it stands.
fn sidebands(audio: &[f32], pitch: u8) -> (f64, i32) {
    let centre = hz(pitch);
    let carrier = goertzel(audio, 48_000.0, centre);
    (55..=95)
        .map(|away| {
            let at = |hz: f64| goertzel(audio, 48_000.0, hz) / carrier;
            let pair = at(centre - f64::from(away)).min(at(centre + f64::from(away)));
            (pair, away)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

#[test]
fn a_growl_puts_a_throats_sidebands_beside_the_note() {
    for (horn, (name, low, high, _)) in HORNS.into_iter().enumerate() {
        let pitch = u8::midpoint(low, high);
        let growled = held(horn, GROWL, pitch, 0.8);
        let (growl, away) = sidebands(&growled, pitch);
        let (plain, _) = sidebands(&held(horn, NORMAL, pitch, 0.8), pitch);
        let (subtone, _) = sidebands(&held(horn, SUBTONE, pitch, 0.8), pitch);
        assert!(
            growl > 0.08 && growl > 8.0 * plain && growl > 4.0 * subtone,
            "{name}: growl {growl:.3}, plain {plain:.3}, subtone {subtone:.3}"
        );
        assert!((66..=80).contains(&away), "{name}: {away} Hz away");
        let cents = cents_off(&growled, pitch);
        assert!(cents.abs() < 4.5, "{name}: growled {cents:.2} cents off");
    }
}

#[test]
fn a_subtone_is_darker_and_has_more_breath_in_it() {
    for (horn, (name, low, _, _)) in HORNS.into_iter().enumerate() {
        let pitch = low + 7;
        let (plain, subtone) = (
            held(horn, NORMAL, pitch, 0.6),
            held(horn, SUBTONE, pitch, 0.6),
        );
        let (plain_centre, centre) = (centroid(&plain, pitch), centroid(&subtone, pitch));
        assert!(
            centre < 0.9 * plain_centre,
            "{name}: {centre:.0} Hz against {plain_centre:.0}"
        );
        // Between two harmonics there is nothing but breath.
        let breath = |audio: &[f32]| {
            let near = [-9.0, -5.0, 0.0, 5.0, 9.0]
                .map(|off| windowed(audio, hz(pitch) * 1.5 + off).powi(2));
            (near.iter().sum::<f64>() / 5.0).sqrt() / f64::from(rms(audio))
        };
        assert!(
            breath(&subtone) > 1.5 * breath(&plain),
            "{name}: breath {} against {}",
            breath(&subtone),
            breath(&plain)
        );
    }
}

#[test]
fn a_soft_note_speaks_within_ninety_milliseconds() {
    for (horn, (name, low, high, _)) in HORNS.into_iter().enumerate() {
        for pitch in (low..=high).step_by(6).chain([high]) {
            let audio = rig(steady(horn)).render(48_000, &[on(pitch, 0.25)]);
            let settled = rms(&audio[24_000..]);
            let spoke = audio
                .chunks(240)
                .position(|chunk| rms(chunk) > 0.5 * settled)
                .unwrap();
            assert!(spoke * 5 < 90, "{name} {pitch}: {} ms", spoke * 5);
        }
    }
}

#[test]
fn a_slur_moves_one_reed_to_the_new_note_without_stopping_it() {
    for (horn, (name, _, _, root)) in HORNS.into_iter().enumerate() {
        for leap in [1_u8, 7, 12] {
            let mut instrument = steady(horn);
            instrument.set_param_by_key("legato", 1.0);
            let mut line = rig(instrument);
            let before = line.render(24_000, &[on(root, 0.8)]);
            let after = line.render(48_000, &[on(root + leap, 0.8)]);
            assert_eq!(line.instrument.active_voices(), 1, "{name} +{leap}");
            let quietest = after.chunks(480).map(db).fold(f64::INFINITY, f64::min);
            assert!(
                quietest > db(&before[12_000..]) - 15.0,
                "{name} +{leap}: falls to {quietest:.1} dB"
            );
            // The ear had the last note's resonance in it, and must not have trimmed by that.
            let early = cents_off(&after[4_800..16_800], root + leap);
            let late = cents_off(&after[24_000..], root + leap);
            assert!(
                early.abs() < 8.0 && late.abs() < 4.0,
                "{name} +{leap}: {early:.2} cents, then {late:.2}"
            );
            line.render(
                48_000,
                &[NoteEvent::NoteOff {
                    frame: 0,
                    key: root + leap,
                }],
            );
            // A bore this long rings for a while under what can be heard.
            line.render(
                96_000,
                &[NoteEvent::NoteOff {
                    frame: 0,
                    key: root,
                }],
            );
            assert_eq!(line.instrument.active_voices(), 0, "{name} +{leap}");
        }
    }
}

#[test]
fn the_vibrato_blooms_after_the_note_has_begun() {
    let mut instrument = steady(0);
    instrument.set_param_by_key("vibrato", 0.3);
    let audio = rig(instrument).render(96_000, &[on(65, 0.7)]);
    // How far the level swings between fiftieths of a second.
    let swing = |samples: &[f32]| {
        let levels = samples.chunks(960).map(db);
        levels.clone().fold(f64::MIN, f64::max) - levels.fold(f64::MAX, f64::min)
    };
    let (early, late) = (swing(&audio[4_800..12_480]), swing(&audio[48_000..67_200]));
    assert!(
        late > 1.0 && late > 2.0 * early,
        "{early:.2} dB to {late:.2} dB"
    );
}

#[test]
fn every_horn_plays_a_tune_at_the_packs_loudness() {
    for (horn, (name, _, _, root)) in HORNS.into_iter().enumerate() {
        let mut instrument = Physical::new(Model::Saxophone);
        instrument.set_param_by_key("instrument", horn as f32);
        let audio = render(&mut instrument, &melody(root, VELOCITY));
        let lufs = auris_dsp::loudness::integrated_lufs(&audio).unwrap();
        let top = audio
            .iter_channels()
            .map(peak_db)
            .fold(f32::NEG_INFINITY, f32::max);
        println!("{name}: {lufs:.2} LUFS, peak {top:.2} dBFS");
        assert!((lufs - REFERENCE_LUFS).abs() < 0.4, "{name}: {lufs} LUFS");
        assert!(top < -1.5, "{name} peaks at {top} dBFS");
    }
}

#[test]
fn a_player_runs_out_of_breath_and_starts_again_in_tune() {
    for (horn, (name, _, _, root)) in HORNS.into_iter().enumerate() {
        let mut instrument = steady(horn);
        instrument.set_param_by_key("breathing", 1.0);
        instrument.set_param_by_key("breath_noise", 0.0);
        let audio = rig(instrument).render(48_000 * 28, &[on(root, 1.0)]);
        let full = db(&audio[48_000..96_000]);
        let quiet: Vec<_> = audio
            .chunks(960)
            .enumerate()
            .skip(50)
            .filter(|(_, chunk)| db(chunk) < full - 20.0)
            .map(|(index, _)| index)
            .collect();
        let at = *quiet.first().expect("a breath") as f64 * 0.02;
        assert!((10.0..25.0).contains(&at), "{name} breathes at {at} s");
        let resumed = quiet.iter().zip(quiet[0]..).take_while(|(a, b)| **a == *b);
        let gap = resumed.count();
        assert!((8..50).contains(&gap), "{name}: {} ms", gap * 20);
        let from = (quiet[0] + gap + 15) * 960;
        let after = &audio[from..from + 36_000];
        assert!((db(after) - full).abs() < 2.0, "{name}: {}", db(after));
        let cents = cents_off(after, root);
        assert!(cents.abs() < 4.5, "{name}: {cents:.2} cents after a breath");
    }
}

#[test]
fn the_breath_in_the_tone_is_as_loud_at_every_rate() {
    let breath = |rate: f64| {
        let take = |noise: f32| {
            let mut instrument = steady(0);
            instrument.set_param_by_key("technique", SUBTONE);
            instrument.set_param_by_key("breath_noise", noise);
            let mut rig = Rig::new(Box::new(instrument), rate, 256, 2);
            rig.render((rate * 1.5) as usize, &[on(72, 0.5)])[(rate * 0.5) as usize..].to_vec()
        };
        // Half way between the first harmonic and the second.
        20.0 * (band_amplitude(&take(0.5), rate, hz(72) * 1.5) / f64::from(rms(&take(0.0)))).log10()
    };
    let levels = [44_100.0, 48_000.0, 96_000.0, 192_000.0].map(breath);
    let spread = levels.iter().copied().fold(f64::MIN, f64::max)
        - levels.iter().copied().fold(f64::MAX, f64::min);
    assert!(spread < 4.0, "{levels:.1?}");
}

#[test]
fn no_horn_depends_on_the_block_size_or_allocates() {
    for horn in 0..HORNS.len() {
        for technique in [NORMAL, GROWL, SUBTONE] {
            let build = || {
                let mut instrument = Physical::new(Model::Saxophone);
                instrument.set_param_by_key("instrument", horn as f32);
                instrument.set_param_by_key("technique", technique);
                instrument.set_param_by_key("legato", 1.0);
                instrument
            };
            let events = [
                NoteEvent::note_on(73, 60, 0.9),
                NoteEvent::note_on(1_301, 67, 0.5),
                NoteEvent::PitchBend {
                    frame: 2_000,
                    semitones: 0.5,
                },
                NoteEvent::NoteOff {
                    frame: 3_333,
                    key: 67,
                },
                NoteEvent::NoteOff {
                    frame: 6_100,
                    key: 60,
                },
            ];
            let takes = [32, 250, 1_024].map(|block| {
                Rig::new(Box::new(build()), 48_000.0, block, 2).render_stereo(9_000, &events)
            });
            assert!(peak(&takes[0].0) > 0.0);
            assert!(takes[0] == takes[1] && takes[0] == takes[2], "horn {horn}");

            let mut instrument = build();
            instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, 48_000.0);
            let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
            let id = |key: &str| instrument.descriptor_for_key(key).unwrap().id;
            let (quality, kind) = (id("quality"), id("instrument"));
            let allocations = count_allocations(|| {
                for (step, quality_now) in [Quality::Draft, Quality::Standard, Quality::High]
                    .into_iter()
                    .cycle()
                    .take(60)
                    .enumerate()
                {
                    instrument.set_param(quality, quality_now.value());
                    instrument.set_param(kind, (step % 4) as f32);
                    let key = 30 + step as u8;
                    let release = NoteEvent::NoteOff {
                        frame: 200,
                        key: key - 2,
                    };
                    instrument.process(&[on(key, 0.9), release], &mut buffer, &ctx);
                }
                instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
                instrument.reset();
            });
            assert_eq!(allocations, 0, "horn {horn} technique {technique}");
        }
    }
}
