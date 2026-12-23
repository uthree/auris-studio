use super::*;
use crate::test_support::{band_amplitude, count_allocations, peak, rms};

const RATE: f64 = 48_000.0;
const TONEWHEEL: f32 = 0.0;
const PIPE: f32 = 1.0;
const ACCORDION: f32 = 2.0;
const HARMONICA: f32 = 3.0;
const MELODICA: f32 = 4.0;
const CATHEDRAL: f32 = 5.0;
const COMBO: f32 = 6.0;
const HOUSE: f32 = 7.0;
const KINDS: [f32; 8] = [
    TONEWHEEL, PIPE, ACCORDION, HARMONICA, MELODICA, CATHEDRAL, COMBO, HOUSE,
];

fn note(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(frame, pitch, velocity)
}

fn off(frame: u32, key: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame, key }
}

fn controller(frame: u32, number: u8, value: f32) -> NoteEvent {
    NoteEvent::Controller {
        frame,
        number,
        value,
    }
}

/// Renders `frames` frames in `block`-frame blocks and returns every channel.
fn render(
    organ: &mut Organ,
    frames: usize,
    block: usize,
    channels: usize,
    events: &[NoteEvent],
) -> Vec<Vec<f32>> {
    let mut result = vec![Vec::with_capacity(frames); channels];
    let mut buffer = AudioBuffer::new(channels, block, RATE);
    for start in (0..frames).step_by(block) {
        let count = block.min(frames - start);
        buffer.set_frame_count(count);
        for channel in buffer.channels_mut() {
            channel.fill(99.0);
        }
        let events: Vec<_> = events
            .iter()
            .filter(|event| (start..start + count).contains(&(event.frame() as usize)))
            .map(|event| event.with_frame(event.frame() - start as u32))
            .collect();
        organ.process(
            &events,
            &mut buffer,
            &ProcessContext::realtime(RATE, count, start as u64, 120.0, true),
        );
        for (index, channel) in result.iter_mut().enumerate() {
            channel.extend_from_slice(buffer.channel(index));
        }
    }
    result
}

/// The mono render: what the instrument is from in front.
fn mono(organ: &mut Organ, frames: usize, events: &[NoteEvent]) -> Vec<f32> {
    render(organ, frames, 512, 1, events).remove(0)
}

fn prepared(kind: f32) -> Organ {
    let mut organ = Organ::new();
    assert!(organ.set_param_by_key("instrument", kind));
    organ.prepare(&PrepareContext::new(RATE, 512, 2));
    organ
}

/// Sets parameters as a patch that was there all along: nothing is left gliding to them.
fn set(organ: &mut Organ, values: &[(&str, f32)]) {
    for (key, value) in values {
        assert!(organ.set_param_by_key(key, *value), "no parameter `{key}`");
    }
    organ.settle_controls();
}

/// A tonewheel organ with nothing but its drawbars: no click, percussion, chorus or warmth.
fn bare_tonewheel() -> Organ {
    let mut organ = prepared(TONEWHEEL);
    set(
        &mut organ,
        &[
            ("click", 0.0),
            ("percussion", 0.0),
            ("chorus", 0.0),
            ("drive", 0.0),
            ("vibrato", 0.0),
        ],
    );
    organ
}

/// Amplitude of `samples` at `hz` under a Hann window, which keeps a strong neighbour out.
fn windowed(samples: &[f32], hz: f64) -> f64 {
    let length = samples.len() as f64;
    let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);
    for (index, sample) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (std::f64::consts::TAU * index as f64 / length).cos();
        let angle = std::f64::consts::TAU * hz * index as f64 / RATE;
        real += window * f64::from(*sample) * angle.cos();
        imaginary += window * f64::from(*sample) * angle.sin();
    }
    4.0 * real.hypot(imaginary) / length
}

/// Where a sound sits, from -1 hard left to 1 hard right: how much of its mid is in its side.
fn placement(left: &[f32], right: &[f32]) -> f64 {
    let (mut along, mut power) = (0.0_f64, 0.0_f64);
    for (l, r) in left.iter().zip(right) {
        let (mid, side) = (f64::from(l + r), f64::from(r - l));
        along += mid * side;
        power += mid * mid;
    }
    along / power.max(1.0e-30)
}

/// Level of the side signal against the mid signal.
fn side_share(channels: &[Vec<f32>]) -> f32 {
    let side: Vec<f32> = channels[0]
        .iter()
        .zip(&channels[1])
        .map(|(l, r)| r - l)
        .collect();
    let mid: Vec<f32> = channels[0]
        .iter()
        .zip(&channels[1])
        .map(|(l, r)| r + l)
        .collect();
    rms(&side) / rms(&mid).max(1.0e-12)
}

/// Hertz of the wheel drawbar `index` reaches from `key`.
fn drawbar_hz(key: i32, index: usize) -> f32 {
    let limit = FOLD_LIMIT * RATE as f32;
    wheel_hz(fold(
        key - WHEEL_BASE + DRAWBARS[index].semitones,
        limit,
        FOLD_MARGIN,
    ))
}

#[test]
fn the_parameters_are_the_documented_ones() {
    let organ = Organ::new();
    assert_eq!(organ.descriptor().id, "auris.physical.organ");
    assert_eq!(organ.descriptor().name, "Physical Organ");
    assert_eq!(organ.descriptor().category, PluginCategory::Synth);
    let expected: [(&str, &str, f32, f32, f32); 14] = [
        ("instrument", "Instrument", 0.0, 7.0, 0.0),
        ("sub_drawbars", "Sub Drawbars", 0.0, 1.0, 0.55),
        ("foundation", "Foundation", 0.0, 1.0, 0.90),
        ("upper_drawbars", "Upper Drawbars", 0.0, 1.0, 0.45),
        ("mixture", "Mixture", 0.0, 1.0, 0.22),
        ("percussion", "Percussion", 0.0, 2.0, 1.0),
        ("click", "Key Click", 0.0, 1.0, 0.35),
        ("drive", "Drive", 0.0, 1.0, 0.20),
        ("chorus", "Chorus", 0.0, 1.0, 0.35),
        ("vibrato", "Vibrato", 0.0, 0.5, 0.05),
        ("width", "Stereo Width", 0.0, 1.0, 0.75),
        ("attack", "Attack", 0.001, 0.5, 0.006),
        ("release", "Release", 0.005, 1.5, 0.045),
        ("level", "Level", -60.0, 6.0, -9.0),
    ];
    assert_eq!(organ.parameters().len(), expected.len());
    for (index, (descriptor, (key, name, min, max, default))) in
        organ.parameters().iter().zip(expected).enumerate()
    {
        assert_eq!(descriptor.id.index(), index, "id of `{key}`");
        assert_eq!(descriptor.key, key);
        assert_eq!(descriptor.name, name);
        assert_eq!((descriptor.min, descriptor.max), (min, max), "{key}");
        assert_eq!(descriptor.default, default, "{key}");
        assert_eq!(organ.param(descriptor.id), default, "{key}");
    }
    let choices = |key: &str| -> Vec<String> {
        let descriptor = organ.parameters().iter().find(|d| d.key == key).unwrap();
        assert_eq!(descriptor.unit, ParamUnit::Choice);
        descriptor.choices.iter().map(|c| c.to_string()).collect()
    };
    assert_eq!(
        choices("instrument"),
        [
            "Tonewheel",
            "Pipe",
            "Accordion",
            "Harmonica",
            "Melodica",
            "Cathedral",
            "Combo",
            "House"
        ]
    );
    assert_eq!(
        choices("percussion"),
        ["Off", "2nd Harmonic", "3rd Harmonic"]
    );
    assert_eq!(
        organ.parameters()[P_VIBRATO as usize].unit,
        ParamUnit::Semitones
    );
    assert_eq!(
        organ.parameters()[P_ATTACK as usize].unit,
        ParamUnit::Seconds
    );
    assert_eq!(
        organ.parameters()[P_LEVEL as usize].unit,
        ParamUnit::Decibels
    );
}

#[test]
fn the_wheels_turn_at_the_gear_trains_frequencies() {
    // A is the one note the gears land on exactly.
    assert_eq!(wheel_hz(46), 440.0);
    assert!((wheel_hz(1) - 32.692).abs() < 0.001, "{}", wheel_hz(1));
    assert!((wheel_hz(85) - 4_189.09).abs() < 0.01, "{}", wheel_hz(85));
    assert!((wheel_hz(91) - 5_924.57).abs() < 0.01, "{}", wheel_hz(91));
    // The drawbars' pitches are other wheels, so they are equal temperament's intervals within
    // what the gears can cut, and not the harmonics' own: 1.4983 for the fifth and not 1.5.
    let expected = [0.5, 1.4983, 1.0, 2.0, 2.9966, 4.0, 5.0397, 5.9932, 8.0];
    for own in 13..=55 {
        for (drawbar, expected) in DRAWBARS.iter().zip(expected) {
            let ratio = wheel_hz(own + drawbar.semitones) / wheel_hz(own);
            // The top seven wheels borrow other notes' gears and are a few cents out for it.
            let tolerance = if own + drawbar.semitones > 84 {
                0.003
            } else {
                0.001
            };
            assert!(
                (ratio / expected - 1.0).abs() < tolerance,
                "wheel {own} + {}: {ratio}",
                drawbar.semitones
            );
        }
    }
    assert!((wheel_hz(85) / wheel_hz(73) - 2.0021).abs() < 0.0002);
    let fifths: f32 = (13..=55)
        .map(|w| wheel_hz(w + 7) / wheel_hz(w))
        .sum::<f32>()
        / 43.0;
    assert!((fifths - 1.4983).abs() < 0.0003, "{fifths}");
    let thirds: f32 = (13..=55)
        .map(|w| wheel_hz(w + 28) / wheel_hz(w))
        .sum::<f32>()
        / 43.0;
    assert!((thirds - 5.0397).abs() < 0.002, "{thirds}");
}

