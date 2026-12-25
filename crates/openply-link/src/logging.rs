//! The log files of the desktop app and of the Ply Link host, and what goes into them.
//!
//! Both write to `<data dir>/logs`, each to its own set: `openply.log` and `openply-link.log`, with
//! older lines in `*.1.log` and `*.2.log`. A set never grows past [`MAX_FILE_BYTES`] times
//! [`KEEP`]. Any number of processes may share a set (one host runs per browser, and a second start
//! of the app logs before it hands over), so every line is appended under a file lock.
//!
//! Logging never fails: without a usable folder the lines go to stderr only, and
//! [`Logs::problem`] says why. Nothing is ever written to stdout, which is the host's protocol.
//!
//! The message of an event and the fields in [`TEXT_FIELDS`] are printed after [`redact`]; the text
//! of any other field is left out, so a new log call does not have to remember what is private.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

use crate::redact::{REDACTED, redact};

/// Name of the desktop app's log set.
pub const APP_LOG: &str = "openply";
/// Name of the Ply Link host's log set.
pub const HOST_LOG: &str = "openply-link";
/// The largest one log file gets.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Files kept per set, the current one included.
pub const KEEP: usize = 3;

/// The host's log up to 0.2: it had no size limit and named games.
const OLD_HOST_LOG: &str = "link.log";
/// The longest line written, so one huge error cannot push everything else out.
const MAX_LINE_BYTES: usize = 4096;
/// Warnings and errors kept in memory, for when the files cannot be written.
const KEEP_IN_MEMORY: usize = 50;
/// How often, and how far apart, a line tries for the lock before it is dropped.
const LOCK_TRIES: u32 = 20;
const LOCK_WAIT: Duration = Duration::from_millis(5);

/// Fields whose text is printed. Numbers and booleans always are.
const TEXT_FIELDS: [&str; 17] = [
    "archive",
    "backup",
    "browser",
    "engine",
    "error",
    "file",
    "manifest",
    "path",
    "peer",
    "peer_version",
    "problem",
    "profile",
    "provider",
    "route",
    "status",
    "target",
    "version",
];

/// Fields that identify a game even when they hold a number.
const ID_FIELDS: [&str; 4] = ["game", "game_id", "id", "live_id"];

/// One set of rotating files.
#[derive(Debug)]
struct RotatingFile {
    dir: PathBuf,
    name: &'static str,
    max_bytes: u64,
}

impl RotatingFile {
    /// The current file for 0, then older ones. GitHub accepts `.log` attachments, not `.log.1`.
    fn path(&self, age: usize) -> PathBuf {
        self.dir.join(match age {
            0 => format!("{}.log", self.name),
            _ => format!("{}.{age}.log", self.name),
        })
    }

    /// Append one line, rotating first when it would not fit.
    fn append(&self, line: &str) -> io::Result<()> {
        // Released when it is dropped. A file system without locks still gets its lines.
        let _lock = self.lock()?;
        let current = self.path(0);
        let size = match std::fs::metadata(&current) {
            Ok(found) => found.len(),
            Err(error) if error.kind() == ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        if size > 0 && size + line.len() as u64 > self.max_bytes {
            self.rotate(size)?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)?
            .write_all(line.as_bytes())
    }

    fn lock(&self) -> io::Result<File> {
        let path = self.dir.join(format!("{}.lock", self.name));
        let open = || {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        };
        let file = open().or_else(|_| {
            std::fs::create_dir_all(&self.dir)?;
            open()
        })?;
        for attempt in 0..LOCK_TRIES {
            match file.try_lock() {
                Ok(()) | Err(TryLockError::Error(_)) => return Ok(file),
                Err(TryLockError::WouldBlock) if attempt + 1 < LOCK_TRIES => {
                    std::thread::sleep(LOCK_WAIT);
                }
                Err(TryLockError::WouldBlock) => {}
            }
        }
        Err(io::Error::new(
            ErrorKind::WouldBlock,
            "another process holds the log",
        ))
    }

    fn rotate(&self, size: u64) -> io::Result<()> {
        let current = self.path(0);
        if size <= self.max_bytes {
            for age in (0..KEEP - 1).rev() {
                // Renaming replaces the oldest file.
                let _ = std::fs::rename(self.path(age), self.path(age + 1));
            }
        }
        // Still there when it was too large to keep, or another program blocks the rename. The
        // limit matters more than the old lines.
        match std::fs::metadata(&current) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            _ => OpenOptions::new().write(true).open(&current)?.set_len(0),
        }
    }
}

