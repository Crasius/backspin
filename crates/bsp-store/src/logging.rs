//! The log files of both programs, in the logs folder of [`AppPaths`] (rule `desktop`):
//! [`RECORDER_LOG`] for the recorder and [`APP_LOG`] for the app, as `tracing-subscriber` fmt
//! lines without colour, stamped from the injected clock in UTC. Nothing goes to stdout: the
//! release builds are GUI programs without a console. Each program installs its subscriber once
//! at start with [`init`], after its single-instance marker, so a second start that steps aside
//! never writes into the file of the first.
//!
//! Every thread logs through [`LogSender`], which only copies the line into a bounded queue of
//! [`LOG_QUEUE`] lines and never waits: a full queue drops the line and counts it, and the
//! writer notes the count in the file. So a pipeline thread that logs a rare event never waits
//! on the disk (PL-01), and neither does the app's UI thread. One writer thread (`bsp-log`) writes
//! each line unbuffered, so a crash loses nothing that was queued and written, and rotates the
//! file at [`MAX_LOG_BYTES`], keeping [`KEPT_LOGS`] old files (`recorder.log.1` is the newest).
//! Both limits are our own.
//!
//! What to log: states, commands, failures, saved clips. Never a path outside the app's folders
//! and the clips folder (so not the executable's path), never a window title, never the GSI
//! token.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use bsp_model::time::Clock;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;

use crate::AppPaths;

/// The recorder's log file.
pub const RECORDER_LOG: &str = "recorder.log";
/// The app's log file; `scripts/start-background.ps1` reads it.
pub const APP_LOG: &str = "backspin.log";
/// The add-on host's log file.
pub const HOST_LOG: &str = "host.log";
/// The size at which a log rotates.
pub const MAX_LOG_BYTES: u64 = 5 << 20;
/// Old files kept next to the current one.
pub const KEPT_LOGS: u32 = 3;
/// Lines queued for the writer thread before new ones are dropped.
pub const LOG_QUEUE: usize = 256;
const LOG_STACK_BYTES: usize = 128 * 1024;

/// One log file with its rotated predecessors.
pub struct LogFiles {
    path: PathBuf,
    max_bytes: u64,
    kept: u32,
    file: Option<File>,
    size: u64,
}

