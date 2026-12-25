//! A game's text log (`bsp_model::game::GameSource::LogFile`; `bsp_integration::log`): one tail
//! thread per running game that has the source, which reads the game's log as the game writes it
//! and hands the facts its game's tracker states to the engine. It is no pipeline thread
//! (PL-01): it waits on its own timer, and nothing on the frame path waits for it.
//!
//! - **The file** ([`log_path`]) lies below the root the game names (`bsp_integration::LogRoot`):
//!   the user's `AppData\Local`, read from the `LOCALAPPDATA` variable Windows sets for every
//!   process of the user. A file that does not exist yet is waited for, quietly: the game makes
//!   it at its start.
//! - **The tail** (module `tail`): every [`LOOK_EVERY`] (our own budget, 4 Hz) the thread opens
//!   the file shared, reads what was appended, closes it, and feeds each whole line to the game's
//!   tracker. It looks on a timer rather than on Windows' folder change notice (the stats files'
//!   wake, `crate::platform`, module `changes`), because no event tells of an append to a file its
//!   writer keeps open: Windows detects a change of size or last write only once the cache is
//!   flushed to the disk (Microsoft's reference of `FindFirstChangeNotificationW`), and a game
//!   holds its log open for the whole session. The timer is the bound of the wait on the wake
//!   channel, so a test runs the thread without one and asks for each look (`start_stepped`).
//!   A look that leaves more to read is followed by the next one at once.
//! - **The session's start.** The thread starts with the game's session and reads the file from
//!   its start, so a match already running when the recorder started is known with its mode and
//!   rounds. What the file held before the thread started is the baseline: a match the player
//!   left before then states only that the player left it (its facts are dropped up to that
//!   line), and no report query of it is handed over: the replay buffer holds nothing of it.
//! - **A new file** (the game started again while the session ran on) gets a new tracker and is
//!   read from its start as live lines.
//! - **Updates** ([`LogUpdate`]) go to the sink: the file reads, the facts of each look in one
//!   batch, each report query, and a failure once per new reason. Lines never leave the thread
//!   (`bsp_integration::log`, No line leaves the tracker).
//! - **Stop.** [`LogTailThread::join`] ends the wait at once; a look in progress is one read of
//!   at most `tail::MAX_READ`.
//! - **Counters** of looks, bytes, lines, facts, new files and failures are in [`LogCounts`], for
//!   the log.

mod tail;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_integration::{LogDef, LogFact, LogQuery, LogRoot};
use bsp_model::game::GameId;

use self::tail::{Seen, Tail};

/// The wait between two looks at the file (module doc, The tail; our own budget).
pub const LOOK_EVERY: Duration = Duration::from_millis(250);

/// What a tail thread tells the engine (module doc, Updates).
#[derive(Debug)]
pub enum LogUpdate {
    /// The file was found and read.
    Reading(GameId),
    /// What the lines of one look stated, in the file's order.
    Facts(GameId, Vec<LogFact>),
    /// The game's description of a match that just ended, for its report.
    Report(GameId, LogQuery),
    /// The file could not be read, and why.
    Failed(GameId, String),
}

impl LogUpdate {
    pub fn game(&self) -> &GameId {
        match self {
            Self::Reading(game)
            | Self::Facts(game, _)
            | Self::Report(game, _)
            | Self::Failed(game, _) => game,
        }
    }
}

/// The path of the log file `def` names (module doc, The file).
pub fn log_path(def: &LogDef) -> Result<PathBuf, String> {
    let root = match def.root {
        LogRoot::LocalAppData => std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
            .ok_or("the user's AppData\\Local folder is not known")?,
    };
    Ok(def.folder.iter().fold(root, |path, folder| path.join(folder)).join(def.file))
}

/// Counters of one tail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogCounts {
    pub looks: u64,
    pub bytes: u64,
    pub lines: u64,
    pub facts: u64,
    /// New files after the first (module doc, A new file).
    pub files: u64,
    pub failures: u64,
}

/// A running tail thread (module doc).
pub struct LogTailThread {
    game: GameId,
    /// Wakes the thread for a look; dropped to stop it (module doc, Stop).
    wake: Option<Sender<()>>,
    thread: Option<JoinHandle<LogCounts>>,
}

impl LogTailThread {
    /// Reads `game`'s log at `path` with the game's `def` and hands every update to `sink`.
    pub fn start(
        game: GameId,
        def: &'static LogDef,
        path: PathBuf,
        sink: impl FnMut(LogUpdate) + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn(game, def, path, sink, Some(LOOK_EVERY))
    }