/// Where the lines of this process go.
#[derive(Debug)]
pub struct Logs {
    file: RotatingFile,
    stderr: bool,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    recent: VecDeque<String>,
    problem: Option<String>,
}

impl Logs {
    fn new(dir: &Path, name: &'static str, stderr: bool) -> Logs {
        Logs {
            file: RotatingFile {
                dir: dir.to_path_buf(),
                name,
                max_bytes: MAX_FILE_BYTES,
            },
            stderr,
            state: Mutex::default(),
        }
    }

    /// The folder the log files are in.
    pub fn dir(&self) -> &Path {
        &self.file.dir
    }

    /// Why the last line did not reach the file, or `None` when it did.
    pub fn problem(&self) -> Option<String> {
        self.state().problem.clone()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `text` is already redacted.
    fn write(&self, level: Level, target: &str, text: &str, to_file: bool) {
        let line = line(level, target, text);
        // Held while writing, so the threads of this process do not compete for the file lock.
        let mut state = self.state();
        if level <= Level::WARN {
            if state.recent.len() == KEEP_IN_MEMORY {
                state.recent.pop_front();
            }
            state.recent.push_back(line.trim_end().to_string());
        }
        if to_file {
            state.problem = self.file.append(&line).err().map(|error| error.to_string());
        }
        drop(state);
        if self.stderr {
            // `eprint!` panics when stderr is closed.
            let _ = io::stderr().lock().write_all(line.as_bytes());
        }
    }

    /// The last `limit` warnings and errors of the app and the host, oldest first. They come from
    /// the files, so they include the run before a crash, and from this process.
    pub fn recent_warnings(&self, limit: usize) -> Vec<String> {
        // Lines start with their time, so sorting puts the two logs in order.
        let mut lines: BTreeSet<String> = self.state().recent.iter().cloned().collect();
        for name in [APP_LOG, HOST_LOG] {
            let set = RotatingFile {
                dir: self.file.dir.clone(),
                name,
                max_bytes: MAX_FILE_BYTES,
            };
            for age in 0..KEEP {
                let Ok(bytes) = std::fs::read(set.path(age)) else {
                    continue;
                };
                lines.extend(
                    String::from_utf8_lossy(&bytes)
                        .lines()
                        .filter(|line| {
                            matches!(line.split_whitespace().nth(1), Some("WARN" | "ERROR"))
                        })
                        .map(str::to_string),
                );
            }
        }
        let skip = lines.len().saturating_sub(limit);
        // Again, because a name may have been registered after its line was written.
        lines.iter().skip(skip).map(|line| redact(line)).collect()
    }
}

/// One line: time, level, target, text. Control characters are escaped, so a message cannot fake
/// another line.
fn line(level: Level, target: &str, text: &str) -> String {
    let mut line = String::new();
    let _ = SystemTime.format_time(&mut Writer::new(&mut line));
    let _ = write!(line, " {level:>5} {target}: ");
    for c in text.chars() {
        if line.len() >= MAX_LINE_BYTES {
            line.push('…');
            break;
        }
        if c.is_control() {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }
    line.push('\n');
    line
}

/// Collects what an event may say.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
    /// Where a record of the `log` crate came from.
    log_target: Option<String>,
}

impl Fields {
    fn text(&mut self, field: &Field, value: &str) {
        match field.name() {
            "message" => self.message = redact(value),
            "log.target" => self.log_target = Some(value.to_string()),
            name if name.starts_with("log.") => {}
            name if TEXT_FIELDS.contains(&name) => {
                let _ = write!(self.rest, " {name}={}", redact(value));
            }
            name => {
                let _ = write!(self.rest, " {name}={REDACTED}");
            }
        }
    }