#[test]
fn each_drawbar_group_sets_the_level_of_its_wheels() {
    let steady = |values: &[(&str, f32)]| {
        let mut organ = bare_tonewheel();
        set(
            &mut organ,
            &[
                ("sub_drawbars", 1.0),
                ("foundation", 1.0),
                ("upper_drawbars", 1.0),
                ("mixture", 1.0),
            ],
        );
        set(&mut organ, values);
        mono(&mut organ, 60_000, &[note(0, 69, 1.0)])[12_000..].to_vec()
    };
    let level = |audio: &[f32], index: usize| windowed(audio, f64::from(drawbar_hz(69, index)));

    let full = steady(&[]);
    let eight = level(&full, 2);
    assert!(eight > 0.01, "the 8' wheel is at {eight}");
    for (index, drawbar) in DRAWBARS.iter().enumerate() {
        let hertz = drawbar_hz(69, index);
        let expected =
            f64::from(drawbar.weight * taper(hertz) / (DRAWBARS[2].weight * taper(440.0)));
        let measured = level(&full, index) / eight;
        assert!(
            (measured / expected - 1.0).abs() < 0.05,
            "drawbar {index} at {hertz} Hz: {measured}, expected {expected}"
        );
    }
    // The fifth is the gear train's, eight tenths of a hertz under the pure one.
    assert!((drawbar_hz(69, 1) - 659.2).abs() < 0.01);
    assert!(windowed(&full, 659.2) > windowed(&full, 660.0) * 1.5);

    let groups = [
        ("sub_drawbars", [0, 1].as_slice()),
        ("foundation", &[2, 3]),
        ("upper_drawbars", &[4, 5]),
        ("mixture", &[6, 7, 8]),
    ];
    for (key, wheels) in groups {
        // Half way in is nine decibels down, and pushed home the wheels are gone.
        let half = steady(&[(key, 0.5)]);
        let none = steady(&[(key, 0.0)]);
        for &index in wheels {
            let ratio = level(&half, index) / level(&full, index);
            assert!(
                (ratio - 0.3536).abs() < 0.02,
                "{key} wheel {index}: {ratio}"
            );
            assert!(
                level(&none, index) < level(&full, index) * 0.02,
                "{key} wheel {index} is still there"
            );
        }
        // The other groups stay where they were.
        for index in (0..WHEELS).filter(|index| !wheels.contains(index)) {
            let ratio = level(&none, index) / level(&full, index);
            assert!(
                (ratio - 1.0).abs() < 0.08,
                "{key} moved wheel {index}: {ratio}"
            );
        }
    }
}

#[test]
fn the_top_of_the_keyboard_folds_back_under_the_sample_rates_limit() {
    for rate in [
        8_000.0, 11_025.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0,
    ] {
        for bend in [0.0, 12.0, 24.0] {
            let mut organ = Organ::new();
            organ.prepare(&PrepareContext::new(rate, 64, 2));
            organ.handle_event(&NoteEvent::PitchBend {
                frame: 0,
                semitones: bend,
            });
            for key in 0..=127_u8 {
                organ.handle_event(&note(0, key, 1.0));
                let voice = organ
                    .voices
                    .iter()
                    .find(|voice| voice.envelope.is_active() && voice.pitch == f32::from(key))
                    .expect("a voice for the key");
                let bent = (bend / 12.0).exp2();
                for partial in &voice.partials[..voice.count] {
                    let hertz = partial.ratio * voice.hertz * bent;
                    // The lowest octave of wheels has nowhere lower to go, and is far below
                    // any rate's limit unless a bend carries it there.
                    assert!(
                        hertz <= FOLD_LIMIT * rate as f32 || hertz <= 62.0 * bent,
                        "key {key} at {rate} Hz bent {bend}: a wheel at {hertz} Hz"
                    );
                    assert!(hertz > 30.0, "key {key}: a wheel at {hertz} Hz");
                }
                organ.handle_event(&NoteEvent::AllSoundOff { frame: 0 });
                organ.reset();
                organ.handle_event(&NoteEvent::PitchBend {
                    frame: 0,
                    semitones: bend,
                });
            }
        }
    }
    // At 48 kHz the fold is the generator's own: nothing above its ninety-first wheel.
    let mut organ = prepared(TONEWHEEL);
    organ.handle_event(&note(0, 108, 1.0));
    let voice = &organ.voices[0];
    let highest = voice.partials[..WHEELS]
        .iter()
        .map(|partial| partial.ratio * voice.hertz)
        .fold(0.0_f32, f32::max);
    assert!(highest > 4_000.0, "{highest}");
    assert!(highest <= wheel_hz(91) * 1.001);

    // And what a bend then carries past the limit fades out before it can alias.
    let mut organ = bare_tonewheel();
    let audio = mono(
        &mut organ,
        24_000,
        &[
            note(0, 108, 1.0),
            NoteEvent::PitchBend {
                frame: 4_800,
                semitones: 24.0,
            },
        ],
    );
    assert!(peak(&audio[..4_800]) > 0.01);
    assert!(audio.iter().all(|sample| sample.is_finite()));
    // A wheel at 5.9 kHz bent two octaves would land at 23.7 kHz: its alias would be at 300 Hz.
    let folded = RATE - f64::from(wheel_hz(91)) * 4.0;
    assert!(windowed(&audio[9_600..], folded.abs()) < 1.0e-4);
}

#[test]
fn percussion_is_a_decaying_harmonic_on_the_first_key_of_a_phrase() {
    let percussive = |choice: f32, events: &[NoteEvent]| {
        let mut organ = bare_tonewheel();
        // No drawbars: what sounds is the percussion and the leakage under it.
        set(
            &mut organ,
            &[
                ("percussion", choice),
                ("sub_drawbars", 0.0),
                ("foundation", 0.0),
                ("upper_drawbars", 0.0),
                ("mixture", 0.0),
            ],
        );
        mono(&mut organ, 36_000, events)
    };
    let (second, third) = (f64::from(wheel_hz(58)), f64::from(wheel_hz(65)));
    let held = [note(0, 69, 1.0)];

    let audio = percussive(1.0, &held);
    let early = windowed(&audio[480..1_920], second);
    let late = windowed(&audio[9_600..11_040], second);
    let fall = 20.0 * (early / late).log10();
    assert!(early > 0.02, "the percussion starts at {early}");
    // 190 ms at a 78 ms time constant.
    assert!((fall - 21.2).abs() < 2.5, "it falls {fall} dB in 190 ms");
    assert!(
        windowed(&audio[480..1_920], third) < early * 0.05,
        "the second-harmonic percussion sounds the third"
    );
    assert!(windowed(&audio[28_800..], second) < early * 0.001);

    let audio = percussive(2.0, &held);
    let twelfth = windowed(&audio[480..1_920], third);
    assert!(
        twelfth > 0.02,
        "the third-harmonic percussion is at {twelfth}"
    );
    assert!(windowed(&audio[480..1_920], second) < twelfth * 0.05);

    let audio = percussive(0.0, &held);
    assert!(windowed(&audio[480..1_920], second) < early * 0.01);
    assert!(windowed(&audio[480..1_920], third) < early * 0.01);

    // A second key under a held one gets none; let everything go first and it does.
    let octave = f64::from(wheel_hz(72 - WHEEL_BASE + 12));
    let legato = percussive(1.0, &[note(0, 69, 1.0), note(24_000, 72, 1.0)]);
    let detached = percussive(
        1.0,
        &[note(0, 69, 1.0), off(12_000, 69), note(24_000, 72, 1.0)],
    );
    let (tied, struck) = (
        windowed(&legato[24_480..25_920], octave),
        windowed(&detached[24_480..25_920], octave),
    );
    assert!(
        struck > 0.02,
        "the detached note's percussion is at {struck}"
    );
    assert!(tied < struck * 0.02, "legato {tied}, detached {struck}");
}

/// What Key Click adds to a note struck at `frame`: the render with it less the one without.
fn click_of(kind: f32, frame: u32, velocity: f32, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let play = |click: f32| {
        let mut organ = prepared(kind);
        set(
            &mut organ,
            &[
                ("click", click),
                ("percussion", 0.0),
                ("chorus", 0.0),
                ("vibrato", 0.0),
            ],
        );
        mono(
            &mut organ,
            frames,
            &[note(frame, 60, velocity), off(frame + 9_600, 60)],
        )
    };
    let (with, without) = (play(1.0), play(0.0));
    let difference = with.iter().zip(&without).map(|(a, b)| a - b).collect();
    (difference, without)
}

