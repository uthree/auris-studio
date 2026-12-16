use std::{error::Error, fmt::Write, path::Path, thread, time::Duration};

use auris_session::prelude::{Note, OfflineOptions, Session, SessionOptions, Ticks};

pub(super) fn run(parent: &Path, play: bool) -> Result<String, Box<dyn Error>> {
    std::fs::create_dir_all(parent)?;
    let output = tempfile::Builder::new()
        .prefix("auris-mobile-")
        .tempdir_in(parent)?;

    let mut options = SessionOptions::headless();
    options.audio = play;
    let mut session = Session::new(options)?;
    let track = session.add_default_instrument_track("Piano")?;
    let clip = session.add_midi_clip(track, "Four notes", Ticks::ZERO, Ticks::from_beats(4.0))?;
    let pitches = [60, 64, 67, 72];
    for (beat, pitch) in pitches.into_iter().enumerate() {
        session.add_note(
            clip,
            Note::new(
                pitch,
                Ticks::from_beats(beat as f64),
                Ticks::from_beats(0.75),
            ),
        )?;
    }
    assert!(session.undo().is_some());
    assert_eq!(session.project().midi_clip(clip).unwrap().1.notes.len(), 3);
    assert!(session.redo().is_some());

    let saved = session.save_as(&output.path().join("Probe.auris"))?;
    assert!(saved.uncollected.is_empty());
    session.new_project();
    assert!(session.open(&saved.document)?.is_empty());
    let notes = &session.project().midi_clip(clip).unwrap().1.notes;
    assert!(notes.iter().map(|note| note.pitch).eq(pitches));

    let wav = output.path().join("Probe.wav");
    let summary = session.render_job().render_to_wav(
        &wav,
        &Default::default(),
        &OfflineOptions::default().with_range(0, 96_000),
        &mut Default::default(),
    )?;
    let reader = hound::WavReader::open(wav)?;
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.duration(), 96_000);
    assert!(summary.peak_db.is_finite() && summary.peak_db > -60.0);
    let mut report = format!(
        "Edited, saved, reopened and rendered {} stereo frames at 48 kHz (peak {:.2} dBFS)\nArtifacts: {}",
        summary.frames,
        summary.peak_db,
        output.keep().display(),
    );

    if play {
        assert!(session.audio_status().running, "could not open live output");
        session.set_audio_suspended(true)?;
        assert!(!session.audio_status().running, "output was not suspended");
        session.set_audio_suspended(false)?;
        let status = session.audio_status();
        assert!(
            status.running && status.host.is_some(),
            "no live output stream"
        );
        session.play();
        let mut peak = 0.0f32;
        for _ in 0..30 {
            thread::sleep(Duration::from_millis(25));
            peak = peak.max(session.meters().master_peak());
        }
        let playhead = session.playhead();
        session.stop();
        assert!(
            playhead > Ticks::ZERO,
            "audio callback did not advance transport"
        );
        assert!(peak > 0.001, "live output meter stayed silent");
        write!(
            report,
            "\nReopened {} stream at {} Hz. Audio callback reached {} ticks (meter peak {:.3}).",
            status.host.unwrap(),
            status.sample_rate,
            playhead.raw(),
            peak,
        )?;
    }
    Ok(report)
}
