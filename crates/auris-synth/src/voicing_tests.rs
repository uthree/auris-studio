//! Numeric guards for upper-midrange voicing and retained fundamentals.

use auris_core::{Instrument, NoteEvent, Parameterized};
use auris_dsp::{Biquad, BiquadCoefficients};

use crate::test_support::{Rig, goertzel, rms};
use crate::{Chiptune, Choir, Fm2, Model, Organ, Physical, Vocal, Wavetable, WavetablePatch};

/// One of the three folk reeds: a bagpipe, a shanai or a duduk.
fn folk_reed(instrument: f32) -> Box<dyn Instrument> {
    let mut reed = Physical::new(Model::Bagpipe);
    reed.set_param_by_key("instrument", instrument);
    Box::new(reed)
}

#[test]
fn bright_instruments_reduce_upper_midrange_without_losing_the_note() {
    // Each ceiling is below the measured pre-change band/fundamental amplitude ratio. The
    // minimum fundamentals are absolute amplitudes, so the synths play at the level they were
    // measured at rather than at today's default, which `loudness_tests` sets.
    type Probe = (Box<dyn Instrument>, u8, bool, f64, f64);
    let cases: [Probe; 37] = [
        // The piano's C6 sits about 9 dB under C4, as measured on a grand.
        (Box::new(Physical::new(Model::Piano)), 84, true, 0.65, 0.012),
        (
            {
                let mut piano = Physical::new(Model::ElectricPiano);
                piano.set_param_by_key("instrument", 0.0);
                Box::new(piano)
            },
            76,
            true,
            0.38,
            0.060,
        ),
        (
            {
                let mut piano = Physical::new(Model::ElectricPiano);
                piano.set_param_by_key("instrument", 1.0);
                Box::new(piano)
            },
            76,
            true,
            0.17,
            0.080,
        ),
        (
            {
                let mut piano = Physical::new(Model::ElectricPiano);
                piano.set_param_by_key("instrument", 2.0);
                Box::new(piano)
            },
            76,
            true,
            0.47,
            0.040,
        ),
        (
            Box::new(Physical::new(Model::HammeredDulcimer)),
            74,
            true,
            0.85,
            0.008,
        ),
        (
            Box::new(Physical::new(Model::Guitar)),
            85,
            true,
            0.345,
            0.0083,
        ),
        (
            Box::new(Physical::new(Model::ElectricGuitar)),
            85,
            true,
            0.80,
            0.044,
        ),
        (Box::new(Physical::new(Model::Harp)), 79, true, 0.26, 0.050),
        (Box::new(Physical::new(Model::Koto)), 79, true, 0.65, 0.040),
        (Box::new(Physical::new(Model::Sitar)), 79, true, 0.90, 0.040),
        (
            Box::new(Physical::new(Model::Harpsichord)),
            79,
            true,
            0.52,
            0.070,
        ),
        (
            Box::new(Physical::new(Model::Mallet)),
            79,
            true,
            0.18,
            0.080,
        ),
        (Box::new(Physical::new(Model::Bell)), 76, true, 0.82, 0.028),
        (
            Box::new(Physical::new(Model::Handpan)),
            76,
            true,
            0.30,
            0.050,
        ),
        // A taiko's stroke is its hide and the boom under it; the bell and the block are
        // where the family is bright.
        (Box::new(Physical::new(Model::Taiko)), 72, true, 0.58, 0.026),
        (
            {
                let mut bell = Physical::new(Model::Taiko);
                bell.set_param_by_key("instrument", 3.0);
                Box::new(bell)
            },
            76,
            true,
            0.57,
            0.052,
        ),
        (
            {
                let mut block = Physical::new(Model::Taiko);
                block.set_param_by_key("instrument", 4.0);
                Box::new(block)
            },
            76,
            true,
            0.23,
            0.050,
        ),
        (
            Box::new(Physical::new(Model::Violin)),
            85,
            false,
            0.85,
            0.012,
        ),
        (Box::new(Physical::new(Model::Erhu)), 85, false, 0.75, 0.040),
        (
            Box::new(Physical::new(Model::Clarinet)),
            77,
            false,
            0.23,
            0.13,
        ),
        (
            Box::new(Physical::new(Model::Saxophone)),
            76,
            false,
            0.80,
            0.030,
        ),
        (folk_reed(0.0), 76, false, 0.65, 0.020),
        (folk_reed(1.0), 76, false, 1.05, 0.016),
        (folk_reed(2.0), 72, false, 0.16, 0.10),
        (
            Box::new(Physical::new(Model::TinWhistle)),
            86,
            false,
            0.30,
            0.085,
        ),
        (
            Box::new(Physical::new(Model::Shakuhachi)),
            79,
            false,
            0.45,
            0.070,
        ),
        // A vessel has next to nothing up there to lose.
        (
            Box::new(Physical::new(Model::Ocarina)),
            79,
            false,
            0.15,
            0.070,
        ),
        (
            Box::new(Physical::new(Model::Brass)),
            72,
            false,
            1.45,
            0.030,
        ),
        (Box::new(Choir::new()), 72, false, 0.35, 0.030),
        // The tonewheel organ's upper drawbars and mixture, which is all of its top.
        (Box::new(Organ::new()), 72, false, 0.32, 0.040),
        (
            {
                let mut synth = Chiptune::new();
                synth.set_param_by_key("pulse_width", 0.125);
                synth.set_param_by_key("level", -6.0);
                Box::new(synth)
            },
            84,
            false,
            0.76,
            0.14,
        ),
        (
            {
                let mut synth = Chiptune::new();
                synth.set_param_by_key("waveform", 2.0);
                synth.set_param_by_key("level", -6.0);
                Box::new(synth)
            },
            84,
            false,
            0.39,
            0.18,
        ),
        (
            {
                let mut synth = Fm2::new();
                synth.set_param_by_key("ratio", 1.0);
                synth.set_param_by_key("level", -9.0);
                Box::new(synth)
            },
            84,
            true,
            0.84,
            0.078,
        ),
        (Box::new(Vocal::new()), 81, false, 0.48, 0.028),
        (
            Box::new(Wavetable::new(WavetablePatch::FmEp)),
            84,
            true,
            0.32,
            0.10,
        ),
        (
            Box::new(Wavetable::new(WavetablePatch::GlassBell)),
            84,
            true,
            0.77,
            0.046,
        ),
        (
            Box::new(Wavetable::new(WavetablePatch::FormantLead)),
            84,
            false,
            1.30,
            0.027,
        ),
    ];
    let mut failures = Vec::new();
    for (instrument, pitch, attack, ceiling, minimum_fundamental) in cases {
        let name = instrument.descriptor().id.to_string();
        let mut rig = Rig::new(instrument, 48_000.0, 256, 2);
        let audio = rig.render(86_400, &[NoteEvent::note_on(0, pitch, 1.0)]);
        let mut highpass = Biquad::new(BiquadCoefficients::highpass(
            48_000.0,
            2_000.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ));
        let mut lowpass = Biquad::new(BiquadCoefficients::lowpass(
            48_000.0,
            5_000.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ));
        let band: Vec<_> = audio
            .iter()
            .map(|x| lowpass.process_sample(highpass.process_sample(*x)))
            .collect();
        let window = if attack { 0..7_200 } else { 7_200..21_600 };
        let frequency = 440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2();
        // A stiff string's fundamental is not quite on its key: the strongest reading
        // within a sixth of a semitone.
        let fundamental = (-16..=16)
            .map(|cents| {
                let near = frequency * (f64::from(cents) / 1200.0).exp2();
                goertzel(&audio[window.clone()], 48_000.0, near)
            })
            .fold(0.0, f64::max);
        let ratio = f64::from(rms(&band[window])) / fundamental;
        if fundamental <= minimum_fundamental {
            failures.push(format!("{name}: fundamental {fundamental:.4}"));
        }
        if ratio >= ceiling {
            failures.push(format!(
                "{name}: upper-midrange/fundamental {ratio:.3}, ceiling {ceiling}"
            ));
        }
        println!("{name}: fundamental {fundamental:.4} ratio {ratio:.3}");
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
