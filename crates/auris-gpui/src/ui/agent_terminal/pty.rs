//! PTY process lifecycle and `alacritty_terminal` VTE state for embedded CLI agents.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

/// Terminal grid dimensions implementing [`alacritty_terminal::grid::Dimensions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TermSize {
    /// Columns (cells per row).
    pub(crate) cols: usize,
    /// Visible screen rows.
    pub(crate) rows: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// Foreground/background colors answered when a TUI sends `OSC 10` / `OSC 11` color queries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TerminalPalette {
    /// Default text foreground RGB.
    pub(crate) fg: Rgb,
    /// Default terminal background RGB.
    pub(crate) bg: Rgb,
    /// Cursor RGB.
    pub(crate) cursor: Rgb,
}

impl Default for TerminalPalette {
    fn default() -> Self {
        Self {
            fg: Rgb {
                r: 230,
                g: 233,
                b: 240,
            },
            bg: Rgb {
                r: 24,
                g: 26,
                b: 31,
            },
            cursor: Rgb {
                r: 130,
                g: 170,
                b: 255,
            },
        }
    }
}

/// Bridges `alacritty_terminal` events back to the PTY (for DSR / OSC color replies) and signals
/// the GPUI view whenever screen cells change.
#[derive(Clone)]
pub(crate) struct TerminalEventProxy {
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    palette: Arc<Mutex<TerminalPalette>>,
    generation: Arc<AtomicU64>,
    bell_count: Arc<AtomicU64>,
}

impl TerminalEventProxy {
    fn write_reply(&self, text: &str) {
        if let Ok(mut guard) = self.writer.lock()
            && let Some(writer) = guard.as_mut()
        {
            let _ = writer.write_all(text.as_bytes());
            let _ = writer.flush();
        }
    }
}

impl EventListener for TerminalEventProxy {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.write_reply(&text),
            Event::ColorRequest(index, formatter) => {
                let palette = self.palette.lock().map(|p| *p).unwrap_or_default();
                let rgb = match index {
                    256 => palette.fg,
                    257 => palette.bg,
                    258 => palette.cursor,
                    _ => palette.fg,
                };
                self.write_reply(&formatter(rgb));
            }
            Event::Wakeup | Event::CursorBlinkingChange => {
                self.generation.fetch_add(1, Ordering::Release);
            }
            Event::Bell => {
                self.bell_count.fetch_add(1, Ordering::Release);
            }
            _ => {}
        }
    }
}

/// Optional title and body extracted from a terminal OSC notification sequence.
pub(crate) type TerminalNotification = (Option<String>, String);
type PendingNotification = Arc<Mutex<Option<TerminalNotification>>>;

/// Running PTY + VTE terminal state shared between the reader thread and `TerminalView`.
pub(crate) struct PtySession {
    term: Arc<Mutex<Term<TerminalEventProxy>>>,
    writer: Arc<Mutex<Option<Box<dyn Write + Send>>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    child: Mutex<Option<Box<dyn portable_pty::Child + Send + Sync>>>,
    palette: Arc<Mutex<TerminalPalette>>,
    generation: Arc<AtomicU64>,
    bell_count: Arc<AtomicU64>,
    pending_notification: PendingNotification,
    exited: Arc<AtomicBool>,
    exit_note: Arc<Mutex<Option<String>>>,
}

impl PtySession {
    /// Spawns `program` with `args` inside a real OS pseudo-terminal (`ConPTY` on Windows,
    /// `openpty` on macOS/Linux) rooted in `cwd`.
    pub(crate) fn spawn(
        program: &Path,
        args: &[String],
        cwd: &Path,
        cols: usize,
        rows: usize,
        palette: TerminalPalette,
    ) -> Result<Self, String> {
        Self::spawn_with_env(program, args, cwd, cols, rows, palette, &[])
    }

    /// Spawns `program` in a PTY with additional environment variables applied after scrubbing
    /// parent coding-agent state.
    pub(crate) fn spawn_with_env(
        program: &Path,
        args: &[String],
        cwd: &Path,
        cols: usize,
        rows: usize,
        palette: TerminalPalette,
        extra_env: &[(&str, &str)],
    ) -> Result<Self, String> {
        let cols = cols.max(20);
        let rows = rows.max(6);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows as u16,
                cols: cols as u16,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("Could not open PTY: {error}"))?;

