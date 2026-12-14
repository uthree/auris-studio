//! Renders kana phrases through Auris's VOICEVOX adapter and directly through the Engine.
//!
//! `cargo run -p auris-singer --example voicevox_probe -- <out-dir> [decode-style] [note-ticks]` writes
//! `<n>-auris<velocity>.wav` and `<n>-direct.wav` per phrase plus `phrases.json`, for
//! `tools/eval/voicevox_intelligibility.py` to compare. `AURIS_VOICEVOX_TEST_URL` names the
//! Engine (default `http://127.0.0.1:50021`).
//! On Android, set `AURIS_VOICEVOX_CORE_DIR` to a model folder for an offline
//! smoke test of the first phrase. No Engine comparison is made in this mode.

use std::path::{Path, PathBuf};

use auris_core::{ClipId, MidiClip, Note, PluginState, SingerTrack, TempoMap, Ticks};
use auris_singer::{Acceleration, VoiceModel};
use auris_vocal::{SingerNote, render_expression_frames, render_score};
use serde_json::{Value, json};

const PHRASES: &[&str] = &[
    "さくらさくら",
    "かきくけこ",
    "さしすせそ",
    "たちつてと",
    "なにぬねの",
    "はひふへほ",
    "まみむめも",
    "らりるれろ",
    "がぎぐげご",
    "ざじずぜぞ",
    "ぱぴぷぺぽ",
    "ばびぶべぼ",
    "ありがとう",
    "こんにちは",
    "おはよう",
    "ともだち",
    "あたらしい",
    "さよなら",
    "きらきらひかる",
    "しあわせ",
    "はなびがひかる",
    "ほしのふね",
    "へやのぴあの",
    "ぽすとのぺん",
];

/// Note velocities rendered through Auris; the Engine's own path has no velocity.
const VELOCITIES: &[f32] = &[1.0, 0.8, 0.5];

const PADDING: u32 = 94;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(
        args.next()
            .expect("usage: voicevox_probe <out-dir> [decode-style] [note-ticks]"),
    );
    let decode: u32 = args.next().map_or(3002, |style| style.parse().unwrap());
    let length: i64 = args.next().map_or(480, |ticks| ticks.parse().unwrap());
    let local = std::env::var_os("AURIS_VOICEVOX_CORE_DIR");
    std::fs::create_dir_all(&out).unwrap();
    #[cfg(target_os = "android")]
    let lifecycle = local
        .as_ref()
        .filter(|_| std::env::var_os("AURIS_CORE_TEST_INSTALL").is_some())
        .map(|source| {
            let scratch = tempfile::tempdir_in(&out).unwrap();
            auris_singer::set_voicevox_core_directory(scratch.path().join("installed"));
            install_copy(Path::new(source), scratch.path(), false);
            scratch
        });
    let url = if let Some(root) = &local {
        #[cfg(target_os = "android")]
        if lifecycle.is_none() {
            auris_singer::set_voicevox_core_directory(PathBuf::from(root));
        }
        assert!(
            cfg!(target_os = "android"),
            "CORE is Android-only: {root:?}"
        );
        "voicevox://local".to_owned()
    } else {
        std::env::var("AURIS_VOICEVOX_TEST_URL").unwrap_or_else(|_| "http://127.0.0.1:50021".into())
    };
    let connection = out.join("probe.voicevox.json");
    std::fs::write(
        &connection,
        serde_json::to_vec(&json!({
            "format_version": 1,
            "name": "probe",
            "url": url,
            "styles": [{"name": "probe", "query_style_id": 6000, "decode_style_id": decode}],
        }))
        .unwrap(),
    )
    .unwrap();
    let mut model = if local.is_some() {
        VoiceModel::load_for_automatic_access(&connection, Acceleration::Cpu)
    } else {
        VoiceModel::load(&connection, Acceleration::Cpu)
    }
    .unwrap();
    assert_eq!(model.uses_voicevox_core(), local.is_some());
    let tempo = TempoMap::constant(100.0);
    let mut manifest = Vec::new();
    for (index, phrase) in PHRASES.iter().enumerate() {
        let moras = auris_vocal::split_kana_lyric(phrase).unwrap();
        let stem = format!("{index:02}");
        let mut score = None;
        for velocity in VELOCITIES {
            let track = track(&moras, *velocity, length, model.info().hop_seconds());
            let notes = render_score(&track, &tempo, &auris_core::Tuning::standard());
            let frames = render_expression_frames(&track, &tempo, &auris_core::Tuning::standard());
            let started = std::time::Instant::now();
            let auris = model.sing_score(&frames, &notes, 0, 0).unwrap();
            let elapsed = started.elapsed();
            write_wav(&out.join(format!("{stem}-auris{velocity:.1}.wav")), &auris);
            if local.is_some() {
                assert!(!auris.is_empty() && auris.iter().all(|sample| sample.is_finite()));
                let peak = auris.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
                assert!(peak > 0.0001, "silent take");
                #[cfg(target_os = "android")]
                if let Some(scratch) = &lifecycle {
                    let saved = out.join(format!("{stem}-auris{velocity:.1}.wav"));
                    let bytes = std::fs::read(&saved).unwrap();
                    let invalid = tempfile::tempdir_in(scratch.path()).unwrap();
                    assert!(
                        auris_singer::install_voicevox_core_models(
                            invalid.path(),
                            true,
                            |_| Ok(())
                        )
                        .is_err()
                    );
                    assert!(auris_singer::voicevox_core_installed());
                    install_copy(Path::new(local.as_ref().unwrap()), scratch.path(), true);
                    let replaced = model.sing_score(&frames, &notes, 0, 0).unwrap();
                    assert_eq!(replaced.len(), auris.len());
                    assert!(replaced.iter().any(|x| x.abs() > 0.0001));
                    auris_singer::remove_voicevox_core_models().unwrap();
                    assert!(!auris_singer::voicevox_core_installed());
                    assert!(
                        model.sing_score(&frames, &notes, 0, 0).is_err(),
                        "cache survived removal"
                    );
                    assert_eq!(std::fs::read(saved).unwrap(), bytes);
                    eprintln!(
                        "CORE install, rejected invalid replacement, exchanged, rendered, removed, saved WAV retained"
                    );
                }
                let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
                let peak_memory = status
                    .lines()
                    .find(|line| line.starts_with("VmHWM:"))
                    .unwrap_or("unknown");
                eprintln!(
                    "CORE samples={} peak={peak} elapsed={elapsed:?} {peak_memory}",
                    auris.len()
                );
                return;
            }
            score = Some(notes);
        }
        let direct = direct(&url, decode, &score.unwrap().notes);
        write_wav(&out.join(format!("{stem}-direct.wav")), &direct);
        manifest.push(json!({"id": stem, "kana": phrase}));
        eprintln!("{stem} {phrase}");
    }
    std::fs::write(
        out.join("phrases.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
}

/// Exercise the Android publication path using only disposable copies of the fixture.
#[cfg(target_os = "android")]
fn install_copy(source: &Path, scratch: &Path, replace: bool) {
    let stage = tempfile::tempdir_in(scratch).unwrap();
    let models = stage.path().join("models");
    let dict = models.join("open_jtalk_dic");
    std::fs::create_dir_all(&dict).unwrap();
    for entry in std::fs::read_dir(source).unwrap().map(Result::unwrap) {
        if entry.path().extension().is_some_and(|ext| ext == "vvm") {
            std::fs::copy(entry.path(), models.join(entry.file_name())).unwrap();
        }
    }
    for entry in std::fs::read_dir(source.join("open_jtalk_dic"))
        .unwrap()
        .map(Result::unwrap)
    {
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dict.join(entry.file_name())).unwrap();
        }
    }
    auris_singer::install_voicevox_core_models(&models, replace, |metas| {
        if metas.as_array().is_some_and(|items| !items.is_empty()) {
            Ok(())
        } else {
            Err("no character metadata".into())
        }
    })
    .unwrap();
}

