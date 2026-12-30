//! One stats thread per watched folder (module doc of `stats_files`, The watch). It is no
//! pipeline thread (PL-01): it waits on the disk, and nothing on the frame path waits for it.
//!
//! - **Wakes**. The thread sleeps until Windows signals a change in the folder (a file
//!   created, renamed, deleted or written; `crate::platform`, module `changes`) or the recorder
//!   stops it, so an idle folder costs nothing. A wake by a signal lists the folder whatever its
//!   last write says: the signal of a file moved into the folder can come before the
//!   folder's last write moves, and nothing signals when it then does, so a thread that trusted
//!   the last write slept over the file until the next one came (three
//!   of five runs of this module's test, each with a wake that found the last write unchanged
//!   and no wake after it). Only while a run file is still being written, or the folder cannot
//!   be watched (missing, or a file system without change notifications), does the thread also
//!   wake every [`WATCH_EVERY`] (our own number), to read the file again or to watch the folder
//!   anew; such a wake lists the folder only when its last write moved or a file is still being
//!   written (module `watcher`).
//! - **The history**. For a game with one (`bsp_integration::HistoryDef`), a new run
//!   whose series has no best yet asks the game's database once: opened read-only for the
//!   game's one statement, bound with the run's values, and closed again
//!   (`crate::platform`, module `sqlite`), so the recorder holds the reader's lock for that one
//!   statement and no handle between two runs. A database the game has locked for a commit is
//!   waited for up to [`HISTORY_BUSY`] (our own number), without a lock of ours; after that, or
//!   when it does not open or answer, the run is judged by the folder alone and the sink hears
//!   why (`StatsUpdate::HistoryUnread`).
//! - **What is on its way.** The game's code says what a file is and whose answer may take a while,
//!   and the game may end meanwhile. So the thread holds a mark from the look that finds a new file
//!   until everything it found is told or was none of a run, and every run goes to the sink with it:
//!   the engine knows that something of the game is still to come.
//! - **Stop.** [`StatsThread::join`], or dropping it, sets the stop signal the thread waits on;
//!   the scan asks between two file reads and before the history's question, so the join waits
//!   for one read or one answer at most.
//! - **Counters** of wakes, listings, runs, highscores and failures are in [`StatsCounts`], for
//!   the log.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bsp_i18n::t;
use bsp_integration::{GameCode, HistoryDef, HistoryValue, StatsDef};
use bsp_model::game::GameId;
use bsp_model::time::WallTime;

use super::watcher::{Entry, Found, Reads, Watcher};
use super::{StatsPlace, StatsUpdate};
use crate::platform::{self, FolderChanges, StopSignal, Wake};

/// The wait between two looks while a run file is still being written or the folder cannot be
/// watched (module doc, Wakes; our own number).
pub const WATCH_EVERY: Duration = Duration::from_secs(1);
/// The most of a run file that is read (our own bound: the run files seen were at most
/// 27 KB); a longer file reads cut and does not end its last line.
const MAX_RUN_FILE: u64 = 1024 * 1024;
/// How long the history's question waits for a database the game has locked (module doc, The
/// history; our own number: a commit of one run's row is over in far less).
pub const HISTORY_BUSY: Duration = Duration::from_secs(2);

/// Counters of one watch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsCounts {
    /// Looks at the folder: the first, one per change, one per [`WATCH_EVERY`] while it waits
    /// for a file or a folder (module doc, Wakes).
    pub wakes: u64,
    pub listings: u64,
    /// New runs that read.
    pub runs: u64,
    pub highscores: u64,
    /// Looks at the folder and run files that failed.
    pub failures: u64,
}

/// A running stats thread (module doc).
pub struct StatsThread {
    game: GameId,
    stop: Arc<StopSignal>,
    /// Stopped too, so a scan waits for no answer any more.
    code: Arc<dyn GameCode>,
    /// `None` once joined.
    thread: Option<JoinHandle<StatsCounts>>,
}

