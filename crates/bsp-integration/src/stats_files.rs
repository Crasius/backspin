//! A game's stats files (`GameSource::StatsFiles`): the game writes one text file
//! per finished run into a folder of its own, for the player to read, and the recorder reads each
//! new one while the game's session runs. Nothing is installed or written, no process or memory
//! of the game is touched (rule `anticheat`, AC-02, AC-04).
//!
//! - **The folder** is a constant of the game: a root the machinery finds ([`StatsRoot`]: the
//!   game's install folder in a Steam library, or the player's folder among the game's data under
//!   `AppData\LocalLow`) and the path below it ([`StatsDef::folder`]). The machinery finds a
//!   Steam library the way it finds a push game's config folder (`bsp-events`).
//! - **A series** is what the game ranks runs within (KovaaK's: a scenario; Aim Lab: a task in
//!   one mode). The run itself names it ([`StatsRun::series`]), and scores compare only within
//!   it. Where a file's name already tells its series, the game says so
//!   ([`StatsDef::series_prefix`]), and the machinery finds the earlier runs of a series by their
//!   names alone, without reading the other files of the folder; where it does not, the prefix is
//!   empty and every earlier run file is read.
//! - **A run** ([`StatsRun`]) is what the game crate reads from one file ([`StatsDef::read`]): its
//!   series, its score (higher is better), how long it took, when it ended if the file says so,
//!   the title its clip gets and the facets the library files its clips under
//!   (`bsp_model::clip::facets`). The read is pure: a file name and its text in, a run or why not
//!   out; it opens no file.
//! - **The history** ([`HistoryDef`]) is for a game whose folder keeps only its latest runs (Aim
//!   Lab keeps 50): the game's own database of every run, below the same root. The game crate
//!   brings one read-only statement that answers with the best score of a run's earlier runs and
//!   the values it takes from the run ([`StatsRun::history`]); the machinery opens the database
//!   read-only, asks once and closes it. A game whose folder holds every run has none.
//! - **A highscore** is the machinery's, the same for every game: a run whose score beats the
//!   best earlier run of its series, in the folder and in the history, or that is the first of
//!   its series, is one event of the kind the game names here ([`StatsDef::highscore`]),
//!   with the run's length as the event's lead. It is the one kind a
//!   stats-files source emits, and the game declares it like every other.
//! - **A file still being written** reads as [`StatsError::Incomplete`]: the machinery reads it
//!   again a moment later. A file of a run the player did not finish is
//!   [`StatsError::Unfinished`]: no run, and no failure.

use std::fmt;

use bsp_model::clip::Facet;
use bsp_model::event::EventDef;
use bsp_model::time::{TimeSpan, WallTime};

/// A game's stats files (module doc).
#[derive(Debug)]
pub struct StatsDef {
    /// Where the game keeps the files (module doc, The folder).
    pub root: StatsRoot,
    /// The stats folder below the root, one folder name per entry.
    pub folder: &'static [&'static str],
    /// What the game calls a series, for the settings' sentence: "scenario", "task".
    pub series_word: &'static str,
    /// The start of the names of every run file that can hold a run of the series of the run
    /// file `name`, empty when a name tells nothing of its series; `None` when `name` is no run
    /// file (module doc, A series).
    pub series_prefix: fn(name: &str) -> Option<&str>,
    /// The run of the run file `name` whose text is `text` (module doc, A run).
    pub read: fn(name: &str, text: &str) -> Result<StatsRun, StatsError>,
    /// The game's record of every run, when its folder keeps only the latest (module doc, The
    /// history).
    pub history: Option<HistoryDef>,
    /// The kind a highscore of the game is, one of its `Game::events` (module doc, A
    /// highscore).
    pub highscore: &'static EventDef,
}

/// The folder a game's stats folder and history lie below (module doc, The folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsRoot {
    /// The game's folder under `steamapps\common` of a Steam library, by its name.
    SteamInstall(&'static str),
    /// One folder per player below this path under the user's `AppData\LocalLow`, one folder
    /// name per entry (Unity's persistent data path): the root is the player's folder whose
    /// stats folder was written last.
    LocalLowPlayers(&'static [&'static str]),
}

/// A game's own database of every run (module doc, The history).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryDef {
    /// The SQLite database below the root, one name per entry.
    pub database: &'static [&'static str],
    /// One `SELECT` whose first value is the best score of the runs before a run in its series,
    /// `NULL` when there is none. Its parameters `?1`, `?2`, ... are the run's
    /// [`StatsRun::history`] values in their order.
    pub best_earlier: &'static str,
}

/// One value a run hands its game's history statement ([`HistoryDef::best_earlier`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryValue {
    Text(String),
    Integer(i64),
}

/// One finished run, as its game reads it (module doc, A run).
#[derive(Clone, Debug, PartialEq)]
pub struct StatsRun {
    /// What the game ranks the run within, as the file states it; two runs compare only when
    /// theirs are equal (module doc, A series).
    pub series: String,
    /// Higher is better; compared only within the run's series.
    pub score: f64,
    /// From the run's start to its end, as the file tells.
    pub length: TimeSpan,
    /// When the run ended, where the file states it on the wall clock; `None` when the file's
    /// last write is the run's end (a game that writes the file as the run ends).
    pub ended: Option<WallTime>,
    /// The title of the run's clip (`VT FlyTS Advanced S5 - 541`).
    pub title: String,
    /// The facts the file states of the run, which held from its start to its end; every clip
    /// that shows a part of the run is filed under them, a highscore's or not.
    pub facets: Vec<Facet>,
    /// The parameters of the game's history statement for this run; empty for a game without a
    /// history (module doc, The history).
    pub history: Vec<HistoryValue>,
}

/// Why a file gave no run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatsError {
    /// A part the run needs is missing: the game is still writing the file.
    Incomplete,
    /// The file is whole and tells of a run the player did not finish: nothing to rank.
    Unfinished,
    /// The file holds what no run of the game holds; the reason names the part.
    Malformed(String),
}

impl fmt::Display for StatsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Incomplete => f.write_str("the stats file is not complete"),
            Self::Unfinished => f.write_str("the stats file holds a run that was not finished"),
            Self::Malformed(reason) => write!(f, "the stats file did not read: {reason}"),
        }
    }
}