/// One mora to a note, at 100 bpm eighth notes over a stepwise melody.
fn track(moras: &[(String, Vec<String>)], velocity: f32, length: i64, hop: f64) -> SingerTrack {
    let mut clip = MidiClip::new(ClipId(1), "probe", Ticks::ZERO, Ticks(480 * 32));
    let melody = [60, 62, 64, 65, 67, 65, 64, 62];
    for (at, (mora, phonemes)) in moras.iter().enumerate() {
        let mut note = Note::new(
            melody[at % melody.len()],
            Ticks(480 + 480 * at as i64),
            Ticks(length),
        );
        note.velocity = velocity;
        note.lyric = mora.clone();
        note.phonemes = phonemes.clone();
        clip.notes.push(note);
    }
    SingerTrack {
        instrument_id: "auris.synth.vocal".into(),
        instrument_state: PluginState::empty(),
        clips: vec![clip],
        frame_hop: hop,
        voice: None,
        take: None,
    }
}

/// The Engine's own pipeline: one query, one synthesis, nothing adjusted in between.
fn direct(url: &str, decode: u32, notes: &[SingerNote]) -> Vec<f32> {
    let mut padded = vec![json!({"key": null, "frame_length": PADDING, "lyric": ""})];
    padded.extend(notes.iter().map(|note| json!(note)));
    padded.push(json!({"key": null, "frame_length": PADDING, "lyric": ""}));
    let mut query: Value = ureq::post(&format!("{url}/sing_frame_audio_query?speaker=6000"))
        .send_json(json!({"notes": padded}))
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    query["outputSamplingRate"] = json!(24_000);
    query["outputStereo"] = json!(false);
    let bytes = ureq::post(&format!("{url}/frame_synthesis?speaker={decode}"))
        .send_json(query)
        .unwrap()
        .body_mut()
        .read_to_vec()
        .unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
    let scale = f32::from(i16::MAX);
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|sample| f32::from(sample.unwrap()) / scale)
        .collect();
    let hop = 256;
    let start = PADDING as usize * hop;
    samples[start..samples.len() - start].to_vec()
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 24_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}