#[test]
fn key_contacts_click_as_they_close_and_again_as_they_open() {
    let (click, plain) = click_of(TONEWHEEL, 100, 1.0, 16_000);
    let steady = peak(&plain[4_900..9_600]);
    assert!(click[..100].iter().all(|sample| *sample == 0.0));
    let closing = peak(&click[100..580]);
    assert!(
        closing > steady * 0.05,
        "the contacts close at {closing} against a note at {steady}"
    );
    assert!(closing < steady * 3.0, "{closing} against {steady}");
    // Nine contacts are all down within a millisecond and a half at this velocity, and each
    // has done bouncing six tenths of a millisecond later; then there is only the note.
    assert!(peak(&click[2_500..9_700]) < closing * 0.01);
    let opening = peak(&click[9_700..10_180]);
    assert!(opening > closing * 0.1, "they open at {opening}");
    assert!(opening < closing, "an opening contact is the quieter one");
    assert!(peak(&click[12_000..]) < closing * 0.001);

    // The click is high in the spectrum: a band-passed transient, not a thump.
    let band = |hz: f64| band_amplitude(&click[100..580], RATE, hz);
    assert!(
        band(2_800.0) > band(250.0) * 3.0,
        "{} {}",
        band(2_800.0),
        band(250.0)
    );

    // A soft touch takes three times as long to bring the contacts down.
    let (soft, _) = click_of(TONEWHEEL, 100, 0.1, 16_000);
    let late = |audio: &[f32]| peak(&audio[100 + 150..100 + 290]) / peak(&audio[100..580]);
    assert!(
        late(&soft) > late(&click) * 2.0,
        "{} {}",
        late(&soft),
        late(&click)
    );
}

#[test]
fn a_click_depends_on_where_the_wheels_are_when_the_key_goes_down() {
    let (first, _) = click_of(TONEWHEEL, 100, 1.0, 2_048);
    let (again, _) = click_of(TONEWHEEL, 100, 1.0, 2_048);
    let (later, _) = click_of(TONEWHEEL, 137, 1.0, 2_048);
    assert_eq!(
        first, again,
        "the same key at the same frame clicks the same"
    );
    let differs = first[100..700]
        .iter()
        .zip(&later[137..737])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        differs > peak(&first[100..700]) * 0.1,
        "thirty-seven frames later the click is the same: {differs}"
    );
}

#[test]
fn the_generator_leaks_only_while_a_key_is_down() {
    let mut organ = bare_tonewheel();
    let reference = rms(&mono(&mut organ, 24_000, &[note(0, 60, 0.8)])[4_800..]);
    let mut organ = bare_tonewheel();
    set(
        &mut organ,
        &[
            ("sub_drawbars", 0.0),
            ("foundation", 0.0),
            ("upper_drawbars", 0.0),
            ("mixture", 0.0),
        ],
    );
    let audio = mono(&mut organ, 72_000, &[note(0, 60, 0.8), off(24_000, 60)]);
    let leak = rms(&audio[4_800..24_000]);
    let below = 20.0 * (leak / reference).log10();
    assert!(leak > 0.0, "nothing leaks");
    assert!(
        (-60.0..-36.0).contains(&below),
        "leakage is {below} dB down"
    );
    // The wheel four octaves up shares the key wheel's bin.
    let shared = f64::from(wheel_hz(60 - WHEEL_BASE + 48));
    assert!(windowed(&audio[4_800..24_000], shared) > f64::from(leak) * 0.5);
    assert_eq!(peak(&audio[48_000..]), 0.0, "it hums after the key is up");
    assert_eq!(organ.active_voices(), 0);
}

#[test]
fn the_scanner_bends_the_pitch_and_spreads_the_organ() {
    let scanned = |chorus: f32, width: f32| {
        let mut organ = bare_tonewheel();
        set(&mut organ, &[("chorus", chorus), ("width", width)]);
        render(&mut organ, 120_000, 512, 2, &[note(0, 69, 0.8)])
    };
    let dry = scanned(0.0, 0.75);
    let wet = scanned(1.0, 0.75);
    let mid = |channels: &[Vec<f32>]| -> Vec<f32> {
        channels[0]
            .iter()
            .zip(&channels[1])
            .map(|(l, r)| (l + r) * 0.5)
            .collect()
    };
    // The scanner turns 6.9 times a second, and puts sidebands that far from every wheel.
    let (dry_mid, wet_mid) = (mid(&dry), mid(&wet));
    let sideband =
        |audio: &[f32]| windowed(&audio[24_000..], 446.9) / windowed(&audio[24_000..], 440.0);
    assert!(sideband(&dry_mid) < 0.002, "{}", sideband(&dry_mid));
    assert!(sideband(&wet_mid) > 0.05, "{}", sideband(&wet_mid));
    // What its two pickups do not share is the organ's width.
    assert!(side_share(&wet) > 0.1, "{}", side_share(&wet));
    assert!(side_share(&wet) > side_share(&dry) * 5.0);
    assert_ne!(
        dry[0], dry[1],
        "a key keeps its own place without the chorus"
    );
    let narrow = scanned(1.0, 0.0);
    assert_eq!(narrow[0], narrow[1]);
    // The default patch is stereo on a single note.
    let mut organ = prepared(TONEWHEEL);
    let default = render(&mut organ, 9_600, 512, 2, &[note(0, 60, 0.8)]);
    assert!(side_share(&default) > 0.02, "{}", side_share(&default));
}

#[test]
fn drive_warms_the_preamp_without_changing_the_note() {
    let driven = |drive: f32| {
        let mut organ = bare_tonewheel();
        set(
            &mut organ,
            &[
                ("drive", drive),
                ("sub_drawbars", 0.0),
                ("upper_drawbars", 0.0),
                ("mixture", 0.0),
            ],
        );
        mono(&mut organ, 48_000, &[note(0, 69, 1.0)])[12_000..].to_vec()
    };
    // With only the 8' and 4' wheels drawn, a third harmonic is the preamp's.
    let third = |audio: &[f32]| windowed(audio, 1_320.0) / windowed(audio, 440.0);
    let (clean, warm, hot) = (driven(0.0), driven(0.2), driven(1.0));
    assert!(third(&clean) < 0.002, "{}", third(&clean));
    assert!(third(&warm) > third(&clean) * 3.0, "{}", third(&warm));
    assert!(
        third(&warm) < 0.03,
        "the default is gentle: {}",
        third(&warm)
    );
    assert!(third(&hot) > third(&warm) * 4.0, "{}", third(&hot));
    assert!(windowed(&hot, 440.0) > 0.01);
}

#[test]
fn a_pipe_organ_sums_its_ranks_and_each_stop_draws_its_own() {
    let ranks = |values: &[(&str, f32)]| {
        let mut organ = prepared(PIPE);
        set(
            &mut organ,
            &[
                ("click", 0.0),
                ("chorus", 0.0),
                ("vibrato", 0.0),
                ("sub_drawbars", 0.0),
                ("foundation", 0.0),
                ("upper_drawbars", 0.0),
                ("mixture", 0.0),
            ],
        );
        set(&mut organ, values);
        mono(&mut organ, 48_000, &[note(0, 57, 0.8)])[24_000..].to_vec()
    };
    let harmonic = |audio: &[f32], multiple: f64| windowed(audio, 220.0 * multiple);

    // Principal and Gedackt 8': every harmonic, the stopped pipe adding to the odd ones.
    let foundation = ranks(&[("foundation", 1.0)]);
    let first = harmonic(&foundation, 1.0);
    assert!(first > 0.01);
    for (multiple, expected) in [
        (2.0, 0.55 / 1.6),
        (3.0, (0.38 + 0.6 * 0.17) / 1.6),
        (4.0, 0.22 / 1.6),
    ] {
        let ratio = harmonic(&foundation, multiple) / first;
        assert!(
            (ratio / expected - 1.0).abs() < 0.05,
            "harmonic {multiple}: {ratio}"
        );
    }
    assert!(harmonic(&foundation, 0.5) < first * 0.001);

    // Bourdon 16': an octave under, with the odd harmonics of a stopped pipe.
    let sub = ranks(&[("sub_drawbars", 1.0)]);
    let under = harmonic(&sub, 0.5);
    assert!(
        (under / first - 0.55 / 1.6).abs() < 0.03,
        "{}",
        under / first
    );
    assert!((harmonic(&sub, 1.5) / under - 0.13).abs() < 0.01);
    assert!(
        harmonic(&sub, 1.0) < under * 0.002,
        "a stopped pipe has no octave"
    );

    // Octave 4': the even harmonics of the key.
    let octave = ranks(&[("upper_drawbars", 1.0)]);
    assert!((harmonic(&octave, 2.0) / first - 0.7 / 1.6).abs() < 0.03);
    assert!(harmonic(&octave, 1.0) < harmonic(&octave, 2.0) * 0.002);
    assert!(harmonic(&octave, 3.0) < harmonic(&octave, 2.0) * 0.002);

    // Quint 2 2/3' and Superoctave 2': the twelfth and the fifteenth.
    let mixture = ranks(&[("mixture", 1.0)]);
    assert!((harmonic(&mixture, 3.0) / first - 0.6 / 1.6).abs() < 0.03);
    assert!((harmonic(&mixture, 4.0) / first - 0.7 / 1.6).abs() < 0.03);
    assert!(harmonic(&mixture, 1.0) < harmonic(&mixture, 3.0) * 0.002);
    assert!(harmonic(&mixture, 2.0) < harmonic(&mixture, 3.0) * 0.002);
}

