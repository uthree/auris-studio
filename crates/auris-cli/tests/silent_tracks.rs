//! A render that would be missing a part is refused, not written and called a success.
//!
//! An offline render does not fail when a track has nothing to play its notes with: the track is
//! silence and the file is written. A song whose every part played one SoundFont, after that
//! font's file had been deleted, rendered to three minutes at -120 dBFS with exit code 0 — and a
//! batch of sixteen such renders carried seven of them into a measurement before anyone looked.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use auris_session::prelude::*;
use auris_session::{Session, SessionOptions};

/// A saved song with one part that sounds and one — `Lost Piano` — that has notes and no sound.
///
/// The silent part is a SoundFont player with no sound chosen, which is what a track is left
/// with when its font cannot be found, and needs no font file to set up.
fn song(folder: &tempfile::TempDir) -> PathBuf {
    let mut session = Session::new(SessionOptions::headless()).unwrap();
    let sounding = session.add_default_instrument_track("Synth").unwrap();
    let silent = session
        .add_instrument_track("Lost Piano", SAMPLER_ID)
        .unwrap();
    for track in [sounding, silent] {
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
    }
    session.save_as(&folder.path().join("Song.auris")).unwrap();
    session.path().unwrap().to_owned()
}

fn render(document: &Path, output: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("render")
        .arg(document)
        .arg("-o")
        .arg(output)
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn a_render_missing_a_part_is_refused_and_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let document = song(&folder);
    let output = folder.path().join("mix.wav");

    let run = render(&document, &output, &[]);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        !run.status.success(),
        "a mix without one of its parts must not exit 0: {stderr}"
    );
    assert!(
        !output.exists(),
        "and nothing may be written for a later step to mistake for the song"
    );
    assert!(
        stderr.contains("Lost Piano"),
        "the track is named: {stderr}"
    );
    assert!(
        !stderr.contains("Synth:"),
        "the part that sounds is not: {stderr}"
    );
    assert!(
        stderr.contains("--allow-silent"),
        "the way past is named: {stderr}"
    );
}

#[test]
fn allow_silent_writes_the_file_and_says_what_is_not_in_it() {
    let folder = tempfile::tempdir().unwrap();
    let document = song(&folder);
    let output = folder.path().join("mix.wav");

    let run = render(&document, &output, &["--allow-silent"]);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "render failed: {stderr}");
    assert!(output.is_file());
    assert!(
        stderr.contains("warning") && stderr.contains("Lost Piano"),
        "the missing part is still said: {stderr}"
    );
}

#[test]
fn stems_are_refused_too() {
    let folder = tempfile::tempdir().unwrap();
    let document = song(&folder);
    let stems = folder.path().join("Stems");

    let run = Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("render")
        .arg(&document)
        .arg("--stems")
        .arg(&stems)
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        !stems.exists(),
        "not even the folder: a stem of silence is the same mistake per track"
    );
}
