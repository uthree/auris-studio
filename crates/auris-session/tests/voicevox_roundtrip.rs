//! Opt-in integration check for saved singing takes with an external VOICEVOX Engine.

use auris_session::{
    Session, SessionOptions, SingerTakeState,
    prelude::{Note, OfflineOptions, RenderProgress, Ticks},
};

fn mix(session: &mut Session) -> Vec<f32> {
    let audio = session
        .render_job()
        .render(
            &OfflineOptions::whole_project(),
            &mut RenderProgress::default(),
        )
        .unwrap();
    assert!(audio.peak() > 1.0e-5, "the singer must be audible");
    let samples: Vec<_> = audio.iter_channels().flatten().copied().collect();
    assert!(samples.iter().all(|sample| sample.is_finite()));
    samples
}

#[test]
#[ignore = "requires AURIS_VOICEVOX_TEST_URL and Engine styles 6000 and 3001"]
fn saved_take_renders_without_the_engine_connection() {
    let url = std::env::var("AURIS_VOICEVOX_TEST_URL").expect("set the test Engine URL");
    let folder = tempfile::tempdir().unwrap();
    let connection = tempfile::tempdir().unwrap();
    let path = connection.path().join("test.voicevox.json");
    let config = serde_json::json!({
        "format_version": 1, "name":"Test voice", "url":url,
        "styles":[{"name":"Test style","query_style_id":6000,"decode_style_id":3001}]
    });
    std::fs::write(&path, config.to_string()).unwrap();
    let mut session = Session::new(SessionOptions::headless()).unwrap();
    let track = session.add_singer_track("Lead");
    let clip = session
        .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::from_beats(4.))
        .unwrap();
    for (index, (pitch, lyric)) in [(60, "か"), (62, "え"), (64, "る")].into_iter().enumerate() {
        session
            .add_note(
                clip,
                Note::new(pitch, Ticks::from_beats(index as f64), Ticks::QUARTER),
            )
            .unwrap();
        session.set_note_lyric(clip, index, lyric).unwrap();
    }
    session.set_singer_voice(track, Some(&path)).unwrap();
    session
        .set_singer_speaker(track, Some("Test style"))
        .unwrap();
    assert!(session.sing(track, Some(17)).unwrap() > 0.);
    assert_eq!(
        session.singer_take_state(track).unwrap(),
        SingerTakeState::Current
    );
    let before = mix(&mut session);
    let document = session
        .save_as(&folder.path().join("Song.auris"))
        .unwrap()
        .document;
    drop(session);
    // Reopen to avoid serving the retake from the in-memory phrase cache.
    let mut retake = Session::new(SessionOptions::headless()).unwrap();
    retake.open(&document).unwrap();
    let revision = retake.revision();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let voice = retake
        .begin_singer_track_voice_load(track)
        .unwrap()
        .run(&cancel)
        .unwrap()
        .expect("voice loading was not cancelled");
    let plan = retake
        .sing_plan_from_voice_load(track, None, &voice)
        .unwrap();
    let result = retake.begin_singer_landing(&plan).unwrap().render(
        &plan,
        &voice.model(),
        &cancel,
        |done, total| {
            if done > 0 && done < total {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        },
    );
    assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
    assert!(matches!(
        result,
        Err(auris_session::SessionError::Sing(
            auris_singer::SingError::Cancelled
        ))
    ));
    assert_eq!(retake.revision(), revision);
    assert!(!retake.is_dirty());
    assert_eq!(
        retake.singer_take_state(track).unwrap(),
        SingerTakeState::Current
    );
    assert_eq!(mix(&mut retake), before);
    drop(retake);
    // No connection file or cached model can supply the reopened song.
    connection.close().unwrap();
    let mut reopened = Session::new(SessionOptions::headless()).unwrap();
    reopened.open(&document).unwrap();
    let after = mix(&mut reopened);
    assert_eq!(before.len(), after.len());
    let delta = before
        .iter()
        .zip(&after)
        .map(|(a, b)| (a - b).abs())
        .fold(0_f32, f32::max);
    eprintln!(
        "Saved take: {} samples, maximum difference {delta}",
        after.len()
    );
    assert!(delta < 1.0e-6);
}