#[test]
fn a_pipe_speaks_with_a_chiff_that_is_gone_once_it_has_its_note() {
    let (chiff, plain) = click_of(PIPE, 0, 0.8, 16_000);
    let steady = rms(&plain[4_800..9_600]);
    let early = rms(&chiff[..1_440]);
    assert!(
        early > steady * 0.03,
        "the chiff is {early} against a pipe at {steady}"
    );
    assert!(early < steady, "{early} against {steady}");
    assert!(rms(&chiff[7_200..9_600]) < early * 0.01);
    // Air at the mouth, around the pipe's upper partials and not under its fundamental.
    let mouth = 2.6 * 261.63;
    let band = |hz: f64| band_amplitude(&chiff[..1_440], RATE, hz);
    assert!(
        band(mouth) > band(130.0) * 4.0,
        "{} {}",
        band(mouth),
        band(130.0)
    );
    assert!(
        band(mouth) > band(6_000.0) * 4.0,
        "{} {}",
        band(mouth),
        band(6_000.0)
    );
    // Without it the pipe still takes its time: the fundamental is slower than the attack.
    let (rising, risen) = (rms(&plain[240..720]), rms(&plain[7_200..9_600]));
    assert!(rising < risen * 0.7, "{rising} then {risen}");
}

#[test]
fn pipes_stand_on_the_c_and_the_c_sharp_side_of_the_chest() {
    let seat = |key: u8| {
        let mut organ = prepared(PIPE);
        set(&mut organ, &[("click", 0.0), ("width", 1.0)]);
        let channels = render(&mut organ, 14_400, 512, 2, &[note(0, key, 0.8)]);
        placement(&channels[0][2_400..], &channels[1][2_400..])
    };
    let (c, c_sharp, d) = (seat(60), seat(61), seat(62));
    assert!(c < -0.2, "C4 sits at {c}");
    assert!(c_sharp > 0.2, "C#4 sits at {c_sharp}");
    assert!(d < -0.2, "D4 sits at {d}");
    // The largest pipes are outermost.
    assert!(
        seat(36).abs() > seat(84).abs() + 0.15,
        "{} {}",
        seat(36),
        seat(84)
    );
}

#[test]
fn the_wind_sags_when_a_chord_arrives_at_once_and_comes_back() {
    let wind = |events: &[NoteEvent]| {
        let mut organ = prepared(PIPE);
        set(
            &mut organ,
            &[("vibrato", 0.0), ("chorus", 0.0), ("click", 0.0)],
        );
        let mut buffer = AudioBuffer::stereo(64, RATE);
        let context = ProcessContext::realtime(RATE, 64, 0, 120.0, true);
        let mut readings = Vec::new();
        for block in 0..1_500 {
            let events = if block == 0 { events } else { &[] };
            organ.process(events, &mut buffer, &context);
            readings.push(organ.wind);
        }
        readings
    };
    let lowest = |readings: &[f32]| readings.iter().fold(1.0_f32, |a, b| a.min(*b));
    let single = wind(&[note(0, 72, 0.8)]);
    assert!(
        lowest(&single) > 0.985,
        "one pipe takes {}",
        lowest(&single)
    );
    let chord: Vec<_> = (0..10).map(|index| note(0, 36 + 3 * index, 0.8)).collect();
    let cluster = wind(&chord);
    let (dip, settled) = (lowest(&cluster[..300]), cluster[1_499]);
    assert!(dip < 0.95, "ten pipes at once take the wind to {dip}");
    assert!(dip > 0.8, "{dip}");
    assert!(settled > dip + 0.02, "{dip} then {settled}");
    assert!(settled < 0.995, "ten pipes go on taking wind: {settled}");

    // The pipes go flat with it: a chord's top note against the same note alone.
    let pitch_of = |events: &[NoteEvent]| {
        let mut organ = prepared(PIPE);
        set(
            &mut organ,
            &[
                ("vibrato", 0.0),
                ("chorus", 0.0),
                ("click", 0.0),
                ("sub_drawbars", 0.0),
                ("upper_drawbars", 0.0),
                ("mixture", 0.0),
            ],
        );
        let audio = mono(&mut organ, 9_600, events);
        (-40..=10)
            .map(|step| 1_396.91 * (f64::from(step) / 4.0 / 1_200.0).exp2())
            .max_by(|a, b| windowed(&audio[1_200..], *a).total_cmp(&windowed(&audio[1_200..], *b)))
            .unwrap()
    };
    let alone = pitch_of(&[note(0, 89, 0.8)]);
    let mut under: Vec<_> = (0..10).map(|index| note(0, 24 + index, 0.8)).collect();
    under.push(note(0, 89, 0.8));
    let sagging = pitch_of(&under);
    let cents = 1_200.0 * (sagging / alone).log2();
    assert!(
        (-8.0..-0.7).contains(&cents),
        "the chord's top note is {cents} cents off"
    );
}

#[test]
fn chorus_tunes_the_accordions_middle_reeds_apart_until_they_beat() {
    let musette = |chorus: f32| {
        let mut organ = prepared(ACCORDION);
        set(
            &mut organ,
            &[
                ("chorus", chorus),
                ("vibrato", 0.0),
                ("click", 0.0),
                ("sub_drawbars", 0.0),
                ("upper_drawbars", 0.0),
            ],
        );
        render(&mut organ, 96_000, 512, 2, &[note(0, 69, 0.8)])
    };
    let swell = |channels: &[Vec<f32>]| {
        let mid: Vec<f32> = channels[0]
            .iter()
            .zip(&channels[1])
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        let (windows, _) = mid[9_600..].as_chunks::<960>();
        let levels: Vec<f32> = windows.iter().map(|window| rms(window)).collect();
        let loud = levels.iter().fold(0.0_f32, |a, b| a.max(*b));
        let quiet = levels.iter().fold(f32::MAX, |a, b| a.min(*b));
        (loud / quiet, mid)
    };
    let (dry, dry_mid) = swell(&musette(0.0));
    let (wet, wet_mid) = swell(&musette(1.0));
    assert!(dry < 1.05, "one reed swells by {dry}");
    assert!(wet > 1.5, "three reeds swell by {wet}");

    // The reeds are where the tuning says: A4 a little flat under the bellows, and the
    // sharp reed thirty cents above it at full chorus.
    let middle = 440.0 * (1.0 - 0.002 * 0.8);
    let cents = f64::from(MUSETTE_CENTS) * (-9.0_f64 / 36.0).exp2();
    let sharp = middle * (cents / 1_200.0).exp2();
    let flat = middle * (-0.86 * cents / 1_200.0).exp2();
    let at = |audio: &[f32], hz: f64| windowed(&audio[9_600..], hz);
    assert!(at(&wet_mid, sharp) > at(&wet_mid, middle) * 0.3);
    assert!(at(&wet_mid, flat) > at(&wet_mid, middle) * 0.3);
    assert!(at(&dry_mid, sharp) < at(&dry_mid, middle) * 0.01);

    // The outer reeds sit either side of the middle one.
    assert!(side_share(&musette(1.0)) > side_share(&musette(0.0)) + 0.1);
    // The default is a musette that beats a few times a second.
    let (default, _) = swell(&musette(0.35));
    assert!(default > 1.3, "the default swells by {default}");
}

#[test]
fn bellows_pressure_brightens_the_accordions_reeds() {
    let brightness = |velocity: f32, expression: f32| {
        let mut organ = prepared(ACCORDION);
        set(
            &mut organ,
            &[
                ("chorus", 0.0),
                ("vibrato", 0.0),
                ("click", 0.0),
                ("sub_drawbars", 0.0),
                ("upper_drawbars", 0.0),
            ],
        );
        let audio = mono(
            &mut organ,
            48_000,
            &[
                controller(0, CC_EXPRESSION, expression),
                note(0, 69, velocity),
            ],
        );
        let fundamental = 440.0 * (1.0 - 0.002 * f64::from(velocity));
        let level = windowed(&audio[12_000..], fundamental);
        // The seventh harmonic, just over 3 kHz.
        (windowed(&audio[12_000..], 7.0 * fundamental) / level, level)
    };
    let (soft, soft_level) = brightness(0.3, 1.0);
    let (loud, loud_level) = brightness(1.0, 1.0);
    assert!(loud > soft * 1.8, "soft {soft}, loud {loud}");
    assert!(loud_level > soft_level * 1.5);
    let (closed, closed_level) = brightness(0.9, 0.4);
    let (open, open_level) = brightness(0.9, 1.0);
    assert!(open > closed * 1.5, "expression 0.4 {closed}, 1.0 {open}");
    assert!(open_level > closed_level * 1.5);

    // The reed block's resonances are in the tone: against what the bare series would have
    // there, the harmonics near 900 Hz and 2.4 kHz stand over the ones between them.
    let mut organ = prepared(ACCORDION);
    set(
        &mut organ,
        &[
            ("chorus", 0.0),
            ("vibrato", 0.0),
            ("click", 0.0),
            ("sub_drawbars", 0.0),
            ("upper_drawbars", 0.0),
        ],
    );
    let audio = mono(&mut organ, 48_000, &[note(0, 45, 0.8)]);
    let fundamental = 110.0 * (1.0 - 0.002 * 0.8);
    let tilt = f64::from(organ.voices[0].reed[0].tilt);
    let shaped = |harmonic: i32| {
        windowed(&audio[12_000..], fundamental * f64::from(harmonic)) / tilt.powi(harmonic)
    };
    assert!(
        shaped(8) > shaped(14) * 1.15,
        "{} {}",
        shaped(8),
        shaped(14)
    );
    assert!(
        shaped(22) > shaped(14) * 1.15,
        "{} {}",
        shaped(22),
        shaped(14)
    );
}

