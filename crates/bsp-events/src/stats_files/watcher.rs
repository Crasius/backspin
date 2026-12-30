//! Which run files are new and which of them are highscores (module doc of `stats_files`, Runs and
//! highscores). The thread lists the folder, reads the files and asks the history; this part
//! decides, over a listing and the reads the tests choose ([`Reads`]).
//!
//! - **New.** The first listing sets the newest write the watcher has seen. A later run file
//!   written after that is new; new files are taken oldest first (by write, then name).
//! - **Still being written.** A new file that reads incomplete, or does not open, is tried again
//!   at each later listing, up to [`TRIES`] times (our own bound: the game writes a run file at
//!   once, the files seen end within the second they were made); then it is a
//!   failure. A file of a run the player did not finish (`StatsError::Unfinished`) is dropped.
//! - **The game's code** names the run files and reads them (`bsp_integration::GameAsk::Series`,
//!   `Run`). While it is gone nothing is taken as seen: the new files are asked about again at the
//!   next look, so a run is judged late and never lost, and nobody is told. Of the names of the folder only those that
//!   start like the new run's are asked about, [`NAMES`] at a time (our own number).
//! - **Earlier runs.** A run's series is the one its file states (`StatsRun::series`). Its best
//!   comes from two places, each asked once per series: the run files written before the new
//!   one whose names can hold its series (`StatsDef::series_prefix`), each read in full, those
//!   of another series and those that do not read left out; and the game's history, where it
//!   has one (`StatsDef::history`), asked with the run's own values. A series with no earlier
//!   run in either has no best, so its new run is a highscore. A history that does not
//!   answer is told once per asked run ([`Found::HistoryUnread`]), and the run is judged by the
//!   folder alone. Then the series keeps its best, and each new run updates it. At most
//!   [`MAX_SERIES`] series are kept (our own bound); a full table starts empty, and a series
//!   read again costs one read of its files and one question to the history.
//! - **A run's end** is the one its file states (`StatsRun::ended`), never after the file's last
//!   write; a file that states none ended at its last write.
//! - **Stop.** Between two file reads and before the history is asked the scan asks whether to
//!   stop, so a stop waits for one read or one answer at most. A stop while a series' earlier
//!   runs are read leaves the new run unjudged: a part of its history is no best.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use bsp_i18n::t;
use bsp_integration::{GameAnswer, GameAsk, GameCode, HistoryValue, StatsError, StatsRun};
use bsp_model::time::WallTime;

use super::{Highscore, Run};

/// How often a new file that does not read yet is tried (module doc, Still being written).
pub(super) const TRIES: u32 = 10;
/// The most series whose best is kept (module doc, Earlier runs).
pub(super) const MAX_SERIES: usize = 1024;
/// How many names one question to the game's code holds (module doc, The game's code).
const NAMES: usize = 512;

/// One file of a listing of the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) name: String,
    /// Its last write.
    pub(super) written: WallTime,
}

/// What a scan reads through: the thread's disk and database, a test's tables.
pub(super) trait Reads {
    /// The text of the run file `name`.
    fn file(&mut self, name: &str) -> io::Result<String>;
    /// The best earlier score the game's history holds for the run with these values
    /// (`StatsRun::history`), `None` when it holds none; an error says why it did not answer.
    /// Asked only for a game with a history.
    fn history(&mut self, values: &[HistoryValue]) -> Result<Option<f64>, String>;
    /// Whether to end the scan (module doc, Stop).
    fn stop(&mut self) -> bool;
}

/// What a scan found of one new run file.
#[derive(Debug, PartialEq)]
pub(super) enum Found {
    /// A run that beat its series' best, or the first of its series.
    Highscore(Highscore),
    /// A run no better than its series' best.
    Run(Run),
    /// A run file that does not read: which and why.
    Failed(String),
    /// The history did not answer for the run that follows: why (module doc, Earlier runs).
    HistoryUnread(String),
}

/// The game's code gave no answer (module doc, The game's code).
struct Gone;

/// Why the earlier runs of a new one were not all read.
enum Unread {
    /// A stop ended it (module doc, Stop).
    Stopped,
    /// The game's code is gone.
    Gone,
}

/// A new file that did not read yet.
#[derive(Debug)]
struct Pending {
    name: String,
    tries: u32,
    /// Why its last read failed.
    why: String,
}

