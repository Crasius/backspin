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

use bsp_i18n::t;
use bsp_integration::{HistoryValue, StatsDef, StatsError, StatsRun};
use bsp_model::time::WallTime;

use super::{Highscore, Run};

/// How often a new file that does not read yet is tried (module doc, Still being written).
pub(super) const TRIES: u32 = 10;
/// The most series whose best is kept (module doc, Earlier runs).
pub(super) const MAX_SERIES: usize = 1024;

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

/// A stop ended a read of earlier runs (module doc, Stop).
struct Stopped;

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
    def: &'static StatsDef,
    /// The newest write of the listings so far; `None` before the first.
    seen: Option<WallTime>,
    pending: Vec<Pending>,
    /// The best score of each series judged so far, by `StatsRun::series`.
    best: HashMap<String, f64>,
}

impl Watcher {
    pub(super) fn new(def: &'static StatsDef) -> Self {
        Self { def, seen: None, pending: Vec::new(), best: HashMap::new() }
    }

    /// Whether a new file waits to be read again (module doc, Still being written).
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Takes a listing of the folder: the first is the baseline; of each later one the new run
    /// files, read through `reads`, which also ends the scan (module doc, Stop).
    pub(super) fn scan(&mut self, listing: &[Entry], reads: &mut dyn Reads) -> Vec<Found> {
        let newest = listing.iter().map(|entry| entry.written).max();
        let Some(seen) = self.seen else {
            self.seen = Some(newest.unwrap_or(WallTime::from_unix_millis(i64::MIN)));
            return Vec::new();
        };
        self.seen = Some(newest.map_or(seen, |newest| newest.max(seen)));
        // A pending file that is gone was deleted; nothing is left to read.
        self.pending.retain(|pending| listing.iter().any(|entry| entry.name == pending.name));
        let is_pending = |entry: &Entry| self.pending.iter().any(|p| p.name == entry.name);
        let def = self.def;
        let mut new: Vec<&Entry> = listing
            .iter()
            .filter(|entry| is_pending(entry) || entry.written > seen)
            .filter(|entry| (def.series_prefix)(&entry.name).is_some())
            .collect();
        new.sort_by(|a, b| (a.written, &a.name).cmp(&(b.written, &b.name)));
        let mut found = Vec::new();
        for entry in new {
            if reads.stop() {
                break;
            }
            let run = reads
                .file(&entry.name)
                .map_err(|error| (StatsError::Incomplete, error.to_string()))
                .and_then(|text| {
                    (def.read)(&entry.name, &text)
                        .map_err(|error| (error.clone(), error.to_string()))
                });
            match run {
                Ok(run) => {
                    self.forget(entry);
                    found.extend(self.judge(entry, run, listing, reads));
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
    /// the read of its earlier runs.
    fn judge(
        &mut self,
        entry: &Entry,
        run: StatsRun,
        listing: &[Entry],
        reads: &mut dyn Reads,
    ) -> Vec<Found> {
        let mut found = Vec::new();
        let best = if let Some(best) = self.best.get(&run.series) {
            Some(*best)
        } else {
            let Ok(in_folder) = self.earlier_best(entry, &run, listing, reads) else {
                return found;
            };
            let recorded = match self.def.history {
                Some(_) if reads.stop() => return found,
                Some(_) => reads.history(&run.history).unwrap_or_else(|why| {
                    found.push(Found::HistoryUnread(why));
                    None
                }),
                None => None,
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
    /// `entry`; `None` when none reads, [`Stopped`] when a stop ended the read.
    fn earlier_best(
        &self,
        entry: &Entry,
        run: &StatsRun,
        listing: &[Entry],
        reads: &mut dyn Reads,
    ) -> Result<Option<f64>, Stopped> {
        let prefix = (self.def.series_prefix)(&entry.name);
        let earlier = listing.iter().filter(|other| {
            (other.written, &other.name) < (entry.written, &entry.name)
                && (self.def.series_prefix)(&other.name) == prefix
        });
        let mut best: Option<f64> = None;
        for other in earlier {
            if reads.stop() {
                return Err(Stopped);
            }
            let Ok(text) = reads.file(&other.name) else { continue };
            let earlier = (self.def.read)(&other.name, &text).ok();
            if let Some(earlier) = earlier.filter(|earlier| earlier.series == run.series) {
                best = Some(best.map_or(earlier.score, |best| best.max(earlier.score)));
            }
        }
        Ok(best)
    }
}

#[cfg(test)]
#[path = "watcher_tests.rs"]
mod tests;
