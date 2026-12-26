use super::*;
use crate::telemetry::watch;
use auris_core::resonance::response_hz;

fn render(rate: f64, frequency: f64, drive: f32, cabinet: f32) -> Vec<f32> {
    let mut amp = GuitarAmp::new();
    amp.set_param_by_key("drive_db", drive);
    amp.set_param_by_key("output_db", 0.0);
    amp.set_param_by_key("cabinet", cabinet);
    play(&mut amp, rate, frequency, 0.3)
}

fn play(amp: &mut GuitarAmp, rate: f64, frequency: f64, level: f32) -> Vec<f32> {
    amp.prepare(&PrepareContext::new(rate, 256, 1));
    let mut result = Vec::new();
    let mut buffer = AudioBuffer::new(1, 256, rate);
    for block in 0..64 {
        for (index, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (std::f64::consts::TAU * frequency * (block * 256 + index) as f64 / rate)
                .sin() as f32
                * level;
        }
        amp.process(
            &mut buffer,
            &ProcessContext::realtime(rate, 256, 0, 120.0, true),
        );
        result.extend_from_slice(buffer.channel(0));
    }
    result
}

fn amplitude(samples: &[f32], frequency: f64, rate: f64) -> f64 {
    let mut real = 0.0;
    let mut imaginary = 0.0;
    for (index, sample) in samples.iter().enumerate() {
        let phase = std::f64::consts::TAU * frequency * index as f64 / rate;
        real += f64::from(*sample) * phase.cos();
        imaginary += f64::from(*sample) * phase.sin();
    }
    real.hypot(imaginary) / samples.len() as f64
}

#[test]
fn oversampling_reduces_the_folded_third_harmonic() {
    let audio = render(48000.0, 10000.0, 30.0, 0.0);
    let raw: Vec<_> = (0..4800)
        .map(|index| {
            saturate(
                (std::f32::consts::TAU * 10000.0 * index as f32 / 48000.0).sin() * 0.3,
                10.0_f32.powf(30.0 / 20.0),
            )
        })
        .collect();
    let folded = amplitude(&audio[8000..12800], 18000.0, 48000.0);
    let unfiltered = amplitude(&raw, 18000.0, 48000.0);
    assert!(
        folded < unfiltered * 0.05,
        "folded harmonic: {folded}, direct shaping: {unfiltered}"
    );
}

#[test]
fn cabinet_attenuates_high_frequencies_and_preserves_the_midrange() {
    let level = |hz, cabinet| {
        let audio = render(48000.0, hz, 0.0, cabinet);
        amplitude(&audio[8000..12800], hz, 48000.0)
    };
    assert!(level(10000.0, 1.0) < level(10000.0, 0.0) * 0.05);
    assert!(level(1000.0, 1.0) > level(1000.0, 0.0) * 0.5);
}

#[test]
fn drive_adds_harmonics_and_the_declared_fir_latency_is_32_frames() {
    let clean = render(48000.0, 250.0, 0.0, 0.0);
    let lead = render(48000.0, 250.0, 28.0, 0.0);
    let ratio = |audio: &[f32]| {
        amplitude(&audio[8000..12800], 750.0, 48000.0)
            / amplitude(&audio[8000..12800], 250.0, 48000.0)
    };
    assert!(ratio(&lead) > ratio(&clean) * 4.0);
    assert_eq!(GuitarAmp::new().latency_frames(), 32);
    let mut amp = GuitarAmp::new();
    amp.set_param_by_key("drive_db", 0.0);
    amp.set_param_by_key("output_db", 0.0);
    amp.set_param_by_key("cabinet", 0.0);
    amp.prepare(&PrepareContext::new(48000.0, 128, 1));
    let mut impulse = AudioBuffer::new(1, 128, 48000.0);
    impulse.channel_mut(0)[0] = 0.001;
    amp.process(
        &mut impulse,
        &ProcessContext::realtime(48000.0, 128, 0, 120.0, true),
    );
    let peak = impulse
        .channel(0)
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
        .unwrap()
        .0;
    assert_eq!(peak, amp.latency_frames());
}