impl LogFiles {
    /// Opens `dir/name` for appending; rotation starts from its current size.
    pub fn open(dir: &Path, name: &str, max_bytes: u64, kept: u32) -> io::Result<Self> {
        let path = dir.join(name);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { path, max_bytes, kept, file: Some(file), size })
    }

    /// Appends `line`; rotates first when it would push the file past its limit.
    pub fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if self.size > 0 && self.size.saturating_add(len) > self.max_bytes {
            // A failed rotation (a viewer holds an old file) keeps writing to the current file
            // and tries again after another full file's worth of lines.
            if self.rotate().is_err() {
                self.size = 0;
            }
        }
        if self.file.is_none() {
            self.file = Some(OpenOptions::new().create(true).append(true).open(&self.path)?);
        }
        if let Some(file) = &mut self.file {
            file.write_all(line)?;
        }
        self.size = self.size.saturating_add(len);
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        remove_if_present(&self.numbered(self.kept))?;
        for n in (1..self.kept).rev() {
            rename_if_present(&self.numbered(n), &self.numbered(n + 1))?;
        }
        if self.kept > 0 {
            rename_if_present(&self.path, &self.numbered(1))?;
        } else {
            remove_if_present(&self.path)?;
        }
        self.file = Some(File::create(&self.path)?);
        self.size = 0;
        Ok(())
    }

    fn numbered(&self, n: u32) -> PathBuf {
        let mut name = self.path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{n}"));
        self.path.with_file_name(name)
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn rename_if_present(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `None` stops the writer thread.
type LogLine = Option<Vec<u8>>;

/// The `MakeWriter` of the subscriber: queues each formatted line without waiting.
#[derive(Clone)]
pub struct LogSender {
    lines: SyncSender<LogLine>,
    dropped: Arc<AtomicU64>,
}

impl Write for LogSender {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.lines.try_send(Some(buf.to_vec())).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogSender {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Stops and joins the writer thread on drop, after it wrote every queued line.
pub struct LogGuard {
    lines: SyncSender<LogLine>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        // Waits for room: the writer is draining, and the stop marker must arrive.
        if self.lines.send(None).is_ok()
            && let Some(thread) = self.thread.take()
        {
            // A panicked writer has nobody left to report to.
            let _panicked = thread.join();
        }
    }
}

/// Starts the writer thread on `files` and returns the sender for a subscriber.
pub fn start_writer(files: LogFiles) -> io::Result<(LogSender, LogGuard)> {
    let (lines, queued) = sync_channel(LOG_QUEUE);
    let dropped = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&dropped);
    let thread = thread::Builder::new()
        .name("bsp-log".to_owned())
        .stack_size(LOG_STACK_BYTES)
        .spawn(move || write_lines(files, &queued, &counted))?;
    Ok((LogSender { lines: lines.clone(), dropped }, LogGuard { lines, thread: Some(thread) }))
}

fn write_lines(mut files: LogFiles, queued: &Receiver<LogLine>, dropped: &AtomicU64) {
    let mut reported = 0;
    while let Ok(Some(line)) = queued.recv() {
        let lost = dropped.load(Ordering::Relaxed);
        if lost > reported {
            let note =
                format!("({} log lines were dropped: the log queue was full)\n", lost - reported);
            // A failed write has nowhere to go but this file.
            let _unreported = files.write_line(note.as_bytes());
            reported = lost;
        }
        let _unreported = files.write_line(&line);
    }
}

/// Installs the global subscriber writing to `name` ([`RECORDER_LOG`] or [`APP_LOG`]) in the
/// logs folder of `paths`. The guard writes what is queued and stops the writer on drop.
pub fn init(paths: &AppPaths, name: &str, clock: Arc<dyn Clock>) -> io::Result<LogGuard> {
    let files = LogFiles::open(&paths.logs_dir()?, name, MAX_LOG_BYTES, KEPT_LOGS)?;
    let (sender, guard) = start_writer(files)?;
    tracing_subscriber::fmt()
        .with_writer(sender)
        .with_ansi(false)
        .with_timer(ClockTime(clock))
        .with_thread_names(true)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init()
        .map_err(io::Error::other)?;
    Ok(guard)
}

/// Log timestamps from the injected clock (RS-ENG-01), UTC.
struct ClockTime(Arc<dyn Clock>);

impl FormatTime for ClockTime {
    fn format_time(&self, w: &mut Writer<'_>) -> fmt::Result {
        let c = self.0.wall_now().to_civil();
        write!(
            w,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_log_rotates_by_size_and_keeps_three_old_files() {
        let dir = Scratch::new("log-rotation");
        let mut files = LogFiles::open(dir.path(), RECORDER_LOG, 100, 3).unwrap();
        for n in 0..40 {
            files.write_line(format!("line {n:02} padded to thirty b\n").as_bytes()).unwrap();
        }
        drop(files);
        let read = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
        let current = read(RECORDER_LOG);
        assert!(current.ends_with("line 39 padded to thirty b\n"), "{current}");
        for name in [RECORDER_LOG, "recorder.log.1", "recorder.log.2", "recorder.log.3"] {
            assert!(read(name).len() <= 100, "{name} exceeds its limit");
        }
        assert!(
            read("recorder.log.1").ends_with("line 38 padded to thirty b\n"),
            "newest old file first"
        );
        assert!(!dir.path().join("recorder.log.4").exists());
    }

    #[test]
    fn the_writer_thread_writes_every_queued_line_before_it_stops() {
        let dir = Scratch::new("log-writer");
        let files = LogFiles::open(dir.path(), APP_LOG, MAX_LOG_BYTES, KEPT_LOGS).unwrap();
        let (mut sender, guard) = start_writer(files).unwrap();
        for n in 0..10 {
            sender.write_all(format!("line {n}\n").as_bytes()).unwrap();
        }
        drop(guard);
        let written = fs::read_to_string(dir.path().join(APP_LOG)).unwrap();
        assert_eq!(written.lines().count(), 10);
        assert!(written.ends_with("line 9\n"));
    }
}
