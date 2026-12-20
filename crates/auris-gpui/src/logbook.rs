//! What the application logged, kept where a window can show it.
//!
//! Almost everything that goes wrong in a DAW goes wrong *quietly*, on purpose: a SoundFont whose
//! file has moved costs one track its sound rather than the session, an unknown plugin is
//! substituted, an engine command dropped under load is dropped. All of it is logged, and until
//! now the log went to a terminal — which the release build does not have, and which nobody
//! launching an application from an icon has ever seen.
//!
//! So the records are kept. [`Logbook`] is a bounded ring the log macros write into and the log
//! panel reads out of; [`install`] puts it in front of `env_logger` rather than instead of it, so
//! a developer running from a terminal still gets everything they had.
//!
//! A ring in memory is gone the moment the process is, which is the moment a crash makes it
//! interesting. So every record also goes to this launch's file in
//! [`auris_session::diagnostics::log_dir`], and a panic writes a crash report beside it with the
//! newest records of the ring in it — **Help → Open Log Folder** is where both are found.
//!
//! # Threads
//!
//! Written from wherever a `log::warn!` happens — which is every thread the application has,
//! except the audio one, where logging is forbidden for the usual reason — and read from the
//! window. A `Mutex` around a `VecDeque` covers both, and the lock is held for exactly one push or
//! one clone.

#[path = "log_ring.rs"]
mod ring;
use auris_session::diagnostics::{CrashContext, LogFile};
#[cfg(test)]
use log::Level;
use log::{Log, Metadata, Record};
pub use ring::*;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;

/// A logger that keeps every record it forwards.
struct Recorder {
    book: Arc<Logbook>,
    file: Option<Arc<LogFile>>,
    inner: env_logger::Logger,
}

impl Log for Recorder {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.inner.enabled(metadata)
    }

    fn log(&self, record: &Record<'_>) {
        // Through the same filter the terminal uses, so the panel and the terminal never disagree
        // about what was logged. `Logger::log` applies the filter itself, and does not tell us
        // whether it did — hence asking first.
        if !self.inner.matches(record) {
            return;
        }
        let message = record.args().to_string();
        if let Some(file) = &self.file {
            file.record(record.level(), record.target(), &message);
        }
        self.book.push(record.level(), record.target(), message);
        self.inner.log(record);
    }

    fn flush(&self) {
        self.inner.flush();
    }
}

/// How many of the newest records a crash report carries.
const CRASH_RECORDS: usize = 200;

/// The name and version this build reports itself under.
pub fn build_line() -> String {
    auris_session::diagnostics::build_line(concat!("Auris Studio ", env!("CARGO_PKG_VERSION")))
}

/// Starts logging, into a terminal, into [`book`] and into this launch's log file, and starts
/// writing a crash report for every panic.
///
/// In front of `env_logger` rather than instead of it: a developer running from a terminal keeps
/// exactly what they had, and the window gains a copy. `RUST_LOG` still decides what is recorded,
/// and warnings are on without it because a warning here is a thing that silently did not happen.
/// The file records exactly what the panel does, so neither knows something the other does not.
///
/// A log folder that cannot be written costs the file and nothing else: the panel still works,
/// and the reason is its first record.
///
/// Call once, from `main`. A second call changes nothing.
pub fn install() {
    let book = Arc::clone(book());
    let (file, failure) =
        match LogFile::create(&auris_session::diagnostics::log_dir(), &build_line()) {
            Ok(file) => (Some(Arc::new(file)), None),
            Err(error) => (None, Some(error)),
        };
    let inner =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).build();
    let level = inner.filter();
    let recorder = Recorder {
        book,
        file: file.clone(),
        inner,
    };
    if log::set_boxed_logger(Box::new(recorder)).is_ok() {
        log::set_max_level(level);
    }
    if let Some(error) = failure {
        log::warn!(
            "could not open a log file in {}: {error}",
            auris_session::diagnostics::log_dir().display()
        );
    }
    auris_session::diagnostics::install_crash_reports(CrashContext {
        build: build_line(),
        recent: Box::new(|| log_lines(&self::book().try_newest(CRASH_RECORDS))),
        log: file,
    });
}

