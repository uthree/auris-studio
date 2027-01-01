//! Benchmark for timbre feature extraction, timbre map indexing and drum map indexing.

use std::path::PathBuf;
use std::time::Instant;

use auris_core::AudioBuffer;
use auris_dsp::timbre::timbre_features;
use auris_session::{Session, SessionOptions, TimbreMapControl};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut sf2_paths: Vec<PathBuf> = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--sf2"
            && let Some(path) = args.next()
        {
            sf2_paths.push(PathBuf::from(path));
        }
    }

    // 1. Standalone timbre_features micro-benchmark (48 kHz, 1.0 s stereo x 200).
    let mut audio = AudioBuffer::stereo(48_000, 48_000.0);
    for ch in 0..2 {
        for (i, sample) in audio.channel_mut(ch).iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            let env = (-t * 2.5).exp();
            let phase = std::f32::consts::TAU * t;
            *sample = env
                * (0.5 * (440.0 * phase).sin()
                    + 0.25 * (880.0 * phase).sin()
                    + 0.15 * (1320.0 * phase).sin());
        }
    }
    let started = Instant::now();
    let mut checksum = 0.0f64;
    for _ in 0..200 {
        let features = timbre_features(&audio, 0.6).unwrap().unwrap();
        checksum += features.iter().sum::<f64>();
    }
    let feat_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "timbre_features (200x 48kHz 1s stereo): {feat_ms:.1} ms ({:.2} ms/call, checksum={checksum:.6})",
        feat_ms / 200.0
    );

    // 2. Session setup.
    let mut session = Session::new(SessionOptions::headless()).unwrap();
    for path in &sf2_paths {
        if let Err(err) = session.import_soundfont(path) {
            eprintln!("failed to load {}: {err}", path.display());
        }
    }
    println!("loaded soundfonts: {}", session.soundfonts().count());

    // 3. TimbreMapJob::without_plugins (cold, no disk cache reuse for builtins).
    let control = TimbreMapControl::default();
    let started = Instant::now();
    let map = session
        .timbre_map_job(&[])
        .without_plugins()
        .refreshed()
        .run(&control)
        .unwrap();
    let timbre_ms = started.elapsed().as_secs_f64() * 1000.0;
    let axis_sum: f64 = map.positions().iter().flat_map(|p| p.iter().copied()).sum();
    println!(
        "TimbreMapJob (without_plugins): {timbre_ms:.1} ms | sounds={} skipped={} clusters={} axis_sum={axis_sum:.6}",
        map.sounds.len(),
        map.skipped.len(),
        map.cluster_summaries().len(),
    );

    // 4. DrumMapJob::without_plugins.
    let control = TimbreMapControl::default();
    let started = Instant::now();
    let drum_map = session
        .drum_map_job(&[])
        .without_plugins()
        .refreshed()
        .run(&control)
        .unwrap();
    let drum_ms = started.elapsed().as_secs_f64() * 1000.0;
    let drum_axis_sum: f64 = drum_map
        .positions()
        .iter()
        .flat_map(|p| p.iter().copied())
        .sum();
    println!(
        "DrumMapJob (without_plugins): {drum_ms:.1} ms | kits={} skipped={} clusters={} axis_sum={drum_axis_sum:.6}",
        drum_map.points().len(),
        drum_map.skipped.len(),
        drum_map.cluster_summaries().len(),
    );
}
