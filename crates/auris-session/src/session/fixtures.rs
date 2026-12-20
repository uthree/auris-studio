//! What the tests of every file here are written against.
//!
//! `#[cfg(test)]` and nothing else. Nearly every test in this module opens a headless session and
//! then asks one question of it, and a good few need a track with a clip on it, a font the
//! document names, a progression already stamped, or a directory that cleans itself up — so those
//! live where each file's own tests can reach them rather than being copied into eleven.
//!
//! [`undo_depth`] is the odd one out and worth knowing about: it counts the history by walking it
//! to the bottom and back, so it is only safe as the *last* question a test asks about steps.

use std::path::{Path, PathBuf};

use auris_core::theory::numeral::Numeral;
use auris_core::time::Ticks;
use auris_core::{AssetPath, AudioBuffer, ClipId, Note, SoundFontId, TrackId};

use super::{Session, SessionOptions};

pub(super) fn session() -> Session {
    Session::new(SessionOptions::headless()).expect("a headless session always opens")
}

/// How many steps deep the undo stack is, counted by walking it.
pub(super) fn undo_depth(session: &mut Session) -> usize {
    let mut depth = 0;
    while session.undo().is_some() {
        depth += 1;
    }
    while session.redo().is_some() {}
    depth
}

/// Registers a font in the document without a file behind it.
///
/// Enough to exercise commands that decide what a track *plays*. Tests that need decoded
/// samples use [`Scratch::soundfont`] instead.
pub(super) fn named_font(session: &mut Session, name: &str) -> SoundFontId {
    session.project.add_soundfont(
        name,
        AssetPath::external(format!("/fonts/{name}.sf2")),
        1024,
    )
}

/// A directory under the system temp area that deletes itself when the test ends.
pub(super) struct Scratch {
    path: PathBuf,
}

impl Scratch {
    pub(super) fn new(name: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        // macOS exposes its temporary directory through `/var`, which is a symlink to
        // `/private/var`. Tests of automatic file access need the real path so that the system
        // redirect is not mistaken for the hostile redirect each fixture is trying to create.
        let temp_dir = std::env::temp_dir();
        let temp_dir = if cfg!(target_os = "macos") {
            std::fs::canonicalize(temp_dir).expect("the system temp directory can be resolved")
        } else {
            temp_dir
        };
        let path = temp_dir.join(format!(
            "auris-session-{}-{unique}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("a temp directory can be made");
        Self { path }
    }

    pub(super) fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Writes a short tone so `import_audio` has a real file to decode.
    pub(super) fn tone(&self, name: &str) -> PathBuf {
        write_tone(&self.join(name), 480)
    }

    /// Writes a tiny, valid SF2 with one preset and a short silent sample.
    pub(super) fn soundfont(&self, name: &str) -> PathBuf {
        let path = self.join(name);
        std::fs::write(&path, test_soundfont::bytes()).expect("a tiny SoundFont writes");
        path
    }
}

/// Writes a decodable tone of `frames` frames wherever it is asked to.
///
/// The length is a parameter because the tests about a file that moved turn on two files of
/// the same name being different files, and the length is what makes them different sizes.
pub(super) fn write_tone(path: &Path, frames: usize) -> PathBuf {
    let mut buffer = AudioBuffer::new(2, frames, 48_000.0);
    for channel in 0..2 {
        for (frame, sample) in buffer.channel_mut(channel).iter_mut().enumerate() {
            *sample = (frame as f32 * 0.01).sin() * 0.5;
        }
    }
    auris_io::write_wav(path, &buffer, &auris_io::WavExportSettings::default())
        .expect("a WAV file writes");
    path.to_path_buf()
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A session with one instrument track holding a one-bar clip of two notes.
pub(super) fn session_with_clip() -> (Session, TrackId, ClipId) {
    let mut session = session();
    let track = session.add_default_instrument_track("Lead").unwrap();
    let clip = session
        .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
        .unwrap();
    session
        .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
        .unwrap();
    session
        .add_note(clip, Note::new(64, Ticks::QUARTER, Ticks::QUARTER))
        .unwrap();
    (session, track, clip)
}

/// One bar of 4/4, which is what every harmony test below counts in.
pub(super) const BAR: Ticks = Ticks(3840);

pub(super) fn numeral(text: &str) -> Numeral {
    Numeral::parse(text).expect("a numeral the test wrote itself")
}

/// A session with four bars of the axis progression and a track to put a part on.
pub(super) fn with_a_progression() -> (Session, TrackId) {
    let mut session = session();
    let track = session.add_default_instrument_track("Bass").unwrap();
    session
        .stamp_named_progression("axis", Ticks::ZERO, 4)
        .unwrap();
    session.forget_history();
    (session, track)
}

/// The parts [`song`] writes, as `(track name, preset, instrument)`.
pub(super) const SONG_PARTS: [(&str, auris_core::ClipPreset, &str); 4] = [
    ("lead", auris_core::ClipPreset::Lead, "auris.synth.chiptune"),
    (
        "chords",
        auris_core::ClipPreset::Chords,
        "auris.synth.chiptune",
    ),
    ("bass", auris_core::ClipPreset::Bass, "auris.synth.fm2"),
    (
        "drums",
        auris_core::ClipPreset::Drums,
        auris_synth::DrumKit::ID,
    ),
];

/// Fills `session` with a small song: `bars` of the axis progression, and one generated clip
/// over all of it on each of a lead, a chords, a bass and a drum track, named as
/// [`SONG_PARTS`] names them. The history is forgotten afterwards, so the song is where a test
/// starts rather than something it can undo.
pub(super) fn song(session: &mut Session, bars: usize) -> Vec<(TrackId, ClipId)> {
    session
        .stamp_named_progression("axis", Ticks::ZERO, bars)
        .expect("the axis progression is known");
    let length = BAR * bars as i64;
    let parts = SONG_PARTS
        .iter()
        .enumerate()
        .map(|(index, (name, preset, instrument))| {
            let track = if preset.is_drums() {
                session.add_drum_track(*name, instrument)
            } else {
                session.add_instrument_track(*name, instrument)
            }
            .expect("the built-in instruments are registered");
            let recipe = auris_core::ClipRecipe::new(*preset, index as u64 + 1);
            let clip = session
                .generate_clip(track, Ticks::ZERO, length, recipe)
                .expect("a generated clip");
            (track, clip)
        })
        .collect();
    session.forget_history();
    parts
}

#[path = "test_soundfont.rs"]
mod test_soundfont;