impl StatsThread {
    /// Watches `game`'s stats folder at `place` with the game's `def` and `code` and hands every
    /// update to `sink`, a run with the mark `arrive` gave when its file was found (module doc,
    /// What is on its way).
    pub fn start<M: Send + 'static>(
        game: GameId,
        (def, code): (&StatsDef, Arc<dyn GameCode>),
        place: StatsPlace,
        arrive: impl Fn() -> M + Send + 'static,
        sink: impl FnMut(StatsUpdate, Option<&M>) + Send + 'static,
    ) -> io::Result<Self> {
        Self::start_with_retry(game, (def, code), place, (arrive, sink), || WATCH_EVERY)
    }

    /// The retry clock runs only while a file is incomplete or a folder cannot be watched.
    fn start_with_retry<M: Send + 'static>(
        game: GameId,
        (def, code): (&StatsDef, Arc<dyn GameCode>),
        place: StatsPlace,
        (arrive, sink): (
            impl Fn() -> M + Send + 'static,
            impl FnMut(StatsUpdate, Option<&M>) + Send + 'static,
        ),
        retry: impl FnMut() -> Duration + Send + 'static,
    ) -> io::Result<Self> {
        let stop = Arc::new(StopSignal::new()?);
        let StatsPlace { folder, history } = place;
        let watch = Watch {
            game: game.clone(),
            disk: Disk { folder, history: def.history.zip(history), stop: Arc::clone(&stop) },
            watcher: Watcher::new(Arc::clone(&code), def.history.is_some()),
            stop: Arc::clone(&stop),
            folder_written: None,
            folder_failure: None,
            file_failure: None,
            failing: None,
            counts: StatsCounts::default(),
            mark: None,
            arrive,
            sink,
        };
        let thread = thread::Builder::new()
            .name(format!("stats {}", game.as_str()))
            .spawn(move || watch.run(retry))?;
        Ok(Self { game, stop, code, thread: Some(thread) })
    }

    /// The game whose folder it watches.
    pub fn game(&self) -> &GameId {
        &self.game
    }

    /// Stops the thread, waits until it ended and returns its counters (module doc, Stop).
    pub fn join(mut self) -> StatsCounts {
        self.end();
        // An error is a panic of the sink on the stats thread, already reported there.
        self.thread.take().map_or_else(StatsCounts::default, |t| t.join().unwrap_or_default())
    }

    fn end(&self) {
        self.stop.set();
        self.code.stop();
    }
}

impl Drop for StatsThread {
    /// Stops the thread without waiting for it (module doc, Stop).
    fn drop(&mut self) {
        self.end();
    }
}

/// What a scan reads through (`Reads`): the run files of the folder and the game's history.
struct Disk {
    folder: PathBuf,
    /// The game's history statement and its database, for a game with a history.
    history: Option<(HistoryDef, PathBuf)>,
    stop: Arc<StopSignal>,
}

impl Reads for Disk {
    fn file(&mut self, name: &str) -> io::Result<String> {
        read_run(&self.folder.join(name))
    }

    fn history(&mut self, values: &[HistoryValue]) -> Result<Option<f64>, String> {
        let (def, database) = self.history.as_ref().ok_or("the game has no history")?;
        platform::first_number(database, def.best_earlier, values, HISTORY_BUSY)
            .map_err(|why| format!("{}: {why}", database.display()))
    }

    fn stop(&mut self) -> bool {
        self.stop.is_set()
    }
}

/// The thread's state.
struct Watch<M, A, S> {
    game: GameId,
    disk: Disk,
    watcher: Watcher,
    stop: Arc<StopSignal>,
    /// The folder's last write at the last listing.
    folder_written: Option<SystemTime>,
    /// Why the folder did not read at the last look.
    folder_failure: Option<String>,
    /// Why the last new run file did not read, until one reads.
    file_failure: Option<String>,
    /// What the sink last heard: `None` before it heard anything, `Some(false)` watching.
    failing: Option<bool>,
    counts: StatsCounts,
    /// While something is on its way (module doc).
    mark: Option<M>,
    arrive: A,
    sink: S,
}

/// How far a wake trusts the folder's last write (module doc, Wakes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// List the folder: Windows signalled a change in it.
    Signalled,
    /// List the folder only when its last write moved or a file is still being written.
    Timed,
}

