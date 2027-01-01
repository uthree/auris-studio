//! Benchmark for timbre feature extraction, timbre map indexing and drum map indexing.

use std::path::PathBuf;
use std::time::Instant;

use auris_core::AudioBuffer;
use auris_dsp::timbre::timbre_features;
use auris_session::{Session, SessionOptions, TimbreMapControl};

fn main() {
    if let Some(code) = auris_session::handle_plugin_discovery_worker() {
        std::process::exit(code);
    }

    let mut args = std::env::args().skip(1);
    let mut sf2_paths: Vec<PathBuf> = Vec::new();
    let mut plugin_paths: Vec<PathBuf> = Vec::new();
    let mut measure_cache = false;
    let mut skip_micro = false;
    let mut skip_drums = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sf2" => {
                if let Some(path) = args.next() {
                    sf2_paths.push(PathBuf::from(path));
                }
            }
            "--plugin-dir" => {
                if let Some(path) = args.next() {
                    plugin_paths.push(PathBuf::from(path));
                }
            }
            "--measure-cache" => measure_cache = true,
            "--skip-micro" => skip_micro = true,
            "--skip-drums" => skip_drums = true,
            _ => {}
        }
    }

    // 1. Standalone timbre_features micro-benchmark (48 kHz, 1.0 s stereo x 200).
    if !skip_micro {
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
    }

    // 2. Session setup.
    let mut session = Session::new(SessionOptions::headless()).unwrap();
    for path in &sf2_paths {
        if let Err(err) = session.import_soundfont(path) {
            eprintln!("failed to load {}: {err}", path.display());
        }
    }
    println!(
        "loaded soundfonts: {} | plugin_dirs: {}",
        session.soundfonts().count(),
        plugin_paths.len()
    );

    // 3. TimbreMapJob (with plugins when --plugin-dir is given, otherwise without_plugins).
    let run_timbre = |refresh: bool| {
        let control = TimbreMapControl::default();
        let mut job = session.timbre_map_job(&plugin_paths);
        if plugin_paths.is_empty() {
            job = job.without_plugins();
        }
        if refresh {
            job = job.refreshed();
        }
        let started = Instant::now();
        let map = job.run(&control).unwrap();
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let axis_sum: f64 = map.positions().iter().flat_map(|p| p.iter().copied()).sum();
        let label = if refresh { "refreshed" } else { "cached" };
        println!(
            "TimbreMapJob ({label}): {ms:.1} ms | sounds={} worker_sounds={} skipped={} limited={} clusters={} axis_sum={axis_sum:.6}",
            map.sounds.len(),
            map.worker_sounds,
            map.skipped.len(),
            map.limited,
            map.cluster_summaries().len(),
        );
        if !map.skipped.is_empty() {
            for item in map.skipped.iter().take(5) {
                println!("  skipped: {item}");
            }
        }
    };
    run_timbre(true);
    if measure_cache {
        run_timbre(false);
    }

    // 4. DrumMapJob.
    if !skip_drums {
        let run_drums = |refresh: bool| {
            let control = TimbreMapControl::default();
            let mut job = session.drum_map_job(&plugin_paths);
            if plugin_paths.is_empty() {
                job = job.without_plugins();
            }
            if refresh {
                job = job.refreshed();
            }
            let started = Instant::now();
            let drum_map = job.run(&control).unwrap();
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let drum_axis_sum: f64 = drum_map
                .positions()
                .iter()
                .flat_map(|p| p.iter().copied())
                .sum();
            let label = if refresh { "refreshed" } else { "cached" };
            println!(
                "DrumMapJob ({label}): {ms:.1} ms | kits={} skipped={} clusters={} axis_sum={drum_axis_sum:.6}",
                drum_map.points().len(),
                drum_map.skipped.len(),
                drum_map.cluster_summaries().len(),
            );
        };
        run_drums(true);
        if measure_cache {
            run_drums(false);
        }
    }
}
