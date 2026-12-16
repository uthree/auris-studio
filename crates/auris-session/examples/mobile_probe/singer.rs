use std::{error::Error, fs, path::Path, time::Instant};

use auris_session::prelude::{Acceleration, Note, Session, SessionOptions, Ticks};

pub(super) fn run(cache: &Path) -> Result<String, Box<dyn Error>> {
    let voice = cache
        .parent()
        .ok_or("App storage is unavailable")?
        .join("files/Voices/TestVoice/dsconfig.yaml")
        .canonicalize()?;
    let start_memory = proc_memory("VmRSS");
    let output = tempfile::Builder::new()
        .prefix("auris-singer-")
        .tempdir_in(cache)?;

    let mut session = Session::new(SessionOptions::headless())?;
    session.set_singer_acceleration(Acceleration::Cpu);
    let track = session.add_singer_track("Voice");
    let clip = session.add_midi_clip(track, "Three vowels", Ticks::ZERO, Ticks::from_beats(4.0))?;
    for (beat, pitch) in [60, 64, 67].into_iter().enumerate() {
        let mut note = Note::new(
            pitch,
            Ticks::from_beats(beat as f64),
            Ticks::from_beats(0.75),
        );
        note.lyric = "a".into();
        note.phonemes = vec!["a".into()];
        session.add_note(clip, note)?;
    }
    let saved = session.save_as(&output.path().join("Singer.auris"))?;
    eprintln!("Singer probe loading {}", voice.display());
    let load_start = Instant::now();
    session.set_singer_voice(track, Some(&voice))?;
    let load_seconds = load_start.elapsed().as_secs_f64();
    let load_memory = proc_memory("VmHWM");
    eprintln!("Singer probe loaded in {load_seconds:.3} s; peak {load_memory} KiB");

    let render_start = Instant::now();
    let seconds = session.sing(track, Some(42))?;
    let render_seconds = render_start.elapsed().as_secs_f64();
    let render_memory = proc_memory("VmHWM");
    session.save_in_place()?;
    drop(session);

    let mut reopened = Session::new(SessionOptions::headless())?;
    reopened.open(&saved.document)?;
    let take = reopened
        .project()
        .track(track)
        .and_then(|track| track.kind.as_singer())
        .and_then(|singer| singer.take.as_ref())
        .ok_or("The rendered take did not survive reopening")?;
    if take.seed != 42 {
        return Err("The take lost its render seed".into());
    }
    let source = reopened
        .project()
        .audio_sources
        .get(&take.source)
        .ok_or("The rendered take has no audio source")?;
    let path = source
        .path
        .resolve(reopened.project_folder())
        .ok_or("The rendered take has no audio path")?;
    let rate = hound::WavReader::open(&path)?.spec().sample_rate;
    let audio = auris_session::decode_audio(&path, f64::from(rate))?;
    let frames = audio.frame_count();
    if audio.channel_count() != 1 || frames == 0 {
        return Err("The rendered take must be nonempty mono audio".into());
    }
    let mut peak = 0.0_f32;
    let mut energy = 0.0_f64;
    for &sample in audio.channel(0) {
        if !sample.is_finite() {
            return Err("The rendered take has nonfinite samples".into());
        }
        peak = peak.max(sample.abs());
        energy += f64::from(sample).powi(2);
    }
    let rms = (energy / frames as f64).sqrt();
    if peak < 0.005 || !rms.is_finite() || rms < 0.001 {
        return Err(format!("The rendered take is silent (peak {peak:.6}, RMS {rms:.6})").into());
    }
    let _ = output.keep();
    Ok(format!(
        "Singer probe rendered {seconds:.3} s on the CPU at {rate} Hz ({frames} frames, peak {peak:.6}, RMS {rms:.6}).\n\
         Model load {load_seconds:.3} s, render {render_seconds:.3} s.\n\
         Baseline RSS {start_memory} KiB, peak after load {load_memory} KiB, peak after render {render_memory} KiB.\n\
         Take: {}",
        path.display()
    ))
}

fn proc_memory(field: &str) -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let (_, value) = status
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| *name == field)?;
            value.split_whitespace().next()?.parse().ok()
        })
        .unwrap_or_default()
}