    fn plain(&mut self, field: &Field, value: &dyn std::fmt::Display) {
        let name = field.name();
        if name.starts_with("log.") {
            return;
        }
        let _ = if ID_FIELDS.contains(&name) {
            write!(self.rest, " {name}={REDACTED}")
        } else {
            write!(self.rest, " {name}={value}")
        };
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.text(field, &format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.text(field, value);
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.plain(field, &value);
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.plain(field, &value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.plain(field, &value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.plain(field, &value);
    }
}

struct LogLayer(Arc<Logs>);

impl<S: Subscriber> Layer<S> for LogLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let level = *event.metadata().level();
        let target = fields
            .log_target
            .as_deref()
            .unwrap_or_else(|| event.metadata().target());
        // Below INFO, libraries print requests and their paths. Those stay out of the files.
        let to_file = level <= Level::INFO || target.starts_with("openply");
        let text = format!("{}{}", fields.message, fields.rest);
        self.0.write(level, target, &text, to_file);
    }
}

static LOGS: OnceLock<Arc<Logs>> = OnceLock::new();

/// The logs of this process, once [`init`] has run.
pub fn logs() -> Option<&'static Logs> {
    LOGS.get().map(Arc::as_ref)
}

/// What [`init`] sets up.
pub struct Options {
    /// [`APP_LOG`] or [`HOST_LOG`].
    pub name: &'static str,
    /// Environment variable that overrides `filter`.
    pub filter_env: &'static str,
    pub filter: &'static str,
    /// Also write every line to stderr.
    pub stderr: bool,
}

/// Start logging to `dir`, and record the panics of every thread from here on. Never fails, and
/// does nothing the second time.
pub fn init(dir: &Path, options: &Options) {
    let logs = Arc::new(Logs::new(dir, options.name, options.stderr));
    if LOGS.set(Arc::clone(&logs)).is_err() {
        return;
    }
    // The patterns compile here rather than inside a panic.
    let _ = redact("");
    let _ = std::fs::remove_file(dir.join(OLD_HOST_LOG));
    let filter = EnvFilter::try_from_env(options.filter_env)
        .unwrap_or_else(|_| EnvFilter::new(options.filter));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(LogLayer(Arc::clone(&logs)))
        .try_init();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Straight to the file: tracing drops an event raised inside another one.
        logs.write(Level::ERROR, "panic", &panic_text(info), true);
        // The standard report quotes the message as it is, so only developers get it.
        if cfg!(debug_assertions) || std::env::var_os("RUST_BACKTRACE").is_some() {
            previous(info);
        }
    }));
}