/// The watcher of one folder (module doc).
pub(super) struct Watcher {
    code: Arc<dyn GameCode>,
    has_history: bool,
    /// The newest write of the listings so far; `None` before the first.
    seen: Option<WallTime>,
    pending: Vec<Pending>,
    /// The game's code did not name the new files of the last listing.
    is_gone: bool,
    /// The best score of each series judged so far, by `StatsRun::series`.
    best: HashMap<String, f64>,
}

impl Watcher {
    pub(super) fn new(code: Arc<dyn GameCode>, has_history: bool) -> Self {
        let (pending, best) = (Vec::new(), HashMap::new());
        Self { code, has_history, seen: None, pending, is_gone: false, best }
    }

    /// Whether a new file waits to be read again (module doc, Still being written, The game's
    /// code).
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty() || self.is_gone
    }

    /// Whether a scan of `listing` has something to read: a new file, or one that waits to be read
    /// again.
    pub(super) fn finds(&self, listing: &[Entry]) -> bool {
        listing.iter().any(|entry| self.is_new(entry))
    }

    fn is_new(&self, entry: &Entry) -> bool {
        self.pending.iter().any(|pending| pending.name == entry.name)
            || self.seen.is_some_and(|seen| entry.written > seen)
    }

    /// Takes a listing of the folder: the first is the baseline; of each later one the new run
    /// files, read through `reads`, which also ends the scan (module doc, Stop).
    pub(super) fn scan(&mut self, listing: &[Entry], reads: &mut dyn Reads) -> Vec<Found> {
        let newest = listing.iter().map(|entry| entry.written).max();
        let Some(seen) = self.seen else {
            self.seen = Some(newest.unwrap_or(WallTime::from_unix_millis(i64::MIN)));
            return Vec::new();
        };
        // A pending file that is gone was deleted; nothing is left to read.
        self.pending.retain(|pending| listing.iter().any(|entry| entry.name == pending.name));
        let mut new: Vec<&Entry> = listing.iter().filter(|entry| self.is_new(entry)).collect();
        let Ok(series) = self.series(new.iter().map(|entry| entry.name.clone()).collect()) else {
            self.is_gone = true;
            return Vec::new();
        };
        self.is_gone = false;
        self.seen = Some(newest.map_or(seen, |newest| newest.max(seen)));
        let series: HashMap<String, String> = new
            .iter()
            .zip(series)
            .filter_map(|(entry, series)| Some((entry.name.clone(), series?)))
            .collect();
        new.retain(|entry| series.contains_key(&entry.name));
        new.sort_by(|a, b| (a.written, &a.name).cmp(&(b.written, &b.name)));
        let mut found = Vec::new();
        for entry in new {
            if reads.stop() {
                break;
            }
            let run = reads
                .file(&entry.name)
                .map_err(|error| (StatsError::Incomplete, error.to_string()))
                .and_then(|text| self.run(entry, text));
            match run {
                Ok(run) => {
                    self.forget(entry);
                    let prefix = series.get(&entry.name).map_or("", String::as_str);
                    found.extend(self.judge((entry, prefix), run, listing, reads));
                }
                Err((StatsError::Incomplete, why)) => found.extend(self.wait_for(entry, why)),
                Err((StatsError::Unfinished, _)) => self.forget(entry),
                Err((StatsError::Malformed(_), why)) => {
                    self.forget(entry);
                    found.push(Found::Failed(format!("{}: {why}", entry.name)));
                }
            }
        }
        found
    }

    /// What the names of `names` tell of their series, one per name.
    fn series(&self, names: Vec<String>) -> Result<Vec<Option<String>>, Gone> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let count = names.len();
        match self.code.ask(GameAsk::Series(names)) {
            GameAnswer::Series(series) if series.len() == count => Ok(series),
            _ => Err(Gone),
        }
    }

    /// The run of the file `entry` whose text is `text`; without the game's code it reads as one
    /// still being written.
    fn run(&self, entry: &Entry, text: String) -> Result<StatsRun, (StatsError, String)> {
        let run = match self.code.ask(asked(entry, text)) {
            GameAnswer::Run(run) => run,
            _ => Err(StatsError::Incomplete),
        };
        run.map_err(|error| (error.clone(), error.to_string()))
    }

    /// `entry` no longer waits to be read again.
    fn forget(&mut self, entry: &Entry) {
        self.pending.retain(|pending| pending.name != entry.name);
    }

    /// Keeps `entry` to read again, or gives it up after [`TRIES`] reads with what failed.
    fn wait_for(&mut self, entry: &Entry, why: String) -> Option<Found> {
        if !self.pending.iter().any(|pending| pending.name == entry.name) {
            self.pending.push(Pending { name: entry.name.clone(), tries: 0, why: String::new() });
        }
        let pending = self.pending.iter_mut().find(|pending| pending.name == entry.name)?;
        pending.tries += 1;
        pending.why = why;
        if pending.tries < TRIES {
            return None;
        }
        let failure = t!("stats.never_read", file = &pending.name, why = &pending.why);
        self.forget(entry);
        Some(Found::Failed(failure))
    }

    /// Whether `run`, read from `entry`, beats its series' best, which it then updates (module
    /// doc, Earlier runs); before it, why the history did not answer. Nothing when a stop ended
    /// the read of its earlier runs; when the game's code went meanwhile, the file waits to be
    /// read again. `prefix` is what its name tells of its series.
    fn judge(
        &mut self,
        (entry, prefix): (&Entry, &str),
        run: StatsRun,
        listing: &[Entry],
        reads: &mut dyn Reads,
    ) -> Vec<Found> {
        let mut found = Vec::new();
        let best = if let Some(best) = self.best.get(&run.series) {
            Some(*best)
        } else {
            let in_folder = match self.earlier_best((entry, prefix), &run, listing, reads) {
                Ok(in_folder) => in_folder,
                Err(Unread::Stopped) => return found,
                Err(Unread::Gone) => {
                    let why = StatsError::Incomplete.to_string();
                    return self.wait_for(entry, why).into_iter().collect();
                }
            };
            let recorded = match self.has_history {
                true if reads.stop() => return found,
                true => reads.history(&run.history).unwrap_or_else(|why| {
                    found.push(Found::HistoryUnread(why));
                    None
                }),
                false => None,
            };
            [in_folder, recorded].into_iter().flatten().reduce(f64::max)
        };
        if self.best.len() >= MAX_SERIES && !self.best.contains_key(&run.series) {
            self.best.clear();
        }
        let StatsRun { series, score, length, ended, title, facets, history: _ } = run;
        self.best.insert(series, best.map_or(score, |best| best.max(score)));
        let ended = ended.map_or(entry.written, |ended| ended.min(entry.written));
        found.push(match best {
            Some(best) if score <= best => Found::Run(Run { title, best, length, ended, facets }),
            _ => Found::Highscore(Highscore { run: length, title, ended, facets }),
        });
        found
    }

    /// The best score of the runs of `run`'s series in the files of `listing` written before
    /// `entry`; `None` when none reads.
    fn earlier_best(
        &self,
        (entry, prefix): (&Entry, &str),
        run: &StatsRun,
        listing: &[Entry],
        reads: &mut dyn Reads,
    ) -> Result<Option<f64>, Unread> {
        let earlier: Vec<&Entry> = listing
            .iter()
            .filter(|other| {
                (other.written, &other.name) < (entry.written, &entry.name)
                    && other.name.starts_with(prefix)
            })
            .collect();
        let mut best: Option<f64> = None;
        for files in earlier.chunks(NAMES) {
            let names = files.iter().map(|own| own.name.clone()).collect();
            let series = self.series(names).map_err(|Gone| Unread::Gone)?;
            let of_series =
                files.iter().zip(series).filter(|(_, own)| own.as_deref() == Some(prefix));
            for (file, _) in of_series {
                if reads.stop() {
                    return Err(Unread::Stopped);
                }
                let Ok(text) = reads.file(&file.name) else { continue };
                let earlier = match self.code.ask(asked(file, text)) {
                    GameAnswer::Run(earlier) => earlier.ok(),
                    _ => return Err(Unread::Gone),
                };
                if let Some(earlier) = earlier.filter(|earlier| earlier.series == run.series) {
                    best = Some(best.map_or(earlier.score, |best| best.max(earlier.score)));
                }
            }
        }
        Ok(best)
    }
}

/// What the game's code is asked about a run's file.
fn asked(entry: &Entry, text: String) -> GameAsk {
    GameAsk::Run { name: entry.name.clone(), text, written: entry.written }
}

#[cfg(test)]
#[path = "watcher_tests.rs"]
mod tests;
