//! What crates that drive a whole session from `cargo test` need besides the session.
//!
//! User directories of one test's own, first. The environment variables that move the directories
//! are process-wide and the test harness runs its tests on threads of one process, so they isolate
//! a run from the developer's machine but not its tests from each other: a preference one test
//! saves is what the next window opens with.
//!
//! And [`watched_effect`], because a headless session has no audio thread and so nothing in it
//! ever publishes: a frontend's test of the picture it draws would otherwise have only frames it
//! had made up itself.
//!
//! Nothing here exists in a build without the `testkit` feature.

use std::cell::RefCell;
use std::path::PathBuf;

use auris_core::AudioBuffer;
use auris_core::plugin::{PrepareContext, ProcessContext};
use auris_core::resonance::ResonanceFrame;

/// The blocks [`watched_effect`] hands an effect, in frames.
const BLOCK: usize = 512;

/// Runs the built-in effect `id` over `audio` with somebody watching, the way a graph does, and
/// answers with the last frame it published.
///
/// `params` are set by key before the first block, and `bpm` is the song's tempo. `None` when
/// there is no such effect, when it has nothing to show, or when `audio` was too short for it to
/// have shown any.
///
/// # Panics
///
/// When the effect has no parameter of one of the names in `params`.
pub fn watched_effect(
    id: &str,
    params: &[(&str, f32)],
    audio: &AudioBuffer,
    bpm: f64,
) -> Option<ResonanceFrame> {
    let mut effect = crate::plugin_catalogue().create_effect(id).ok()?;
    for (key, value) in params {
        assert!(effect.set_param_by_key(key, *value), "{id} has no {key}");
    }
    let (rate, channels) = (audio.sample_rate(), audio.channel_count());
    effect.prepare(&PrepareContext::new(rate, BLOCK, channels));
    let monitor = effect.resonance_monitor()?;
    monitor.watch(true);
    let mut start = 0;
    while start < audio.frame_count() {
        let frames = BLOCK.min(audio.frame_count() - start);
        let planes = (0..channels)
            .map(|channel| audio.channel(channel)[start..start + frames].to_vec())
            .collect();
        let mut block = AudioBuffer::from_planar(planes, rate).ok()?;
        let ctx = ProcessContext::realtime(rate, frames, start as u64, bpm, true);
        effect.process(&mut block, &ctx);
        start += frames;
    }
    monitor.read()
}

/// Where a thread keeps the files that would otherwise be shared by the whole process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserDirectories {
    /// What [`config_dir`](crate::config_dir) answers.
    pub config: PathBuf,
    /// What [`recovery_dir`](crate::recovery_dir) answers.
    pub recovery: PathBuf,
}

thread_local! {
    static DIRECTORIES: RefCell<Option<UserDirectories>> = const { RefCell::new(None) };
}

/// Moves the user directories of the calling thread, ahead of every environment variable.
///
/// `None` gives the thread back the process-wide answer, which is also what any thread it spawns
/// gets: a worker that must see the same directories has to be told where they are.
pub fn set_thread_directories(directories: Option<UserDirectories>) {
    DIRECTORIES.with_borrow_mut(|current| *current = directories);
}

/// The calling thread's own directories, if it has any. Safe to ask while the thread is exiting.
pub(crate) fn thread_directories() -> Option<UserDirectories> {
    DIRECTORIES
        .try_with(|current| current.borrow().clone())
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::resonance::ResonanceKind;

    #[test]
    fn a_watched_effect_answers_with_what_it_heard() {
        let audio = AudioBuffer::from_planar(vec![vec![0.5; 9_600]; 2], 48_000.0).unwrap();
        let gate = [("threshold_db", -20.0)];
        let frame = watched_effect("auris.fx.gate", &gate, &audio, 120.0).unwrap();
        assert_eq!(frame.kind, ResonanceKind::Dynamics);
        assert_eq!(frame.input, 0.5);
        // The third reading of a gate is its threshold.
        assert_eq!(frame.values[2], -20.0);
        assert!(watched_effect("auris.fx.eq", &[], &audio, 120.0).is_none());
        assert!(watched_effect("auris.fx.nothing", &[], &audio, 120.0).is_none());
    }

    #[test]
    fn only_the_thread_that_asked_is_moved() {
        // A thread of its own, so that no other test in this binary can be moved with it.
        std::thread::spawn(|| {
            let shared = (crate::config_dir(), crate::recovery_dir());
            let own = UserDirectories {
                config: PathBuf::from("own-config"),
                recovery: PathBuf::from("own-recovery"),
            };
            set_thread_directories(Some(own.clone()));
            assert_eq!(crate::config_dir(), own.config);
            assert_eq!(crate::recovery_dir(), own.recovery);
            let elsewhere =
                std::thread::spawn(|| (crate::config_dir(), crate::recovery_dir())).join();
            assert_eq!(elsewhere.unwrap(), shared);
            set_thread_directories(None);
            assert_eq!((crate::config_dir(), crate::recovery_dir()), shared);
        })
        .join()
        .unwrap();
    }
}
