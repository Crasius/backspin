//! Aim Lab's replay files: one JSON file per finished run, named `<play id>.json` after the run's
//! id (a UUID), beside an `.avro` file of the same name that holds the replay itself and is never
//! read (app version v1.39.0.2).
//!
//! - **What a run needs** of the file: `taskId` (the task's own id,
//!   `CsLevel.Lowgravity56.VT MiniT.RSM6Z5`), `taskName` (the name the game shows,
//!   `VT MiniTS VALORANT`), `modeId`, `score`, `startedAt` and `endedAt` (Unix milliseconds), which
//!   every file holds \[measured\]. JSON that ends early is a file still being written
//!   ([`StatsError::Incomplete`]); whole JSON without one of the fields, or with one that does not
//!   read, is [`StatsError::Malformed`]. Every other field is skipped: the file also holds the
//!   player's Steam id and settings, which nothing here reads.
//! - **A run the player did not finish** (`metaData.taskCompleted` is `false`) is no run
//!   ([`StatsError::Unfinished`]). Finished runs' files say `true`; whether the game writes a file
//!   for an abandoned run at all is not tested.
//! - **The run's end and length** are the file's own: `endedAt`, and `endedAt - startedAt` (60,004
//!   to 60,015 ms in 60 s tasks, `playDuration` the same number). The file is written 0.7 to 4.2 s
//!   after `endedAt` \[measured\], so the file's write is not the run's end as it is for
//!   `KovaaK's`. That `startedAt` is the moment the countdown ends is not tested; the clip's
//!   seconds before the run cover it.
//! - **The series** is the task and the mode, `<modeId>:<taskId>`: the game's history ranks by
//!   both ([`BEST_EARLIER`]).
//! - **The title** is written as `KovaaK's` highscores are: the task's name, a spaced hyphen and
//!   the score's whole points, `VT MiniTS VALORANT - 123`. The scores in the files are whole
//!   numbers \[measured\]; a score with a fraction is rounded down, so a name never claims more
//!   than the run made.
//! - **The facet** of a run is its task (`FacetKind::Scenario`, what the run played), the
//!   `taskName` as the game wrote it: the library files every clip that shows a part of the run
//!   under it.
//! - **The history** ([`BEST_EARLIER`]): the table `TaskData` of the game's database holds one row
//!   per run: `taskName` (the replay file's `taskId`), `mode` (its `modeId`), `score` (its score as
//!   an integer), `playId` (the file's name without `.json`) and `startedAt` as UTC text,
//!   `2026-05-11 20:47:35` (every replay file has its row with the same task, mode, score and start
//!   \[measured\]). The statement takes the run's task, mode, play id and start, and leaves out the
//!   run's own row and every run that started later. The game's index on `taskName` answers it
//!   without a table scan (`SEARCH TaskData USING INDEX idx_taskdata_taskname_createdate`, under
//!   2 ms).
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_integration::{HistoryValue, StatsError, StatsRun};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::{TimeSpan, WallTime};
use serde::Deserialize;
use serde_json::error::Category;

/// The end of a replay file's name.
const SUFFIX: &str = ".json";

/// The best score of the runs of a run's task and mode that started before it (module doc, The
/// history). Parameters: the task's id, the mode, the run's play id, the run's start in Unix
/// milliseconds.
pub const BEST_EARLIER: &str = "SELECT max(score) FROM TaskData \
     WHERE taskName = ?1 AND mode = ?2 AND (playId IS NULL OR playId <> ?3) \
     AND (startedAt IS NULL OR startedAt < datetime(?4 / 1000, 'unixepoch'))";

/// The fields a run needs of its replay file (module doc).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Replay {
    task_id: String,
    task_name: String,
    mode_id: i64,
    score: f64,
    started_at: i64,
    ended_at: i64,
    #[serde(default)]
    meta_data: Option<MetaData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetaData {
    #[serde(default)]
    task_completed: Option<bool>,
}

/// What the name of the replay file `name` tells of its series: nothing, so the empty start
/// every replay file's name has; `None` when `name` is no replay file (module doc).
pub fn series_prefix(name: &str) -> Option<&str> {
    play_id(name).map(|_| "")
}

/// The run of the replay file `name` whose text is `text` (module doc).
pub fn read(name: &str, text: &str) -> Result<StatsRun, StatsError> {
    let malformed = |what: &str| StatsError::Malformed(what.to_owned());
    let play_id = play_id(name).ok_or_else(|| malformed("the file name is no play id"))?;
    let replay: Replay = serde_json::from_str(text).map_err(|error| match error.classify() {
        Category::Eof => StatsError::Incomplete,
        Category::Io | Category::Syntax | Category::Data => {
            StatsError::Malformed(error.to_string())
        }
    })?;
    let finished = replay.meta_data.and_then(|meta| meta.task_completed).unwrap_or(true);
    if !finished {
        return Err(StatsError::Unfinished);
    }
    if !replay.score.is_finite() {
        return Err(malformed("score is no number"));
    }
    // As the game wrote it: the history holds the same text.
    let task = replay.task_id.as_str();
    if task.trim().is_empty() {
        return Err(malformed("taskId is empty"));
    }
    let length = replay.ended_at.checked_sub(replay.started_at).filter(|length| *length > 0);
    let length = length.ok_or_else(|| malformed("endedAt is not after startedAt"))?;
    // A task without a shown name is called by its id.
    let shown = Some(replay.task_name.trim()).filter(|name| !name.is_empty()).unwrap_or(task);
    Ok(StatsRun {
        series: format!("{}:{task}", replay.mode_id),
        score: replay.score,
        length: TimeSpan::from_millis(length),
        ended: Some(WallTime::from_unix_millis(replay.ended_at)),
        title: format!("{shown} - {}", replay.score.floor()),
        facets: Facet::new(FacetKind::Scenario, shown).into_iter().collect(),
        history: vec![
            HistoryValue::Text(task.to_owned()),
            HistoryValue::Integer(replay.mode_id),
            HistoryValue::Text(play_id.to_owned()),
            HistoryValue::Integer(replay.started_at),
        ],
    })
}

/// The play id of the replay file `name`: what stands before `.json`.
fn play_id(name: &str) -> Option<&str> {
    let split = name.len().checked_sub(SUFFIX.len())?;
    let (id, suffix) = name.split_at_checked(split)?;
    (suffix.eq_ignore_ascii_case(SUFFIX) && !id.is_empty()).then_some(id)
}