#[test]
fn a_reed_is_an_asymmetric_series_with_nothing_above_the_band() {
    // The highest reed of the highest key, bent as far as it goes: whatever the series has
    // room for and nothing folded back under it.
    for kind in [ACCORDION, HARMONICA] {
        let mut organ = prepared(kind);
        set(
            &mut organ,
            &[("click", 0.0), ("vibrato", 0.0), ("chorus", 0.0)],
        );
        let audio = mono(
            &mut organ,
            24_000,
            &[
                note(0, 96, 1.0),
                NoteEvent::PitchBend {
                    frame: 0,
                    semitones: 7.0,
                },
            ],
        );
        let hertz = 2_093.0 * (7.0_f64 / 12.0).exp2();
        assert!(
            windowed(&audio[9_600..], hertz * 0.9965) + windowed(&audio[9_600..], hertz) > 1.0e-3
        );
        // Harmonics eight and up would alias to these if they were made.
        for harmonic in 8..12 {
            let alias = (RATE - hertz * f64::from(harmonic)).abs();
            assert!(
                windowed(&audio[9_600..], alias) < 2.0e-4,
                "kind {kind}: harmonic {harmonic} folded to {alias} Hz"
            );
        }
    }
    // The wave is not the same upside down, as a tongue's air is not.
    let mut organ = prepared(ACCORDION);
    set(
        &mut organ,
        &[
            ("chorus", 0.0),
            ("vibrato", 0.0),
            ("click", 0.0),
            ("sub_drawbars", 0.0),
            ("upper_drawbars", 0.0),
        ],
    );
    organ.handle_event(&note(0, 45, 0.8));
    let (mut points, mut modes) = ([0.0; MOTION_POINTS], [0.0; MOTION_MODES]);
    let slot = organ
        .voices
        .iter()
        .position(|voice| voice.envelope.is_active())
        .unwrap();
    let mut buffer = AudioBuffer::stereo(512, RATE);
    organ.process(
        &[],
        &mut buffer,
        &ProcessContext::realtime(RATE, 512, 0, 120.0, true),
    );
    organ.cycle(slot, &mut points, &mut modes);
    let (high, low) = points
        .iter()
        .fold((0.0_f32, 0.0_f32), |(high, low), point| {
            (high.max(*point), low.min(*point))
        });
    assert!((high + low).abs() > 0.15, "the cycle swings {low}..{high}");
    assert!(
        modes[0] == 1.0 && modes[1] < modes[0] && modes[7] < modes[1],
        "{modes:?}"
    );
}

#[test]
fn a_harmonica_is_played_into_hands_that_open() {
    let cupped = |upper: f32, chorus: f32| {
        let mut organ = prepared(HARMONICA);
        set(
            &mut organ,
            &[
                ("upper_drawbars", upper),
                ("chorus", chorus),
                ("vibrato", 0.0),
                ("click", 0.0),
            ],
        );
        render(&mut organ, 72_000, 512, 2, &[note(0, 57, 0.8)])
    };
    let air = |channels: &[Vec<f32>]| {
        let mid: Vec<f32> = channels[0]
            .iter()
            .zip(&channels[1])
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        // The twentieth harmonic of this A against its third.
        let base = 220.0 * (1.0 - 0.0035 * 0.8);
        windowed(&mid[24_000..], base * 20.0) / windowed(&mid[24_000..], base * 3.0)
    };
    let (closed, open) = (cupped(0.0, 0.0), cupped(1.0, 0.0));
    assert!(
        air(&open) > air(&closed) * 2.5,
        "{} {}",
        air(&closed),
        air(&open)
    );
    // The hands' chamber rings around 650 Hz: the third harmonic of this A stands over the
    // second and the fourth.
    let mid: Vec<f32> = closed[0]
        .iter()
        .zip(&closed[1])
        .map(|(l, r)| (l + r) * 0.5)
        .collect();
    let base = 220.0 * (1.0 - 0.0035 * 0.8);
    let harmonic = |multiple: f64| windowed(&mid[24_000..], base * multiple);
    assert!(
        harmonic(3.0) > harmonic(2.0) * 1.1,
        "{} {}",
        harmonic(3.0),
        harmonic(2.0)
    );
    assert!(
        harmonic(3.0) > harmonic(4.0) * 1.5,
        "{} {}",
        harmonic(3.0),
        harmonic(4.0)
    );

    // It is heard from the middle, with a little of the hands' air to one side.
    for channels in [&closed, &open] {
        let seat = placement(&channels[0][24_000..], &channels[1][24_000..]);
        assert!(seat.abs() < 0.12, "the harmonica sits at {seat}");
        assert_ne!(channels[0], channels[1]);
        assert!(
            (0.01..0.3).contains(&side_share(channels)),
            "{}",
            side_share(channels)
        );
    }
    // Fluttering hands open and close it several times a second, and what that changes most
    // is how much of the reed's top gets out: here its twentieth harmonic.
    let swing = |channels: &[Vec<f32>]| {
        let base = 220.0 * (1.0 - 0.0035 * 0.8);
        let (windows, _) = channels[0][24_000..].as_chunks::<2_400>();
        let levels: Vec<f64> = windows
            .iter()
            .map(|window| windowed(window, base * 20.0))
            .collect();
        levels.iter().fold(0.0_f64, |a, b| a.max(*b))
            / levels.iter().fold(f64::MAX, |a, b| a.min(*b))
    };
    assert!(swing(&closed) < 1.1, "{}", swing(&closed));
    let fluttering = cupped(0.0, 1.0);
    assert!(swing(&fluttering) > 1.5, "{}", swing(&fluttering));
}

#[test]
fn a_harmonica_follows_the_bend_and_the_modulation_wheel() {
    let played = |events: &[NoteEvent]| {
        let mut organ = prepared(HARMONICA);
        set(
            &mut organ,
            &[("chorus", 0.0), ("click", 0.0), ("vibrato", 0.0)],
        );
        mono(&mut organ, 96_000, events)[36_000..].to_vec()
    };
    let base = 440.0 * (1.0 - 0.0035 * 0.8);
    let straight = played(&[note(0, 69, 0.8)]);
    let carrier = windowed(&straight, base);
    assert!(carrier > 0.005, "{carrier}");

    let bent = played(&[
        note(0, 69, 0.8),
        NoteEvent::PitchBend {
            frame: 12_000,
            semitones: -2.0,
        },
    ]);
    let down = base * (-2.0_f64 / 12.0).exp2();
    assert!(
        windowed(&bent, down) > carrier * 0.5,
        "{}",
        windowed(&bent, down)
    );
    assert!(windowed(&bent, base) < carrier * 0.02);

    // A raised wheel is six tenths of a semitone of vibrato: most of the note's level leaves
    // its centre for the sidebands 5.2 Hz either side.
    let shaken = played(&[note(0, 69, 0.8), controller(0, CC_MODULATION, 1.0)]);
    assert!(
        windowed(&shaken, base) < carrier * 0.6,
        "{}",
        windowed(&shaken, base)
    );
    let sidebands = windowed(&shaken, base + 5.2) + windowed(&shaken, base - 5.2);
    assert!(sidebands > carrier * 0.3, "{sidebands}");

    // The vibrato waits for the note to settle: the first tenth of a second has none.
    let mut organ = prepared(HARMONICA);
    set(
        &mut organ,
        &[("chorus", 0.0), ("click", 0.0), ("vibrato", 0.5)],
    );
    organ.handle_event(&note(0, 69, 0.8));
    let mut buffer = AudioBuffer::stereo(480, RATE);
    let context = ProcessContext::realtime(RATE, 480, 0, 120.0, true);
    for _ in 0..10 {
        organ.process(&[], &mut buffer, &context);
    }
    assert_eq!(organ.voices[0].bloom, 0.0);
    for _ in 0..40 {
        organ.process(&[], &mut buffer, &context);
    }
    assert_eq!(organ.voices[0].bloom, 1.0);
}

