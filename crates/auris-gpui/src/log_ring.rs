//! Bounded application log shared by the desktop and Android frontends.
use log::Level;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
/// How many records are kept.
///
/// Enough to hold everything a start-up and a few minutes of work produce, and small enough that
/// a run left going overnight cannot grow without bound. What falls off the end is the oldest,
/// because a problem being diagnosed is a problem that just happened.
pub const CAPACITY: usize = 500;

/// One line the application logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// How bad it is.
    pub level: Level,
    /// Which module wrote it.
    pub target: String,
    /// What it said.
    pub message: String,
    /// Where this record falls among everything the process has logged, counting from zero.
    ///
    /// Neither dropping the oldest nor clearing the book reuses a number, so a view keeping state
    /// for one line — a text selection — can key it on this and stay with the same line while
    /// newer ones push it down the panel.
    pub number: u64,
    /// Whole seconds since the application started.
    ///
    /// Relative rather than a clock reading, and coarse: what a log panel is read for is *what
    /// happened just before this*, and a wall-clock timestamp answers a question nobody is
    /// asking while costing a date format in two languages.
    pub seconds: u64,
}

/// The records, newest last.
#[derive(Debug)]
pub struct Logbook {
    entries: Mutex<VecDeque<Entry>>,
    next: AtomicU64,
    start: Instant,
}

impl Default for Logbook {
    fn default() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(CAPACITY)),
            next: AtomicU64::new(0),
            start: Instant::now(),
        }
    }
}

impl Logbook {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a record, dropping the oldest when the book is full.
    pub fn push(&self, level: Level, target: &str, message: String) {
        let mut entries = self.lock();
        // Taken under the lock, so the numbers rise in the order the records are kept.
        let entry = Entry {
            level,
            target: target.to_string(),
            message,
            number: self.next.fetch_add(1, Ordering::Relaxed),
            seconds: self.start.elapsed().as_secs(),
        };
        if entries.len() == CAPACITY {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    /// Every record, oldest first.
    pub fn entries(&self) -> Vec<Entry> {
        self.lock().iter().cloned().collect()
    }

    /// The newest `count` records, oldest first, or nothing if somebody else holds the ring.
    ///
    /// For the panic hook: a panic raised while this thread is pushing a record would wait for
    /// itself forever on [`Self::entries`].
    #[cfg(not(target_os = "android"))]
    pub fn try_newest(&self, count: usize) -> Vec<Entry> {
        let entries = match self.entries.try_lock() {
            Ok(entries) => entries,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Vec::new(),
        };
        let skip = entries.len().saturating_sub(count);
        entries.iter().skip(skip).cloned().collect()
    }

    /// How many of the records are warnings or errors.
    ///
    /// What the status bar shows beside the panel's icon: a count of things that went wrong is
    /// worth a badge, and a count of everything that happened is not.
    #[cfg(not(target_os = "android"))]
    pub fn problems(&self) -> usize {
        self.lock()
            .iter()
            .filter(|entry| entry.level <= Level::Warn)
            .count()
    }

    /// Forgets everything.
    #[cfg(not(target_os = "android"))]
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// Locks the ring, ignoring poisoning.
    ///
    /// A panic elsewhere must not turn every later `log::warn!` into a second panic — least of
    /// all in the machinery whose whole job is to record what went wrong the first time.
    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

/// The one book this process writes to.
///
/// A global rather than a value threaded from `main` into the view, because there is exactly one
/// logger per process and pretending otherwise would mean carrying a handle through every
/// constructor to reach the one place that reads it. `log` itself is a global for the same reason.
static BOOK: OnceLock<Arc<Logbook>> = OnceLock::new();

/// Records as lines of text, one per record, the way a report quotes them.
#[cfg(not(target_os = "android"))]
pub fn log_lines(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "{}s {} {}: {}",
                entry.seconds, entry.level, entry.target, entry.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The records this process has logged.
///
/// Empty in a build that never called the logger installer — a test, or a frontend that logs to a terminal
/// and nowhere else — which is a book with nothing in it rather than an error.
pub fn book() -> &'static Arc<Logbook> {
    BOOK.get_or_init(|| Arc::new(Logbook::new()))
}