fn panic_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let message = info.payload_as_str().unwrap_or("a panic without a message");
    let place = info
        .location()
        .map_or(String::new(), |place| format!(" at {place}"));
    let thread = std::thread::current();
    redact(&format!(
        "thread '{}' panicked{place}: {message}",
        thread.name().unwrap_or("unnamed")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small(dir: &Path) -> RotatingFile {
        RotatingFile {
            dir: dir.to_path_buf(),
            name: APP_LOG,
            max_bytes: 100,
        }
    }

    fn total(dir: &Path) -> u64 {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap().len())
            .sum()
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn files_rotate_and_never_pass_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        // The folder is created with the first line.
        let logs = dir.path().join("a").join("logs");
        let file = small(&logs);
        for number in 0..200 {
            file.append(&format!("line {number:03} {}\n", "x".repeat(20)))
                .unwrap();
            assert!(total(&logs) <= 100 * KEEP as u64);
        }
        assert!(read(file.path(0)).ends_with(&format!("line 199 {}\n", "x".repeat(20))));
        // 30 bytes a line, so three lines a file, in order.
        assert!(read(file.path(1)).starts_with("line 195 "));
        assert!(read(file.path(2)).starts_with("line 192 "));
        assert!(!file.path(3).exists());
    }

    #[test]
    fn a_file_that_is_already_too_large_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = small(dir.path());
        std::fs::write(file.path(0), "x".repeat(5000)).unwrap();
        file.append("new\n").unwrap();
        assert_eq!(read(file.path(0)), "new\n");
        assert_eq!(total(dir.path()), 4);
    }

    #[test]
    fn the_limit_holds_when_old_files_cannot_be_moved() {
        let dir = tempfile::tempdir().unwrap();
        let file = small(dir.path());
        // A folder in the way fails the rename on every system.
        std::fs::create_dir_all(file.path(1).join("x")).unwrap();
        for _ in 0..50 {
            file.append(&format!("{}\n", "x".repeat(29))).unwrap();
            assert!(std::fs::metadata(file.path(0)).unwrap().len() <= 100);
        }
    }

    #[test]
    fn writers_with_their_own_handles_share_one_set() {
        let dir = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let file = small(dir.path());
                scope.spawn(move || {
                    for number in 0..50 {
                        // A line may be dropped when the lock stays busy; it is never torn.
                        let _ = file.append(&format!("writer {writer} line {number:02} end\n"));
                    }
                });
            }
        });
        assert!(total(dir.path()) <= 100 * KEEP as u64);
        for age in 0..KEEP {
            for line in read(small(dir.path()).path(age)).lines() {
                assert!(
                    line.starts_with("writer ") && line.ends_with(" end"),
                    "{line}"
                );
            }
        }
    }

    #[test]
    fn a_held_lock_drops_the_line_instead_of_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let file = small(dir.path());
        let held = file.lock().unwrap();
        let error = file.append("late\n").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        drop(held);
        file.append("fine\n").unwrap();
    }

    /// Runs `log` with a logger that writes to `dir`.
    fn logged(dir: &Path, log: impl FnOnce()) -> Arc<Logs> {
        let logs = Arc::new(Logs::new(dir, APP_LOG, false));
        let subscriber = tracing_subscriber::registry().with(LogLayer(Arc::clone(&logs)));
        tracing::subscriber::with_default(subscriber, log);
        logs
    }

    #[test]
    fn only_listed_fields_keep_their_text() {
        let dir = tempfile::tempdir().unwrap();
        logged(dir.path(), || {
            let question = "Why was my rook move bad?";
            tracing::info!(
                question,
                white = %"Magnus",
                fen = "8/8/8/8/8/8/8/K1k5 w - - 0 1",
                game = 123_456_789_u64,
                games = 12,
                paused = true,
                error = "HTTP 401 from https://lichess.org/api/account?token=abc",
                "three facts"
            );
        });
        let text = read(dir.path().join("openply.log"));
        assert!(
            text.ends_with(
                " INFO openply_link::logging::tests: three facts question=[redacted] \
                 white=[redacted] fen=[redacted] game=[redacted] games=12 paused=true \
                 error=HTTP 401 from https://lichess.org/[redacted]\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_message_is_one_line_of_bounded_length() {
        let dir = tempfile::tempdir().unwrap();
        logged(dir.path(), || {
            tracing::info!("first\n2026 ERROR fake: \u{1b}[31m{}", "é".repeat(9000));
        });
        let text = read(dir.path().join("openply.log"));
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains(r"first\n2026"), "{text}");
        assert!(text.len() < MAX_LINE_BYTES + 16, "{}", text.len());
    }

    #[test]
    fn library_details_stay_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        logged(dir.path(), || {
            tracing::debug!(target: "hyper", "GET /pub/player/magnus");
            tracing::warn!(target: "hyper", "connection lost");
            tracing::debug!("ours");
        });
        let text = read(dir.path().join("openply.log"));
        assert!(!text.contains("GET"), "{text}");
        assert!(text.contains("connection lost") && text.contains("ours"));
    }

    #[test]
    fn warnings_of_both_programs_and_earlier_runs_are_found() {
        let dir = tempfile::tempdir().unwrap();
        for (file, line) in [
            ("openply.1.log", "2026-01-01T00:00:00Z ERROR panic: one"),
            ("openply-link.log", "2026-01-02T00:00:00Z  WARN host: two"),
            ("openply.log", "2026-01-03T00:00:00Z  INFO app: not this"),
        ] {
            std::fs::write(dir.path().join(file), format!("{line}\n")).unwrap();
        }
        let logs = logged(dir.path(), || {
            tracing::warn!("three about Vexxaria");
        });
        crate::redact::protect(["Vexxaria"]);
        let all = logs.recent_warnings(10);
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all[0].ends_with("one") && all[1].ends_with("two"));
        assert!(all[2].ends_with("three about [redacted]"), "{all:?}");
        assert_eq!(logs.recent_warnings(1), all[2..]);
    }

    #[test]
    fn an_unusable_folder_is_reported_and_warnings_are_kept_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("logs");
        std::fs::write(&blocked, "a file, not a folder").unwrap();
        let logs = logged(&blocked, || {
            for number in 0..KEEP_IN_MEMORY + 5 {
                tracing::warn!(number, "still running");
            }
        });
        assert!(logs.problem().is_some());
        let warnings = logs.recent_warnings(100);
        assert_eq!(warnings.len(), KEEP_IN_MEMORY);
        assert!(warnings.last().unwrap().ends_with("number=54"));

        // It recovers by itself.
        std::fs::remove_file(&blocked).unwrap();
        logs.write(Level::INFO, "test", "back", true);
        assert_eq!(logs.problem(), None);
        assert!(read(blocked.join("openply.log")).ends_with("back\n"));
    }
}