        let mut cmd = CommandBuilder::new(program);
        for arg in args {
            cmd.arg(arg);
        }
        cmd.cwd(cwd);
        scrub_parent_agent_env(&mut cmd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        for &(key, value) in extra_env {
            cmd.env(key, value);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|error| format!("Could not start {}: {error}", program.display()))?;
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("Could not clone PTY reader: {error}"))?;
        let raw_writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("Could not open PTY writer: {error}"))?;

        let writer: Arc<Mutex<Option<Box<dyn Write + Send>>>> =
            Arc::new(Mutex::new(Some(raw_writer)));
        let palette_cell = Arc::new(Mutex::new(palette));
        let generation = Arc::new(AtomicU64::new(1));
        let bell_count = Arc::new(AtomicU64::new(0));
        let pending_notification = Arc::new(Mutex::new(None));
        let exited = Arc::new(AtomicBool::new(false));
        let exit_note = Arc::new(Mutex::new(None));

        let proxy = TerminalEventProxy {
            writer: Arc::clone(&writer),
            palette: Arc::clone(&palette_cell),
            generation: Arc::clone(&generation),
            bell_count: Arc::clone(&bell_count),
        };
        let config = TermConfig {
            scrolling_history: 5_000,
            ..TermConfig::default()
        };
        let term = Arc::new(Mutex::new(Term::new(
            config,
            &TermSize { cols, rows },
            proxy,
        )));

        let reader_term = Arc::clone(&term);
        let reader_gen = Arc::clone(&generation);
        let reader_notify = Arc::clone(&pending_notification);
        let reader_exited = Arc::clone(&exited);
        let reader_note = Arc::clone(&exit_note);

        std::thread::Builder::new()
            .name("auris-agent-pty".into())
            .spawn(move || {
                run_reader_loop(
                    reader,
                    reader_term,
                    reader_gen,
                    reader_notify,
                    reader_exited,
                    reader_note,
                );
            })
            .map_err(|error| format!("Could not spawn PTY reader thread: {error}"))?;

        Ok(Self {
            term,
            writer,
            master: Mutex::new(Some(pair.master)),
            child: Mutex::new(Some(child)),
            palette: palette_cell,
            generation,
            bell_count,
            pending_notification,
            exited,
            exit_note,
        })
    }

    /// Creates an in-memory VTE session with no child process, for deterministic UI/IME tests.
    #[cfg(test)]
    pub(crate) fn headless_for_test(cols: usize, rows: usize, sink: Arc<Mutex<Vec<u8>>>) -> Self {
        struct VecSink(Arc<Mutex<Vec<u8>>>);
        impl Write for VecSink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                if let Ok(mut out) = self.0.lock() {
                    out.extend_from_slice(buf);
                }
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let writer: Arc<Mutex<Option<Box<dyn Write + Send>>>> =
            Arc::new(Mutex::new(Some(Box::new(VecSink(sink)))));
        let palette_cell = Arc::new(Mutex::new(TerminalPalette::default()));
        let generation = Arc::new(AtomicU64::new(1));
        let bell_count = Arc::new(AtomicU64::new(0));
        let pending_notification = Arc::new(Mutex::new(None));
        let proxy = TerminalEventProxy {
            writer: Arc::clone(&writer),
            palette: Arc::clone(&palette_cell),
            generation: Arc::clone(&generation),
            bell_count: Arc::clone(&bell_count),
        };
        let term = Arc::new(Mutex::new(Term::new(
            TermConfig::default(),
            &TermSize { cols, rows },
            proxy,
        )));
        Self {
            term,
            writer,
            master: Mutex::new(None),
            child: Mutex::new(None),
            palette: palette_cell,
            generation,
            bell_count,
            pending_notification,
            exited: Arc::new(AtomicBool::new(false)),
            exit_note: Arc::new(Mutex::new(None)),
        }
    }

    /// Feeds raw ANSI bytes directly into the VTE state (used by unit tests).
    #[cfg(test)]
    pub(crate) fn feed_bytes(&self, bytes: &[u8]) {
        let mut scanner = OscNotificationScanner::default();
        if let Some(notification) = scanner.feed(bytes)
            && let Ok(mut slot) = self.pending_notification.lock()
        {
            *slot = Some(notification);
        }
        let mut parser: Processor = Processor::new();
        if let Ok(mut term) = self.term.lock() {
            parser.advance(&mut *term, bytes);
        }
        self.generation.fetch_add(1, Ordering::Release);
    }

    /// Writes input bytes to the child PTY.
    pub(crate) fn write_bytes(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.writer.lock()
            && let Some(writer) = guard.as_mut()
        {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    /// Updates the theme palette used to answer `OSC 10` / `OSC 11` queries.
    pub(crate) fn set_palette(&self, palette: TerminalPalette) {
        if let Ok(mut guard) = self.palette.lock() {
            *guard = palette;
        }
    }

    /// Resizes both the OS PTY and the `alacritty_terminal` grid.
    pub(crate) fn resize(&self, cols: usize, rows: usize) {
        let cols = cols.max(20);
        let rows = rows.max(4);
        if let Ok(mut term) = self.term.lock() {
            if term.columns() == cols && term.screen_lines() == rows {
                return;
            }
            term.resize(TermSize { cols, rows });
        }
        if let Ok(guard) = self.master.lock()
            && let Some(master) = guard.as_ref()
        {
            let _ = master.resize(PtySize {
                rows: rows as u16,
                cols: cols as u16,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        self.generation.fetch_add(1, Ordering::Release);
    }

    /// Monotonic counter incremented whenever PTY output or title changes.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Takes the latest OSC desktop notification emitted by the terminal program, if any.
    pub(crate) fn take_notification(&self) -> Option<TerminalNotification> {
        self.pending_notification
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    /// Returns whether the terminal emitted at least one BEL (`\x07`) since the last check.
    pub(crate) fn take_bell(&self) -> bool {
        self.bell_count.swap(0, Ordering::AcqRel) > 0
    }

    /// Returns whether the child process has exited.
    ///
    /// On Windows ConPTY, the PTY output pipe can stay open past process exit while the master
    /// handle or a grandchild process remains alive, so this also polls `Child::try_wait`.
    pub(crate) fn is_exited(&self) -> bool {
        if self.exited.load(Ordering::Acquire) {
            return true;
        }
        if let Ok(mut guard) = self.child.lock()
            && let Some(child) = guard.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            self.exited.store(true, Ordering::Release);
            if let Ok(mut note) = self.exit_note.lock()
                && note.is_none()
            {
                *note = Some(if status.success() {
                    "Session ended".into()
                } else {
                    format!("Session exited ({status})")
                });
            }
            self.generation.fetch_add(1, Ordering::Release);
            return true;
        }
        false
    }

    /// Optional status message recorded when the child process ended.
    pub(crate) fn exit_note(&self) -> Option<String> {
        let _ = self.is_exited();
        self.exit_note.lock().ok().and_then(|g| g.clone())
    }

    /// Executes `f` with read access to the underlying `Term`.
    pub(crate) fn with_term<R>(&self, f: impl FnOnce(&Term<TerminalEventProxy>) -> R) -> Option<R> {
        let guard = self.term.lock().ok()?;
        Some(f(&guard))
    }

    /// Executes `f` with mutable access to the underlying `Term`.
    pub(crate) fn with_term_mut<R>(
        &self,
        f: impl FnOnce(&mut Term<TerminalEventProxy>) -> R,
    ) -> Option<R> {
        let mut guard = self.term.lock().ok()?;
        Some(f(&mut guard))
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.writer.lock() {
            let _ = guard.take();
        }
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.try_wait();
        }
        if let Ok(mut guard) = self.master.lock() {
            let _ = guard.take();
        }
    }
}

fn scrub_parent_agent_env(cmd: &mut CommandBuilder) {
    cmd.env_remove("ELECTRON_RUN_AS_NODE");
    cmd.env_remove("CLAUDECODE");
    cmd.env_remove("CLAUDE_CODE_SSE_PORT");
    cmd.env_remove("CLAUDE_AGENT_SDK_VERSION");
    cmd.env_remove("AGY_CLI_INTERACTIVE_HEADLESS");
    cmd.env_remove("AGY_CLI_NONINTERACTIVE_HEADLESS");
    for (key, value) in std::env::vars() {
        let upper = key.to_ascii_uppercase();
        let should_remove = upper.starts_with("ANTIGRAVITY_")
            || upper.starts_with("AGY_ACP_")
            || upper.starts_with("AGY_CLI_FORCE_")
            || upper.starts_with("CLAUDE_AGENT_SDK_")
            || (upper.starts_with("CODEX_") && upper != "CODEX_HOME")
            || upper.starts_with("T3_ACP_")
            || upper.starts_with("T3CODE_")
            || (upper == "GEMINI_HOME"
                && (value.contains(".t3") || value.contains("antigravity-acp")));
        if should_remove {
            cmd.env_remove(key);
        }
    }
    cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
}

/// Lightweight scanner for OSC desktop notification sequences (`OSC 9`, `OSC 777;notify`,
/// `OSC 99`) emitted by CLI coding agents when they finish a turn or need attention.
#[derive(Default)]
struct OscNotificationScanner {
    state: OscScanState,
    buf: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
enum OscScanState {
    #[default]
    Normal,
    Esc,
    Osc,
    OscEsc,
}

impl OscNotificationScanner {
    const MAX_OSC_LEN: usize = 1024;

    fn feed(&mut self, bytes: &[u8]) -> Option<TerminalNotification> {
        let mut latest = None;
        for &byte in bytes {
            match self.state {
                OscScanState::Normal => {
                    if byte == 0x1b {
                        self.state = OscScanState::Esc;
                    }
                }
                OscScanState::Esc => {
                    if byte == b']' {
                        self.buf.clear();
                        self.state = OscScanState::Osc;
                    } else if byte != 0x1b {
                        self.state = OscScanState::Normal;
                    }
                }
                OscScanState::Osc => match byte {
                    0x07 => {
                        if let Some(parsed) = parse_osc_notification(&self.buf) {
                            latest = Some(parsed);
                        }
                        self.buf.clear();
                        self.state = OscScanState::Normal;
                    }
                    0x1b => self.state = OscScanState::OscEsc,
                    _ => {
                        if self.buf.len() < Self::MAX_OSC_LEN {
                            self.buf.push(byte);
                        }
                    }
                },
                OscScanState::OscEsc => {
                    if byte == b'\\' {
                        if let Some(parsed) = parse_osc_notification(&self.buf) {
                            latest = Some(parsed);
                        }
                        self.buf.clear();
                        self.state = OscScanState::Normal;
                    } else if byte == b']' {
                        self.buf.clear();
                        self.state = OscScanState::Osc;
                    } else {
                        self.buf.clear();
                        self.state = OscScanState::Normal;
                    }
                }
            }
        }
        latest
    }
}

fn parse_osc_notification(payload: &[u8]) -> Option<TerminalNotification> {
    let text = std::str::from_utf8(payload).ok()?;
    if let Some(rest) = text.strip_prefix("9;") {
        // Ignore ConEmu / Windows Terminal progress sequences (`OSC 9;4;...`).
        if rest.starts_with("4;") {
            return None;
        }
        let body = rest.trim();
        return (!body.is_empty()).then(|| (None, body.to_owned()));
    }
    if let Some(rest) = text.strip_prefix("777;notify;") {
        let (title, body) = rest.split_once(';')?;
        let title = title.trim();
        let body = body.trim();
        if title.is_empty() && body.is_empty() {
            return None;
        }
        return Some((
            (!title.is_empty()).then(|| title.to_owned()),
            body.to_owned(),
        ));
    }
    if let Some(rest) = text.strip_prefix("99;") {
        let (_, body) = rest.split_once(';')?;
        let body = body.trim();
        return (!body.is_empty()).then(|| (None, body.to_owned()));
    }
    None
}

fn run_reader_loop(
    mut reader: Box<dyn Read + Send>,
    term: Arc<Mutex<Term<TerminalEventProxy>>>,
    generation: Arc<AtomicU64>,
    pending_notification: PendingNotification,
    exited: Arc<AtomicBool>,
    exit_note: Arc<Mutex<Option<String>>>,
) {
    let mut parser: Processor = Processor::new();
    let mut scanner = OscNotificationScanner::default();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                exited.store(true, Ordering::Release);
                if let Ok(mut note) = exit_note.lock() {
                    *note = Some("Session ended".into());
                }
                generation.fetch_add(1, Ordering::Release);
                break;
            }
            Ok(n) => {
                if let Some(notification) = scanner.feed(&buf[..n])
                    && let Ok(mut slot) = pending_notification.lock()
                {
                    *slot = Some(notification);
                }
                if let Ok(mut guard) = term.lock() {
                    parser.advance(&mut *guard, &buf[..n]);
                }
                generation.fetch_add(1, Ordering::Release);
            }
            Err(error) => {
                exited.store(true, Ordering::Release);
                if let Ok(mut note) = exit_note.lock() {
                    *note = Some(format!("Session closed ({error})"));
                }
                generation.fetch_add(1, Ordering::Release);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc_scanner_parses_notifications_and_ignores_progress_sequences() {
        let mut scanner = OscNotificationScanner::default();
        assert_eq!(scanner.feed(b"\x1b]9;4;1;50\x07"), None);
        assert_eq!(
            scanner.feed(b"\x1b]9;Build finished\x07"),
            Some((None, "Build finished".to_owned()))
        );
        assert_eq!(
            scanner.feed(b"\x1b]777;notify;Claude;Ready for review\x1b\\"),
            Some((Some("Claude".to_owned()), "Ready for review".to_owned()))
        );
        assert_eq!(
            scanner.feed(b"\x1b]99;i=1;Turn done\x1b\\"),
            Some((None, "Turn done".to_owned()))
        );
    }

    #[test]
    fn headless_pty_tracks_bell_and_osc_notifications() {
        let sink = Arc::new(Mutex::new(Vec::new()));
        let pty = PtySession::headless_for_test(80, 24, sink);
        assert!(!pty.take_bell());
        assert_eq!(pty.take_notification(), None);

        pty.feed_bytes(b"hello\x07");
        assert!(pty.take_bell());
        assert!(!pty.take_bell());

        pty.feed_bytes(b"\x1b]9;Agent done\x07");
        assert_eq!(
            pty.take_notification(),
            Some((None, "Agent done".to_owned()))
        );
        assert_eq!(pty.take_notification(), None);
    }
}