#[test]
fn a_harmonica_starts_with_breath_under_its_note() {
    let (breath, plain) = click_of(HARMONICA, 0, 0.8, 16_000);
    let steady = rms(&plain[4_800..9_600]);
    let (early, later) = (rms(&breath[..1_440]), rms(&breath[7_200..9_600]));
    assert!(early > steady * 0.03, "{early} against {steady}");
    assert!(early < steady, "{early} against {steady}");
    // Some breath stays for as long as the reed is blown.
    assert!(later < early * 0.4, "{early} then {later}");
    assert!(later > early * 0.02, "{early} then {later}");

    // The reed is pulled up onto its pitch: it starts some tens of cents under.
    let mut organ = prepared(HARMONICA);
    organ.handle_event(&note(0, 69, 0.8));
    let scoop = organ.voices[0].scoop;
    let cents = 1_200.0 * (1.0 + scoop).log2();
    assert!(
        (-60.0..-20.0).contains(&cents),
        "it starts {cents} cents under"
    );
    let mut buffer = AudioBuffer::stereo(512, RATE);
    let context = ProcessContext::realtime(RATE, 512, 0, 120.0, true);
    for _ in 0..30 {
        organ.process(&[], &mut buffer, &context);
    }
    assert!(organ.voices[0].scoop.abs() < scoop.abs() * 0.01);
}

#[test]
fn every_instrument_plays_the_pitch_it_is_asked_for() {
    for kind in KINDS {
        for key in [45_u8, 57, 69, 81] {
            let mut organ = prepared(kind);
            set(
                &mut organ,
                &[
                    ("chorus", 0.0),
                    ("vibrato", 0.0),
                    ("click", 0.0),
                    ("percussion", 0.0),
                ],
            );
            let audio = mono(&mut organ, 72_000, &[note(0, key, 0.8)]);
            let hertz = f64::from(pitch_to_hz(f32::from(key)));
            let loudest = (-40..=40)
                .max_by(|a, b| {
                    let at = |cents: &i32| {
                        windowed(
                            &audio[24_000..],
                            hertz * (f64::from(*cents) / 1_200.0).exp2(),
                        )
                    };
                    at(a).total_cmp(&at(b))
                })
                .unwrap();
            assert!(
                loudest.abs() <= 8,
                "kind {kind} key {key} is {loudest} cents off"
            );
            let level = windowed(
                &audio[24_000..],
                hertz * (f64::from(loudest) / 1_200.0).exp2(),
            );
            assert!(
                level > 0.003,
                "kind {kind} key {key}: fundamental at {level}"
            );
        }
    }
}

#[test]
fn the_mono_downmix_is_the_instrument_at_zero_width() {
    let chord = [
        note(0, 43, 0.8),
        note(700, 60, 0.9),
        note(1_400, 61, 0.7),
        off(4_000, 60),
        note(4_100, 88, 1.0),
    ];
    for kind in KINDS {
        let play = |width: f32, channels: usize| {
            let mut organ = Organ::new();
            set(&mut organ, &[("instrument", kind), ("width", width)]);
            organ.prepare(&PrepareContext::new(RATE, 512, channels));
            render(&mut organ, 12_000, 512, channels, &chord)
        };
        let centred = play(0.0, 2);
        assert_eq!(
            centred[0], centred[1],
            "kind {kind} at zero width is not mono"
        );
        assert!(peak(&centred[0]) > 0.01);

        let wide = play(0.75, 2);
        assert_ne!(wide[0], wide[1], "kind {kind} has no stereo image");
        let downmix: Vec<f32> = wide[0]
            .iter()
            .zip(&wide[1])
            .map(|(l, r)| (l + r) * 0.5)
            .collect();
        let error: Vec<f32> = downmix
            .iter()
            .zip(&centred[0])
            .map(|(a, b)| a - b)
            .collect();
        assert!(
            peak(&error) <= peak(&centred[0]) * 1.0e-5,
            "kind {kind}: the downmix is {} from the centred render",
            peak(&error)
        );

        let single = play(0.75, 1);
        let error: Vec<f32> = single[0].iter().zip(&downmix).map(|(a, b)| a - b).collect();
        assert!(
            peak(&error) <= peak(&centred[0]) * 1.0e-5,
            "kind {kind}: a mono bus is {} from the downmix",
            peak(&error)
        );
        assert_eq!(
            single[0], centred[0],
            "kind {kind}: a mono bus is not the mid signal"
        );

        // A surround bus carries the downmix past its first pair.
        let surround = play(0.75, 4);
        for channel in &surround[2..] {
            let error: Vec<f32> = channel.iter().zip(&downmix).map(|(a, b)| a - b).collect();
            assert!(peak(&error) <= peak(&centred[0]) * 1.0e-5);
        }

        // A single note at the default width is already stereo.
        let mut organ = prepared(kind);
        let default = render(&mut organ, 4_800, 512, 2, &[note(0, 60, 0.8)]);
        assert_ne!(default[0], default[1], "kind {kind}: one note is mono");
    }
}

fn busy_events() -> Vec<NoteEvent> {
    let mut events = vec![
        note(0, 60, 0.8),
        note(37, 64, 0.6),
        controller(200, CC_MODULATION, 0.7),
        NoteEvent::PitchBend {
            frame: 700,
            semitones: 1.5,
        },
        note(1_000, 67, 1.0),
        off(1_500, 60),
        controller(2_000, CC_EXPRESSION, 0.5),
        off(2_600, 64),
        note(2_601, 64, 0.9),
        controller(3_000, 7, 0.8),
        NoteEvent::PitchBend {
            frame: 3_300,
            semitones: -3.0,
        },
        off(3_900, 67),
        NoteEvent::AllNotesOff { frame: 4_500 },
        note(5_000, 48, 0.7),
    ];
    // More notes than there are voices, so some are stolen while they sound.
    events.extend((0..20).map(|index| note(5_200 + index * 13, 40 + index as u8 * 2, 0.9)));
    events.push(NoteEvent::AllSoundOff { frame: 6_000 });
    events.push(note(6_050, 72, 0.8));
    events
}

#[test]
fn the_render_does_not_depend_on_the_block_size() {
    let events = busy_events();
    for kind in KINDS {
        let play = |block: usize| {
            let mut organ = prepared(kind);
            render(&mut organ, 7_168, block, 2, &events)
        };
        let reference = play(512);
        assert!(peak(&reference[0]) > 0.01);
        assert!(reference.iter().flatten().all(|sample| sample.is_finite()));
        for block in [1, 97] {
            let other = play(block);
            for channel in 0..2 {
                let parted = reference[channel]
                    .iter()
                    .zip(&other[channel])
                    .position(|(a, b)| a != b);
                assert_eq!(
                    parted, None,
                    "kind {kind}: blocks of {block} part from blocks of 512 at that frame"
                );
            }
        }
    }
}

#[test]
fn a_reset_instrument_plays_the_same_again() {
    let events = busy_events();
    for kind in KINDS {
        let mut organ = prepared(kind);
        let first = render(&mut organ, 7_168, 256, 2, &events);
        organ.reset();
        assert_eq!(organ.active_voices(), 0);
        let second = render(&mut organ, 7_168, 256, 2, &events);
        assert_eq!(
            first, second,
            "kind {kind} remembers something across a reset"
        );
    }
}

#[test]
fn every_voice_is_used_and_the_seventeenth_note_steals_one() {
    for kind in KINDS {
        let mut organ = prepared(kind);
        let events: Vec<_> = (0..20)
            .map(|index| note(index * 4, 40 + index as u8, 0.8))
            .collect();
        let audio = render(&mut organ, 2_048, 512, 2, &events);
        assert_eq!(organ.active_voices(), VOICE_COUNT);
        assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
        render(
            &mut organ,
            512,
            512,
            2,
            &[NoteEvent::AllNotesOff { frame: 0 }],
        );
        render(&mut organ, 96_000, 512, 2, &[]);
        assert_eq!(
            organ.active_voices(),
            0,
            "kind {kind} never lets its voices go"
        );
    }
}

#[test]
fn volume_expression_and_velocity_set_the_level() {
    for kind in KINDS {
        let level = |events: &[NoteEvent]| {
            let mut organ = prepared(kind);
            set(
                &mut organ,
                &[("chorus", 0.0), ("vibrato", 0.0), ("click", 0.0)],
            );
            rms(&mono(&mut organ, 24_000, events)[9_600..])
        };
        let full = level(&[note(0, 64, 0.8)]);
        assert!(full > 0.005, "kind {kind} plays at {full}");
        let quiet = level(&[controller(0, 7, 0.5), note(0, 64, 0.8)]);
        assert!(
            (quiet / full - 0.25).abs() < 0.005,
            "kind {kind}: {quiet} of {full}"
        );
        let soft = level(&[note(0, 64, 0.3)]);
        assert!(
            soft < full * 0.95,
            "kind {kind}: velocity 0.3 plays at {soft}"
        );
        let silent = level(&[note(0, 64, 0.0)]);
        assert!(
            silent < full * 0.01,
            "kind {kind}: velocity 0 plays at {silent}"
        );
        let pedal = level(&[controller(0, CC_EXPRESSION, 0.5), note(0, 64, 0.8)]);
        assert!(pedal < full * 0.55, "kind {kind}: {pedal} of {full}");
        if kind == TONEWHEEL || kind == PIPE {
            // A swell pedal turns an organ down and changes nothing else.
            assert!(
                (pedal / full - 0.5).abs() < 0.01,
                "kind {kind}: {pedal} of {full}"
            );
        }
    }
}

