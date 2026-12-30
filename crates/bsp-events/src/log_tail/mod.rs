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
//!   the file shared, reads what was appended, closes it, and asks the game's code what the whole
//!   lines say (`bsp_integration::GameAsk::Log`), [`PORTION`] bytes at a time (our own number). It
//!   looks on a timer rather than on Windows' folder change notice (the stats files' wake,
//!   `crate::platform`, module `changes`), because no event tells of an append to a file its
//!   writer keeps open: Windows detects a change of size or last write only once the cache is
//!   flushed to the disk (Microsoft's reference of `FindFirstChangeNotificationW`), and a game
//!   holds its log open for the whole session. The timer is the bound of the wait on the wake
//!   channel, so a test runs the thread without one and asks for each look (`start_stepped`).
//!   A look that leaves more to read is followed by the next one at once.
//! - **What the code gets** of the lines are those with one of the texts its tracker looks for
//!   (`bsp_integration::LogDef::texts`), and every new file. Most looks at a running match find
//!   none, and ask nothing.
//! - **The session's start.** The thread starts with the game's session and reads the file from
//!   its start, so a match already running when the recorder started is known with its mode and
//!   rounds. What the file held before the thread started is the baseline: a match the player
//!   left before then states only that the player left it (its facts are dropped up to that
//!   line), and no report query of it is handed over: the replay buffer holds nothing of it.
//! - **A new file** (the game started again while the session ran on) gets a new tracker and is
//!   read from its start as live lines.
//! - **Updates** ([`LogUpdate`]) go to the sink: the file reads, the facts of each look in one
//!   batch, each report query, and a failure once per new reason. Lines never leave the thread
//!   for anything but the game's code (`bsp_integration::log`, No line leaves the tracker).
//! - **What was read** is kept here with what the game's code has to know the next time
//!   (`bsp_integration::Memory`). While the code gives no answer the lines wait and are asked about
//!   again at the next look; nothing is read twice and no line is lost.
//! - **The arrival** of lines is stamped by the engine's `arrive` as they are read, not when the
//!   code has answered, and goes to the sink with all they said.
//! - **Stop.** [`LogTailThread::join`] ends the wait at once; a look in progress is one read of
//!   at most `tail::MAX_READ`.
//! - **Counters** of looks, bytes, lines, facts, new files and failures are in [`LogCounts`], for
//!   the log.

mod tail;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_i18n::t;
use bsp_integration::{
    GameAnswer, GameAsk, GameCode, LogDef, LogFact, LogLine, LogQuery, LogRoot, LogSaid, Memory,
};
use bsp_model::game::GameId;

use self::tail::{Look, Seen, Tail};

/// The wait between two looks at the file (module doc, The tail; our own budget).
pub const LOOK_EVERY: Duration = Duration::from_millis(250);
/// About how many bytes of lines one question to the game's code holds (module doc, The tail).
const PORTION: usize = 256 * 1024;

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
            .ok_or_else(|| t!("log.no_folder"))?,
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
    /// Stopped too, so the thread waits for no answer any more.
    code: Arc<dyn GameCode>,
    thread: Option<JoinHandle<LogCounts>>,
}

impl LogTailThread {
    /// Reads `game`'s log at `path` with the game's `code` and hands every update to `sink` with
    /// what `arrive` gave when its lines were read (module doc, The arrival).
    pub fn start<M: Send + 'static>(
        (game, def): (GameId, &LogDef),
        code: Arc<dyn GameCode>,
        path: PathBuf,
        arrive: impl Fn() -> M + Send + 'static,
        sink: impl FnMut(LogUpdate, &M) + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn((game, *def), code, path, (arrive, sink), Some(LOOK_EVERY))
    }

    /// [`LogTailThread::start`] without the timer: after its first look the thread looks only
    /// when [`LogTailThread::look`] asks for it.
    #[cfg(test)]
    fn start_stepped(
        (game, def): (GameId, &LogDef),
        code: Arc<dyn GameCode>,
        path: PathBuf,
        mut sink: impl FnMut(LogUpdate) + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn((game, *def), code, path, (|| (), move |update, &()| sink(update)), None)
    }

    /// Starts the thread; it looks every `look_every`, or on a wake alone without one.
    fn spawn<M: Send + 'static>(
        (game, def): (GameId, LogDef),
        code: Arc<dyn GameCode>,
        path: PathBuf,
        (arrive, sink): (
            impl Fn() -> M + Send + 'static,
            impl FnMut(LogUpdate, &M) + Send + 'static,
        ),
        look_every: Option<Duration>,
    ) -> io::Result<Self> {
        let (wake, wakes) = mpsc::channel();
        let follow = Follow {
            game: game.clone(),
            def,
            code: Arc::clone(&code),
            tail: Tail::new(path),
            memory: Memory::default(),
            open: None,
            arrive,
            sink,
            look_every,
        };
        let thread = thread::Builder::new()
            .name(format!("log {}", game.as_str()))
            .spawn(move || follow.run(&wakes))?;
        Ok(Self { game, wake: Some(wake), code, thread: Some(thread) })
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
        self.end();
        // An error is a panic of the sink on the tail thread, already reported there.
        self.thread.take().map_or_else(LogCounts::default, |t| t.join().unwrap_or_default())
    }

    fn end(&mut self) {
        self.wake.take();
        self.code.stop();
    }
}