/// Exclusive use of [`book`], for a test that writes to it.
///
/// There is one book per process, which is right for a logger and awkward for a suite: `cargo
/// test` runs a crate's tests on several threads inside that one process, so a `clear` in one
/// lands in the middle of another's assertions. Clearing on the way in and on the way out — which
/// is what the log panel tests used to do — cannot help, because the race is *between* the clear
/// and the assert. One of them failed in the full suite and passed when run alone, for exactly
/// that reason.
///
/// So a test that touches the book takes this first and holds it for its whole body. The book is
/// emptied when the guard is taken and again when it is dropped, so a test neither inherits
/// records nor leaves any behind for whatever reads `problems()` next.
///
/// Poisoning is folded away rather than propagated, as `auris_io` does when it publishes a staged
/// file: one failing test should report its own assertion, not turn every test after it into a
/// panic about a poisoned lock.
#[cfg(test)]
pub(crate) fn exclusive_book() -> ExclusiveBook {
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    book().clear();
    ExclusiveBook { _guard: guard }
}

/// Held for the body of a test that writes to the global book; see [`exclusive_book`].
///
/// The guard is never read — holding it *is* the exclusion — so it is named for the lint rather
/// than exempted from it.
#[cfg(test)]
pub(crate) struct ExclusiveBook {
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for ExclusiveBook {
    fn drop(&mut self) {
        book().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_record_is_what_falls_off_the_end() {
        // A problem being diagnosed is one that just happened, so the end that is kept is the
        // new one — a book that dropped the newest would be a book that goes blind precisely
        // when something is going wrong.
        let book = Logbook::new();
        for index in 0..CAPACITY + 10 {
            book.push(Level::Info, "test", format!("line {index}"));
        }
        let entries = book.entries();
        assert_eq!(entries.len(), CAPACITY);
        assert_eq!(entries[0].message, "line 10");
        assert_eq!(
            entries[CAPACITY - 1].message,
            format!("line {}", CAPACITY + 9)
        );
    }

    #[test]
    fn only_what_went_wrong_is_counted_as_a_problem() {
        // The badge exists to say "something needs looking at". Counting the ordinary chatter
        // would make it a number that is always large and therefore never read.
        let book = Logbook::new();
        book.push(Level::Info, "test", "opened a project".into());
        book.push(Level::Debug, "test", "rebuilt the graph".into());
        book.push(Level::Trace, "test", "a block".into());
        assert_eq!(book.problems(), 0);
        book.push(Level::Warn, "test", "a font moved".into());
        book.push(Level::Error, "test", "the device disappeared".into());
        assert_eq!(book.problems(), 2);
        assert_eq!(book.entries().len(), 5);
    }

    #[test]
    fn an_empty_book_says_so_and_clears_to_one() {
        let book = Logbook::new();
        assert!(book.entries().is_empty());
        book.push(Level::Warn, "test", "something".into());
        assert!(!book.entries().is_empty());
        book.clear();
        assert!(book.entries().is_empty());
        assert_eq!(book.problems(), 0);
    }

    #[test]
    fn a_number_is_never_given_to_a_second_record() {
        // The log panel keys each line's selection on it: a number reused after the ring drops
        // a record, or after a clear, would hand one line's selection to another.
        let book = Logbook::new();
        for index in 0..CAPACITY + 2 {
            book.push(Level::Info, "test", format!("line {index}"));
        }
        let entries = book.entries();
        assert_eq!(entries[0].number, 2);
        assert_eq!(entries[CAPACITY - 1].number, CAPACITY as u64 + 1);
        book.clear();
        book.push(Level::Info, "test", "after".into());
        assert_eq!(book.entries()[0].number, CAPACITY as u64 + 2);
    }

    #[test]
    fn a_record_keeps_what_wrote_it() {
        // The target is half the value of a log line: "no SoundFont file for …" means one thing
        // from the session and another entirely from the importer.
        let book = Logbook::new();
        book.push(Level::Warn, "auris_session::session", "no font".into());
        let entry = &book.entries()[0];
        assert_eq!(entry.target, "auris_session::session");
        assert_eq!(entry.message, "no font");
        assert_eq!(entry.level, Level::Warn);
    }
}