#[test]
fn extreme_parameters_events_and_sample_rates_remain_finite() {
    for rate in [8_000.0, 11_025.0, 44_100.0, 96_000.0, 192_000.0, f64::MAX] {
        for kind in KINDS {
            let mut organ = Organ::new();
            organ.set_param_by_key("instrument", kind);
            organ.prepare(&PrepareContext::new(rate, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, rate);
            let context = ProcessContext::realtime(rate, 256, 0, 120.0, true);
            let check = |buffer: &AudioBuffer, what: &str| {
                assert!(
                    buffer
                        .channels()
                        .iter()
                        .flatten()
                        .all(|sample| sample.is_finite()),
                    "kind {kind} at {rate} Hz: {what}"
                );
                assert!(
                    buffer.peak() < 100.0,
                    "kind {kind} at {rate} Hz: {what} peaks at {}",
                    buffer.peak()
                );
            };
            for value in [
                0.0,
                1.0,
                -5.0,
                1.0e9,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ] {
                for param in P_SUB..=P_LEVEL {
                    organ.set_param(ParamId(param), value);
                }
                for (pitch, bend) in [
                    (0_u8, 24.0),
                    (127, 24.0),
                    (127, -24.0),
                    (0, -24.0),
                    (60, f32::NAN),
                    (64, f32::INFINITY),
                ] {
                    let events = [
                        NoteEvent::PitchBend {
                            frame: 0,
                            semitones: bend,
                        },
                        note(1, pitch, f32::NAN),
                        NoteEvent::NoteOn {
                            frame: 2,
                            key: pitch,
                            pitch: f32::INFINITY,
                            velocity: f32::INFINITY,
                        },
                        NoteEvent::NoteOn {
                            frame: 3,
                            key: 60,
                            pitch: 1.0e30,
                            velocity: 1.0,
                        },
                        controller(4, CC_MODULATION, f32::NAN),
                        controller(5, CC_EXPRESSION, f32::INFINITY),
                        controller(6, 7, f32::NAN),
                        off(200, pitch),
                    ];
                    organ.process(&events, &mut buffer, &context);
                    check(&buffer, "extreme events");
                }
            }
            // Every key there is, bent as far as it goes each way.
            organ.reset();
            for param in 0..=P_LEVEL {
                let default = organ.parameters()[param as usize].default;
                if param != P_INSTRUMENT {
                    organ.set_param(ParamId(param), default);
                }
            }
            for bend in [-24.0, 24.0] {
                for key in 0..=127_u8 {
                    let events = [
                        NoteEvent::PitchBend {
                            frame: 0,
                            semitones: bend,
                        },
                        note(0, key, 1.0),
                    ];
                    organ.process(&events, &mut buffer, &context);
                    check(&buffer, "every key");
                }
            }
        }
    }
}

#[test]
fn playing_automating_and_observing_allocate_nothing() {
    for kind in KINDS {
        let mut organ = prepared(kind);
        organ.motion_monitor().unwrap().watch(true);
        let mut buffer = AudioBuffer::stereo(512, RATE);
        let context = ProcessContext::realtime(RATE, 512, 0, 120.0, true);
        let chord: Vec<_> = (0..32)
            .map(|index| note(index * 8, 40 + index as u8, 0.8))
            .collect();
        let releases: Vec<_> = (0..32)
            .map(|index| off(index * 8, 40 + index as u8))
            .collect();
        let allocations = count_allocations(|| {
            organ.process(&chord, &mut buffer, &context);
            for _ in 0..8 {
                organ.process(&[], &mut buffer, &context);
            }
            for key in [
                "sub_drawbars",
                "foundation",
                "upper_drawbars",
                "mixture",
                "click",
                "drive",
                "chorus",
                "vibrato",
                "width",
            ] {
                organ.set_param_by_key(key, 1.0);
            }
            organ.set_param_by_key("percussion", 2.0);
            organ.set_param_by_key("attack", 0.2);
            organ.set_param_by_key("release", 1.0);
            organ.set_param_by_key("level", -3.0);
            organ.process(
                &[
                    controller(13, CC_MODULATION, 1.0),
                    controller(40, CC_EXPRESSION, 0.4),
                    controller(41, 7, 0.9),
                    NoteEvent::PitchBend {
                        frame: 90,
                        semitones: 5.0,
                    },
                ],
                &mut buffer,
                &context,
            );
            organ.process(&releases, &mut buffer, &context);
            organ.process(&chord, &mut buffer, &context);
            organ.process(
                &[NoteEvent::AllNotesOff { frame: 100 }, note(300, 60, 1.0)],
                &mut buffer,
                &context,
            );
            organ.process(
                &[NoteEvent::AllSoundOff { frame: 233 }],
                &mut buffer,
                &context,
            );
            organ.reset();
            organ.process(&chord, &mut buffer, &context);
            // Another instrument is a parameter like any other.
            organ.set_param_by_key("instrument", (kind + 1.0) % (KINDS.len() as f32));
            organ.process(&chord, &mut buffer, &context);
        });
        assert_eq!(allocations, 0, "kind {kind}");
        assert!(
            buffer
                .channels()
                .iter()
                .flatten()
                .all(|sample| sample.is_finite())
        );
        assert!(organ.motion_monitor().unwrap().read().is_some());
    }
}

/// Plays `events` on a watched instrument and reads the frame it publishes.
fn observe(organ: &mut Organ, events: &[NoteEvent]) -> MotionFrame {
    let monitor = organ.motion_monitor().expect("an oscillator to observe");
    monitor.watch(true);
    render(organ, 9_600, 256, 2, events);
    monitor.read().expect("a published frame")
}

#[test]
fn the_organ_publishes_one_cycle_its_harmonics_and_how_bright_it_is() {
    let loudest = |points: &[f32]| points.iter().fold(0.0_f32, |a, b| a.max(b.abs()));

    let mut organ = prepared(TONEWHEEL);
    let frame = observe(&mut organ, &[note(0, 60, 0.8)]);
    assert_eq!(frame.geometry, MotionGeometry::Oscillator);
    assert_eq!(frame.active, 1);
    let voice = &frame.voices[0];
    assert_eq!(voice.pitch, 60.0);
    assert!(voice.held);
    assert!(
        (voice.level - 0.8_f32.powf(0.35)).abs() < 1.0e-3,
        "{}",
        voice.level
    );
    assert!((loudest(&voice.points) - voice.level).abs() < 1.0e-4);
    // The harmonics are the drawbars: 8' the strongest, the 2 2/3' group nine decibels and
    // a half under the foundation, nothing on the seventh, and 1' on the eighth.
    assert_eq!(voice.modes[0], 1.0);
    let upper = (0.45_f32 / 0.9).powf(1.5) * taper(drawbar_hz(60, 4)) / taper(drawbar_hz(60, 2));
    assert!((voice.modes[2] - upper).abs() < 0.01, "{:?}", voice.modes);
    assert_eq!(voice.modes[6], 0.0);
    assert!(
        voice.modes[7] > 0.05 && voice.modes[7] < 0.2,
        "{:?}",
        voice.modes
    );
    assert!(
        (0.05..0.6).contains(&voice.excitation),
        "{}",
        voice.excitation
    );
    assert!(frame.voices[1].level == 0.0);

    // Drawing the mixture is what makes it brighter.
    let mut bright = prepared(TONEWHEEL);
    set(&mut bright, &[("mixture", 1.0)]);
    let brighter = observe(&mut bright, &[note(0, 60, 0.8)]);
    assert!(brighter.voices[0].excitation > voice.excitation + 0.1);

    // A second key is the newest voice, and a bend moves both.
    let mut organ = prepared(PIPE);
    let frame = observe(
        &mut organ,
        &[
            note(0, 60, 0.8),
            note(100, 67, 0.8),
            NoteEvent::PitchBend {
                frame: 200,
                semitones: 2.0,
            },
        ],
    );
    assert_eq!(frame.active, 2);
    assert_eq!(frame.voices[0].pitch, 69.0);
    assert!(frame.voices[0].held);
    assert!((frame.pressure - organ.wind).abs() < 0.01 && frame.pressure < 1.0);

    // A reed's brightness is its bellows': the harder it is blown the more of it lies high.
    let reed = |velocity: f32| {
        let mut organ = prepared(ACCORDION);
        let frame = observe(&mut organ, &[note(0, 57, velocity)]);
        assert!(loudest(&frame.voices[0].points) > 0.0);
        assert_eq!(frame.voices[0].modes[0], 1.0);
        frame.voices[0].excitation
    };
    assert!(reed(1.0) > reed(0.3) + 0.03, "{} {}", reed(0.3), reed(1.0));

    // A reset clears the picture.
    let mut organ = prepared(HARMONICA);
    observe(&mut organ, &[note(0, 60, 0.8)]);
    organ.reset();
    let cleared = organ.motion_monitor().unwrap().read().unwrap();
    assert_eq!(cleared.geometry, MotionGeometry::Oscillator);
    assert_eq!(cleared.active, 0);
    assert_eq!(cleared.voices[0].level, 0.0);
}

#[test]
fn changing_the_instrument_stops_what_was_sounding() {
    let mut organ = prepared(TONEWHEEL);
    render(
        &mut organ,
        2_048,
        512,
        2,
        &[note(0, 60, 0.8), note(10, 64, 0.8)],
    );
    assert_eq!(organ.active_voices(), 2);
    organ.set_param_by_key("instrument", PIPE);
    assert_eq!(organ.active_voices(), 0);
    let quiet = render(&mut organ, 2_048, 512, 2, &[]);
    assert_eq!(peak(&quiet[0]), 0.0);
    assert_eq!(peak(&quiet[1]), 0.0);
    // The same instrument again changes nothing.
    render(&mut organ, 2_048, 512, 2, &[note(0, 60, 0.8)]);
    organ.set_param_by_key("instrument", PIPE);
    assert_eq!(organ.active_voices(), 1);
}

#[test]
fn a_release_is_as_long_as_it_is_set_and_a_killed_note_is_silent() {
    for kind in KINDS {
        let mut organ = prepared(kind);
        set(&mut organ, &[("release", 0.5), ("click", 0.0)]);
        let audio = mono(&mut organ, 60_000, &[note(0, 64, 0.8), off(12_000, 64)]);
        let (held, releasing, gone) = (
            rms(&audio[9_600..12_000]),
            rms(&audio[14_400..16_800]),
            peak(&audio[48_000..]),
        );
        assert!(releasing > held * 0.2, "kind {kind}: {releasing} of {held}");
        assert!(releasing < held * 0.9, "kind {kind}: {releasing} of {held}");
        assert!(
            gone < held * 1.0e-3,
            "kind {kind}: {gone} after the release"
        );

        let mut organ = prepared(kind);
        let audio = mono(
            &mut organ,
            24_000,
            &[note(0, 64, 0.8), NoteEvent::AllSoundOff { frame: 12_000 }],
        );
        assert!(
            peak(&audio[19_200..]) < 1.0e-4,
            "kind {kind}: {}",
            peak(&audio[19_200..])
        );
        assert_eq!(organ.active_voices(), 0);
    }
}

#[test]
fn a_melodica_opens_from_table_hose_to_direct_mouthpiece_and_shares_breath() {
    let high_ratio = |mouthpiece: f32| {
        let mut organ = prepared(MELODICA);
        set(
            &mut organ,
            &[
                ("upper_drawbars", mouthpiece),
                ("click", 0.0),
                ("vibrato", 0.0),
            ],
        );
        let audio = mono(&mut organ, 24_000, &[note(0, 65, 0.8)]);
        let steady = &audio[6_000..22_000];
        let f0 = f64::from(pitch_to_hz(65.0));
        let top: f64 = (8..=12).map(|h| windowed(steady, f0 * h as f64)).sum();
        top / windowed(steady, f0).max(1.0e-12)
    };
    let hose = high_ratio(0.0);
    let direct = high_ratio(1.0);
    assert!(
        direct > hose * 1.45,
        "direct mouthpiece should pass more upper reed harmonics than table hose: hose={hose:.4}, direct={direct:.4}"
    );

    // Four keys sharing one breath play slightly below four independent single-key passes.
    let mut single = prepared(MELODICA);
    set(&mut single, &[("click", 0.0), ("vibrato", 0.0)]);
    let one = rms(&mono(&mut single, 16_000, &[note(0, 60, 0.85)])[4_000..15_000]);

    let mut chord = prepared(MELODICA);
    set(&mut chord, &[("click", 0.0), ("vibrato", 0.0)]);
    let four = rms(&mono(
        &mut chord,
        16_000,
        &[
            note(0, 60, 0.85),
            note(0, 64, 0.85),
            note(0, 67, 0.85),
            note(0, 72, 0.85),
        ],
    )[4_000..15_000]);
    assert!(
        four < one * 2.05 && four > one * 1.2,
        "shared breath should gently compress a full chord: single={one:.4}, chord={four:.4}"
    );
}

#[test]
fn cathedral_drive_adds_lingual_reed_brass_and_high_mixtures_break_in_treble() {
    let reed_brilliance = |drive: f32| {
        let mut organ = prepared(CATHEDRAL);
        set(
            &mut organ,
            &[
                ("drive", drive),
                ("mixture", 0.0),
                ("click", 0.0),
                ("chorus", 0.0),
                ("vibrato", 0.0),
            ],
        );
        let audio = mono(&mut organ, 36_000, &[note(0, 57, 0.85)]);
        let steady = &audio[12_000..32_000];
        let f0 = f64::from(pitch_to_hz(57.0));
        let high: f64 = (7..=14).map(|h| windowed(steady, f0 * h as f64)).sum();
        high / windowed(steady, f0).max(1.0e-12)
    };
    let plein_jeu = reed_brilliance(0.0);
    let grand_tutti = reed_brilliance(1.0);
    assert!(
        grand_tutti > plein_jeu * 2.5,
        "cathedral reed stops should add strong brass upper harmonics: flue={plein_jeu:.4}, tutti={grand_tutti:.4}"
    );

    // Above C6 the Plein Jeu mixture breaks back so the twelfth partial drops out in favour
    // of lower octave/fifth reinforcements.
    let mut treble = prepared(CATHEDRAL);
    set(
        &mut treble,
        &[
            ("sub_drawbars", 0.0),
            ("foundation", 0.0),
            ("upper_drawbars", 0.0),
            ("mixture", 1.0),
            ("drive", 0.0),
            ("click", 0.0),
            ("chorus", 0.0),
            ("vibrato", 0.0),
        ],
    );
    let audio = mono(&mut treble, 24_000, &[note(0, 84, 0.85)]);
    let f0 = f64::from(pitch_to_hz(84.0));
    assert!(
        windowed(&audio[8_000..], f0 * 2.0) > windowed(&audio[8_000..], f0 * 8.0) * 3.0,
        "cathedral mixture should break back in the top octave"
    );
}

#[test]
fn combo_organ_sweeps_from_flute_to_nasal_rc_reed_with_divide_down_tabs() {
    let nasal_ratio = |drive: f32| {
        let mut organ = prepared(COMBO);
        set(
            &mut organ,
            &[
                ("drive", drive),
                ("click", 0.0),
                ("percussion", 0.0),
                ("chorus", 0.0),
                ("vibrato", 0.0),
            ],
        );
        let audio = mono(&mut organ, 24_000, &[note(0, 60, 0.85)]);
        let steady = &audio[6_000..22_000];
        let f0 = f64::from(pitch_to_hz(60.0));
        let reed_band: f64 = (5..=12).map(|h| windowed(steady, f0 * h as f64)).sum();
        reed_band / windowed(steady, f0).max(1.0e-12)
    };
    let flute = nasal_ratio(0.0);
    let reed = nasal_ratio(1.0);
    assert!(
        reed > flute * 2.2,
        "combo Reed/Booster setting should emphasize upper nasal harmonics over Flute: flute={flute:.4}, reed={reed:.4}"
    );
}

#[test]
fn house_organ_locks_sub_phase_in_mono_and_retriggers_twelfth_percussion_on_every_note() {
    // Sub-octave (0.5 * f0) stays centred in mono (zero side component) even with wide stereo
    // ensemble chorus on the upper chord harmonics.
    let mut organ = prepared(HOUSE);
    set(
        &mut organ,
        &[
            ("sub_drawbars", 1.0),
            ("foundation", 0.9),
            ("upper_drawbars", 0.85),
            ("chorus", 0.65),
            ("width", 1.0),
            ("click", 0.0),
            ("vibrato", 0.0),
        ],
    );
    let stereo = render(&mut organ, 24_000, 512, 2, &[note(0, 48, 0.9)]);
    let side: Vec<f32> = stereo[0]
        .iter()
        .zip(&stereo[1])
        .map(|(l, r)| (r - l) * 0.5)
        .collect();
    let mid: Vec<f32> = stereo[0]
        .iter()
        .zip(&stereo[1])
        .map(|(l, r)| (r + l) * 0.5)
        .collect();
    let sub_hz = 0.5 * f64::from(pitch_to_hz(48.0));
    let sub_mid = windowed(&mid[6_000..22_000], sub_hz);
    let sub_side = windowed(&side[6_000..22_000], sub_hz);
    assert!(sub_mid > 0.02, "sub-bass should be strong: {sub_mid}");
    assert!(
        sub_side < sub_mid * 0.01,
        "house sub-bass must remain dead-centre mono: mid={sub_mid}, side={sub_side}"
    );
    assert!(
        rms(&side[6_000..22_000]) > rms(&mid[6_000..22_000]) * 0.08,
        "upper chord harmonics should spread in stereo"
    );

    // Unlike a single-trigger B3, house organ percussion triggers on legato notes too.
    let mut legato_organ = prepared(HOUSE);
    set(
        &mut legato_organ,
        &[
            ("percussion", 2.0),
            ("sub_drawbars", 0.0),
            ("foundation", 0.0),
            ("upper_drawbars", 0.0),
            ("mixture", 0.0),
            ("click", 0.0),
            ("chorus", 0.0),
            ("vibrato", 0.0),
        ],
    );
    let legato = mono(
        &mut legato_organ,
        24_000,
        &[note(0, 60, 0.9), note(12_000, 64, 0.9)],
    );
    let twelfth_e4 = f64::from(pitch_to_hz(64.0 + 19.0));
    let early = windowed(&legato[12_200..13_400], twelfth_e4);
    let late = windowed(&legato[18_000..19_200], twelfth_e4);
    assert!(
        early > 0.015 && early > late * 4.0,
        "second legato note should still trigger woody twelfth percussion: early={early}, late={late}"
    );
}