impl<M, A: Fn() -> M, S: FnMut(StatsUpdate, Option<&M>)> Watch<M, A, S> {
    fn run(mut self, mut retry: impl FnMut() -> Duration) -> StatsCounts {
        let mut changes: Option<FolderChanges> = None;
        let mut look = Look::Timed;
        loop {
            // Watched before the look, so a change during the look signals the next wake.
            if changes.is_none() {
                changes = FolderChanges::open(&self.disk.folder).ok();
            }
            self.wake(look);
            look = Look::Timed;
            let timeout = (changes.is_none() || self.watcher.has_pending()).then(&mut retry);
            match platform::wait(&self.stop, changes.as_ref(), timeout) {
                Ok(Wake::Stop) => break,
                Ok(Wake::TimedOut) => {}
                Ok(Wake::Changed) => {
                    look = Look::Signalled;
                    // A notification that cannot watch on is opened anew before the next look.
                    if changes.as_ref().is_some_and(|changes| changes.rearm().is_err()) {
                        changes = None;
                    }
                }
                // The folder's notification broke: watch the folder anew.
                Err(_) if changes.take().is_some() => {}
                Err(error) => {
                    self.counts.failures += 1;
                    let why = t!("stats.wait", error = error.to_string());
                    (self.sink)(StatsUpdate::Failed(self.game.clone(), why), None);
                    break;
                }
            }
        }
        self.counts
    }

    /// One look at the folder (module doc, Wakes).
    fn wake(&mut self, look: Look) {
        self.counts.wakes += 1;
        let folder = &self.disk.folder;
        let written = fs::metadata(folder).and_then(|meta| meta.modified());
        let unchanged = |written| {
            look == Look::Timed
                && self.folder_written == Some(written)
                && !self.watcher.has_pending()
        };
        let listing = match written {
            Ok(written) if unchanged(written) => Ok(None),
            Ok(written) => list(folder).map(|listing| Some((written, listing))),
            Err(error) => Err(error),
        };
        match listing {
            Ok(None) => self.folder_failure = None,
            Ok(Some((written, listing))) => {
                self.folder_failure = None;
                self.folder_written = Some(written);
                self.counts.listings += 1;
                self.scan(&listing);
            }
            Err(error) => {
                self.counts.failures += 1;
                self.folder_failure = Some(format!("{}: {error}", self.disk.folder.display()));
            }
        }
        self.settle();
    }

    fn scan(&mut self, listing: &[Entry]) {
        if self.mark.is_none() && self.watcher.finds(listing) {
            self.mark = Some((self.arrive)());
        }
        for found in self.watcher.scan(listing, &mut self.disk) {
            match found {
                Found::Highscore(highscore) => {
                    self.counts.runs += 1;
                    self.counts.highscores += 1;
                    self.file_failure = None;
                    self.tell(StatsUpdate::Highscore(self.game.clone(), highscore));
                }
                Found::Run(run) => {
                    self.counts.runs += 1;
                    self.file_failure = None;
                    self.tell(StatsUpdate::Run(self.game.clone(), run));
                }
                Found::Failed(why) => {
                    self.counts.failures += 1;
                    self.file_failure = Some(why);
                }
                Found::HistoryUnread(why) => {
                    self.counts.failures += 1;
                    self.tell(StatsUpdate::HistoryUnread(self.game.clone(), why));
                }
            }
        }
        if !self.watcher.has_pending() {
            self.mark = None;
        }
    }

    /// Tells the sink of a run it found.
    fn tell(&mut self, update: StatsUpdate) {
        (self.sink)(update, self.mark.as_ref());
    }

    /// Tells the sink when the watch starts or stops failing (module doc of `stats_files`,
    /// States).
    fn settle(&mut self) {
        let failure = self.folder_failure.as_ref().or(self.file_failure.as_ref()).cloned();
        match failure {
            Some(why) if self.failing != Some(true) => {
                self.failing = Some(true);
                (self.sink)(StatsUpdate::Failed(self.game.clone(), why), None);
            }
            None if self.failing != Some(false) => {
                self.failing = Some(false);
                (self.sink)(StatsUpdate::Watching(self.game.clone()), None);
            }
            Some(_) | None => {}
        }
    }
}

/// The files of `folder` with their last writes; entries that are no file with a name in
/// Unicode are left out.
fn list(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut listing = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let meta = entry.metadata()?;
        if meta.is_file() {
            listing.push(Entry { name, written: wall(meta.modified()?) });
        }
    }
    Ok(listing)
}

/// `time` on the wall clock in milliseconds; a time before 1970 as 1970.
fn wall(time: SystemTime) -> WallTime {
    let millis = time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
    WallTime::from_unix_millis(i64::try_from(millis).unwrap_or(i64::MAX))
}

/// The text of the run file at `path`, at most [`MAX_RUN_FILE`] bytes of it; bytes that are not
/// UTF-8 read as replacement characters.
fn read_run(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX_RUN_FILE).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
#[path = "thread_tests.rs"]
mod tests;