impl Drop for LogTailThread {
    /// Stops the thread without waiting for it.
    fn drop(&mut self) {
        self.end();
    }
}

/// The lines of one look and how far the game's code has read them (module doc, What was read).
struct Open<M> {
    look: Look,
    /// How many lines were read, and those the game's code has to see (module doc).
    read: u64,
    lines: Vec<LogLine>,
    /// How many of them were answered, and what they said.
    asked: usize,
    said: Vec<LogSaid>,
    mark: M,
}

/// The tail thread's state (module doc).
struct Follow<M, A, S> {
    game: GameId,
    def: LogDef,
    code: Arc<dyn GameCode>,
    tail: Tail,
    memory: Memory,
    /// What waits for an answer; nothing is read before it is there.
    open: Option<Open<M>>,
    arrive: A,
    sink: S,
    /// The longest wait for a wake between two looks; without one only a wake or the stop ends it.
    look_every: Option<Duration>,
}

impl<M, A: Fn() -> M, S: FnMut(LogUpdate, &M)> Follow<M, A, S> {
    fn run(mut self, wakes: &Receiver<()>) -> LogCounts {
        let mut counts = LogCounts::default();
        let (mut baseline, mut reading, mut failure) = (true, false, None::<String>);
        loop {
            counts.looks += 1;
            let read = match self.open.take() {
                Some(open) => Ok(open),
                None => self.look(),
            };
            let more = match read.map(|open| self.answered(open)) {
                // The lines wait (module doc, What was read).
                Ok(None) => false,
                Ok(Some(open)) if open.look.missing => false,
                Ok(Some(Open { look, read, lines, said, mark, .. })) => {
                    let (facts, reports) = merged(&lines, said, &mut baseline);
                    counts.bytes += look.bytes;
                    let is_new = |line: &&LogLine| matches!(line, LogLine::NewFile);
                    let files = lines.iter().filter(is_new).count() as u64;
                    counts.files += files;
                    counts.lines += read;
                    if !reading {
                        reading = true;
                        failure = None;
                        (self.sink)(LogUpdate::Reading(self.game.clone()), &mark);
                    }
                    counts.facts += facts.len() as u64;
                    if !facts.is_empty() {
                        (self.sink)(LogUpdate::Facts(self.game.clone(), facts), &mark);
                    }
                    for query in reports {
                        (self.sink)(LogUpdate::Report(self.game.clone(), query), &mark);
                    }
                    baseline &= look.more;
                    look.more
                }
                Err(reason) => {
                    counts.failures += 1;
                    reading = false;
                    if failure.as_ref() != Some(&reason) {
                        failure = Some(reason.clone());
                        let mark = (self.arrive)();
                        (self.sink)(LogUpdate::Failed(self.game.clone(), reason), &mark);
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

    /// One look at the file; an error is why it did not read, in the user's words.
    fn look(&mut self) -> Result<Open<M>, String> {
        let (mut lines, mut read) = (Vec::new(), 0);
        let looked = self.tail.look(|seen| match seen {
            Seen::NewFile => lines.push(LogLine::NewFile),
            Seen::Line(line) => {
                read += 1;
                if self.def.reads(line) {
                    lines.push(LogLine::Line(line.to_owned()));
                }
            }
        });
        let look = looked.map_err(|error| t!("log.unread", error = error.to_string()))?;
        Ok(Open { look, read, lines, asked: 0, said: Vec::new(), mark: (self.arrive)() })
    }

    /// `open` with what the game's code says of all its lines, each by its place among them;
    /// `None` when it gave no answer: what is left waits for the next look.
    fn answered(&mut self, mut open: Open<M>) -> Option<Open<M>> {
        while open.asked < open.lines.len() {
            let mut bytes = 0;
            let portion = open.lines[open.asked..].iter().take_while(|line| {
                let fits = bytes < PORTION;
                bytes += if let LogLine::Line(line) = line { line.len() } else { 0 };
                fits
            });
            let lines: Vec<LogLine> = portion.cloned().collect();
            let (count, asked) = (lines.len(), open.asked);
            let answer = self.code.ask(GameAsk::Log { lines, memory: self.memory.clone() });
            let GameAnswer::Log(some, memory) = answer else {
                self.open = Some(open);
                return None;
            };
            let placed = |said: LogSaid| LogSaid { line: said.line + asked, ..said };
            open.said.extend(some.into_iter().map(placed));
            self.memory = memory;
            open.asked += count;
        }
        Some(open)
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

/// The facts and the report queries of what was `said` of `lines` (module doc, The session's
/// start): while `baseline` holds, a match that was left leaves only that it was left, and no
/// query is handed over; a new file ends it.
fn merged(
    lines: &[LogLine],
    said: Vec<LogSaid>,
    baseline: &mut bool,
) -> (Vec<LogFact>, Vec<LogQuery>) {
    let new_file = lines.iter().position(|line| *line == LogLine::NewFile);
    let (mut facts, mut reports) = (Vec::new(), Vec::new());
    for LogSaid { line, facts: some, query } in said {
        let is_baseline = *baseline && new_file.is_none_or(|new| line < new);
        for fact in some {
            if is_baseline && matches!(fact, LogFact::Match { current: None, .. }) {
                facts.clear();
            }
            facts.push(fact);
        }
        reports.extend(query.filter(|_| !is_baseline));
    }
    *baseline &= new_file.is_none();
    (facts, reports)
}

#[cfg(test)]
#[path = "thread_tests.rs"]
mod tests;
