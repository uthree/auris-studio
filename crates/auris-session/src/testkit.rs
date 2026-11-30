//! User directories of one test's own, for crates that drive a whole session from `cargo test`.
//!
//! The environment variables that move the directories are process-wide and the test harness runs
//! its tests on threads of one process, so they isolate a run from the developer's machine but
//! not its tests from each other: a preference one test saves is what the next window opens with.
//! Nothing here exists in a build without the `testkit` feature.

use std::cell::RefCell;
use std::path::PathBuf;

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