#[test]
fn zero_db_drive_has_unity_small_signal_gain() {
    assert!((saturate(0.001, 1.0) / 0.001 - 1.0).abs() < 0.00001);
    let amp = GuitarAmp::new();
    let drive = amp
        .parameters()
        .iter()
        .find(|param| param.key == "drive_db")
        .unwrap();
    assert_eq!(drive.max, 48.0);
}

#[test]
fn extreme_controls_and_sample_rates_stay_finite_and_reset_to_silence() {
    for rate in [8000.0, 44100.0, 48000.0, 96000.0, 192000.0] {
        let mut amp = GuitarAmp::new();
        let controls: Vec<_> = amp.parameters().iter().map(|p| (p.id, p.max)).collect();
        for (id, value) in controls {
            amp.set_param(id, value);
        }
        amp.prepare(&PrepareContext::new(rate, 256, 2));
        let mut buffer = AudioBuffer::stereo(256, rate);
        let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
        for block in 0..16 {
            for samples in buffer.channels_mut() {
                for (index, sample) in samples.iter_mut().enumerate() {
                    *sample = ((block * 256 + index) as f32 * 0.07).sin() * 4.0;
                }
            }
            amp.process(&mut buffer, &ctx);
            assert!(
                buffer
                    .channels()
                    .iter()
                    .flatten()
                    .all(|sample| sample.is_finite() && sample.abs() < 16.0)
            );
        }
        amp.reset();
        buffer.clear();
        amp.process(&mut buffer, &ctx);
        assert_eq!(buffer.peak(), 0.0);
    }
}

#[test]
fn the_response_it_shows_is_what_a_quiet_tone_gets() {
    for cabinet in [0.0, 1.0, 2.0] {
        let response = guitar_amp_response_db(6.0, -4.0, 5.0, cabinet, 48000.0);
        for index in [20, 40, 55, 70, 85] {
            let hz = f64::from(response_hz(index));
            let mut amp = GuitarAmp::new();
            for (key, value) in [
                ("drive_db", 0.0),
                ("bass_db", 6.0),
                ("mid_db", -4.0),
                ("treble_db", 5.0),
                ("cabinet", cabinet),
                ("output_db", 0.0),
            ] {
                assert!(amp.set_param_by_key(key, value));
            }
            let audio = play(&mut amp, 48000.0, hz, 0.01);
            // Twice what one of a real tone's two halves comes to.
            let heard = 20.0 * (amplitude(&audio[6784..], hz, 48000.0) * 2.0 / 0.01).log10();
            assert!(
                (heard - f64::from(response[index])).abs() < 0.3,
                "cabinet {cabinet}: {hz:.0} Hz came out at {heard} dB, not {}",
                response[index]
            );
        }
    }
}

#[test]
fn the_points_are_on_the_curve_and_the_response_follows_the_knobs() {
    let mut amp = GuitarAmp::new();
    amp.set_param_by_key("drive_db", 18.0);
    let monitor = watch(&amp);
    play(&mut amp, 48000.0, 200.0, 0.5);
    let frame = monitor.read().unwrap();
    assert_eq!(frame.trace_len, RESONANCE_CURVE);
    let drive = db_to_gain(18.0);
    for [sample, shaped] in frame.trace {
        assert!((shaped - saturate(sample, drive)).abs() < 1.0e-6);
    }
    // Half of full scale going in is half of full scale at the clipping, with the tone flat.
    let peak = frame
        .trace
        .iter()
        .fold(0.0_f32, |peak, [x, _]| peak.max(x.abs()));
    assert!((peak - 0.5).abs() < 0.02, "{peak}");
    let curve = guitar_amp_curve(18.0);
    assert!(
        curve
            .iter()
            .zip(frame.curve)
            .all(|(a, b)| (a[1] - b[1]).abs() < 1.0e-4)
    );
    assert_eq!(
        frame.response,
        guitar_amp_response_db(0.0, 0.0, 0.0, 1.0, 48000.0)
    );

    // What is kept of the response is thrown away when a knob that is in it moves.
    amp.set_param_by_key("bass_db", 9.0);
    play(&mut amp, 48000.0, 200.0, 0.5);
    let frame = monitor.read().unwrap();
    assert_eq!(
        frame.response,
        guitar_amp_response_db(9.0, 0.0, 0.0, 1.0, 48000.0)
    );
    assert_eq!(frame.values[1..5], [9.0, 0.0, 0.0, 1.0]);
}