    /// [`LogTailThread::start`] without the timer: after its first look the thread looks only
    /// when [`LogTailThread::look`] asks for it.
    #[cfg(test)]
    fn start_stepped(
        game: GameId,
        def: &'static LogDef,
        path: PathBuf,
        sink: impl FnMut(LogUpdate) + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn(game, def, path, sink, None)
    }

    /// Starts the thread; it looks every `look_every`, or on a wake alone without one.
    fn spawn(
        game: GameId,
        def: &'static LogDef,
        path: PathBuf,
        sink: impl FnMut(LogUpdate) + Send + 'static,
        look_every: Option<Duration>,
    ) -> io::Result<Self> {
        let (wake, wakes) = mpsc::channel();
        let follow = Follow { game: game.clone(), def, tail: Tail::new(path), sink, look_every };
        let thread = thread::Builder::new()
            .name(format!("log {}", game.as_str()))
            .spawn(move || follow.run(&wakes))?;
        Ok(Self { game, wake: Some(wake), thread: Some(thread) })
    }

    /// Asks for one look at the file.
    #[cfg(test)]
    fn look(&self) {
        self.wake.as_ref().expect("the thread runs until its join").send(()).unwrap();
    }

    /// The game whose log it reads.
    pub fn game(&self) -> &GameId {
        &self.game
    }

    /// Stops the thread, waits until it ended and returns its counters (module doc, Stop).
    pub fn join(mut self) -> LogCounts {
        self.wake.take();
        // An error is a panic of the sink on the tail thread, already reported there.
        self.thread.take().map_or_else(LogCounts::default, |t| t.join().unwrap_or_default())
    }
}

impl Drop for LogTailThread {
    /// Stops the thread without waiting for it.
    fn drop(&mut self) {
        self.wake.take();
    }
}

/// The tail thread's state (module doc).
struct Follow<S> {
    game: GameId,
    def: &'static LogDef,
    tail: Tail,
    sink: S,
    /// The longest wait for a wake between two looks; without one only a wake or the stop ends it.
    look_every: Option<Duration>,
}

impl<S: FnMut(LogUpdate)> Follow<S> {
    fn run(mut self, wakes: &Receiver<()>) -> LogCounts {
        let mut counts = LogCounts::default();
        let mut tracker = self.def.tracker.tracker();
        let (mut baseline, mut reading, mut failure) = (true, false, None::<String>);
        loop {
            counts.looks += 1;
            let (mut facts, mut reports) = (Vec::new(), Vec::new());
            let looked = self.tail.look(|seen| match seen {
                Seen::NewFile => {
                    tracker = self.def.tracker.tracker();
                    baseline = false;
                    counts.files += 1;
                }
                Seen::Line(line) => {
                    counts.lines += 1;
                    tracker.feed(line, &mut |fact| {
                        // A match left in the baseline leaves only that it was left.
                        if baseline && matches!(fact, LogFact::Match { current: None, .. }) {
                            facts.clear();
                        }
                        facts.push(fact);
                    });
                    if let Some(query) = tracker.report_query().filter(|_| !baseline) {
                        reports.push(query);
                    }
                }
            });
            let more = match looked {
                Ok(look) if look.missing => false,
                Ok(look) => {
                    counts.bytes += look.bytes;
                    if !reading {
                        reading = true;
                        failure = None;
                        (self.sink)(LogUpdate::Reading(self.game.clone()));
                    }
                    counts.facts += facts.len() as u64;
                    if !facts.is_empty() {
                        (self.sink)(LogUpdate::Facts(self.game.clone(), facts));
                    }
                    for query in reports {
                        (self.sink)(LogUpdate::Report(self.game.clone(), query));
                    }
                    baseline &= look.more;
                    look.more
                }
                Err(error) => {
                    counts.failures += 1;
                    reading = false;
                    let reason = format!("the game's log did not read: {error}");
                    if failure.as_ref() != Some(&reason) {
                        failure = Some(reason.clone());
                        (self.sink)(LogUpdate::Failed(self.game.clone(), reason));
                    }
                    false
                }
            };
            let stopped = if more {
                wakes.try_recv() == Err(TryRecvError::Disconnected)
            } else {
                self.wait(wakes).is_err()
            };
            if stopped {
                return counts;
            }
        }
    }

    /// Waits for the next look; an error is the stop.
    fn wait(&self, wakes: &Receiver<()>) -> Result<(), RecvError> {
        let Some(every) = self.look_every else { return wakes.recv() };
        match wakes.recv_timeout(every) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
        }
    }
}

#[cfg(test)]
#[path = "thread_tests.rs"]
mod tests;
