//! KovaaK's stats files: one CSV file per finished challenge run, named
//! `<scenario> - Challenge - <yyyy.mm.dd-hh.mm.ss> Stats.csv` after the local time the run ended
//! (game versions up to 3.9.13). Other files a player keeps in that folder (a summary CSV or
//! JSON, a script) do not match the name and are no run files.
//!
//! - **What a run needs** of the file: the lines `Score:,<number>`, `Scenario:,<name>` and
//!   `Challenge Start:,<hh:mm:ss.mmm>` of its summary, which every run file seen
//!   holds. A file without one of them, or one that does not end its last line yet,
//!   is still being written ([`StatsError::Incomplete`]); a field that is there but does not read
//!   is [`StatsError::Malformed`].
//! - **The run's length** runs from `Challenge Start` to the end time of the file name. The
//!   game writes the file when the run ends: in two highscore runs the file's write time
//!   lay 59.995 s (`Popcorn`) and 59.996 s (`FlyTS`) after `Challenge Start`, and
//!   the challenge's countdown ends at `Challenge Start` (its last 0.20 s on screen at 22:30:14
//!   in a `FlyTS` clip whose `Challenge Start` is 22:30:14.469). The name
//!   holds whole seconds, so the length comes out up to a second short; the clip's seconds before
//!   the run cover it. A start after the end time of day is a run across midnight.
//! - **The title** is written as the game's world record videos are titled: the
//!   scenario, a spaced hyphen and the score's whole points, `VT FlyTS Advanced S5 - 541` (the
//!   results screen's "Final Score: 541.60"). The whole
//!   points are the score rounded down, so a name never claims more than the run made. The score
//!   itself keeps every digit the file holds (`541.600037`), so a run that beats the best by less
//!   than a point still counts, as the game counts it.
//! - **The facet** of a run is its scenario (`FacetKind::Scenario`), the `Scenario:` line's value
//!   as the game wrote it: the library files every clip that shows a part of the run under it.
//!   The same value is the run's series: scores compare within a scenario.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_integration::{StatsError, StatsRun};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::TimeSpan;

/// Between the scenario and the time in a run file's name.
const CHALLENGE: &str = " - Challenge - ";
/// After the time.
const SUFFIX: &str = " Stats.csv";
const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

/// The start of the names of every run file of `name`'s scenario (`<scenario> - Challenge - `),
/// `None` when `name` is no run file (module doc).
pub fn series_prefix(name: &str) -> Option<&str> {
    let (scenario, stamp) = name.rsplit_once(CHALLENGE)?;
    end_of_day(stamp)?;
    name.get(..scenario.len() + CHALLENGE.len()).filter(|_| !scenario.is_empty())
}

/// The run of the run file `name` whose text is `text` (module doc).
pub fn read(name: &str, text: &str) -> Result<StatsRun, StatsError> {
    let malformed = |what: &str| StatsError::Malformed(what.to_owned());
    let end = name
        .rsplit_once(CHALLENGE)
        .and_then(|(_, stamp)| end_of_day(stamp))
        .ok_or_else(|| malformed("the file name holds no end time"))?;
    let (mut score, mut scenario, mut start) = (None, None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(',') else { continue };
        match key {
            "Score:" => score = Some(value),
            "Scenario:" => scenario = Some(value),
            "Challenge Start:" => start = Some(value),
            _ => {}
        }
    }
    let ended = text.ends_with('\n');
    let (Some(score), Some(scenario), Some(start), true) = (score, scenario, start, ended) else {
        return Err(StatsError::Incomplete);
    };
    let score: f64 = score.trim().parse().map_err(|_| malformed("Score is no number"))?;
    if !score.is_finite() {
        return Err(malformed("Score is no number"));
    }
    let scenario = scenario.trim();
    if scenario.is_empty() {
        return Err(malformed("Scenario is empty"));
    }
    let start = millis_of_day(start.trim(), ':').ok_or_else(|| malformed("Challenge Start"))?;
    let length = (end - start).rem_euclid(MILLIS_PER_DAY);
    Ok(StatsRun {
        series: scenario.to_owned(),
        score,
        length: TimeSpan::from_millis(length),
        // The game writes the file as the run ends (module doc, The run's length).
        ended: None,
        title: format!("{scenario} - {}", score.floor()),
        facets: Facet::new(FacetKind::Scenario, scenario).into_iter().collect(),
        history: Vec::new(),
    })
}

/// The time of day of `<yyyy.mm.dd-hh.mm.ss> Stats.csv` in milliseconds.
fn end_of_day(stamp: &str) -> Option<i64> {
    let (date, time) = stamp.strip_suffix(SUFFIX)?.split_once('-')?;
    let mut parts = date.split('.');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let valid_date = parts.next().is_none()
        && number(year, 4).is_some()
        && number(month, 2).is_some_and(|month| (1..=12).contains(&month))
        && number(day, 2).is_some_and(|day| (1..=31).contains(&day));
    if !valid_date {
        return None;
    }
    millis_of_day(time, '.')
}

/// `hh<sep>mm<sep>ss` in milliseconds, the seconds with an optional `.mmm` (only where the
/// separator is not the dot itself: `Challenge Start`'s `03:08:50.259`).
fn millis_of_day(time: &str, separator: char) -> Option<i64> {
    let mut parts = time.split(separator);
    let (hour, minute) = (number(parts.next()?, 2)?, number(parts.next()?, 2)?);
    let seconds = parts.next()?;
    if parts.next().is_some() || hour > 23 || minute > 59 {
        return None;
    }
    let (second, millis) = match seconds.split_once('.') {
        Some((second, millis)) => (second, number(millis, 3)?),
        None => (seconds, 0),
    };
    let second = number(second, 2).filter(|second| *second <= 59)?;
    Some(((hour * 60 + minute) * 60 + second) * 1000 + millis)
}

/// `text` as a number of exactly `digits` decimal digits.
fn number(text: &str, digits: usize) -> Option<i64> {
    let valid = text.len() == digits && text.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_file_names_its_scenario_and_other_files_name_none() {
        let name = "VT 1w2ts Advanced S5 - Challenge - 2026.09.16-02.14.35 Stats.csv";
        assert_eq!(series_prefix(name), Some("VT 1w2ts Advanced S5 - Challenge - "));
        let speed = "VT 1w2ts Advanced S5 Speed - Challenge - 2025.10.21-19.00.45 Stats.csv";
        assert_eq!(series_prefix(speed), Some("VT 1w2ts Advanced S5 Speed - Challenge - "));
        let other_scenario = !speed.starts_with(series_prefix(name).unwrap());
        assert!(other_scenario, "another scenario's files never match");
        for other in [
            "kovaaks_stats.csv",
            "kovaaks_stats_summary.json",
            " - Challenge - 2026.09.16-02.14.35 Stats.csv",
            "A - Challenge - 2026.13.16-02.14.35 Stats.csv",
            "A - Challenge - 2026.09.16-24.14.35 Stats.csv",
            "A - Challenge - 2026.09.16-02.14.35 Stats.csv.tmp",
            "A - Challenge - 2026.09.16-02.14 Stats.csv",
        ] {
            assert_eq!(series_prefix(other), None, "{other}");
        }
    }

    #[test]
    fn times_read_to_the_millisecond_and_refuse_what_no_clock_shows() {
        assert_eq!(millis_of_day("03:08:50.259", ':'), Some(11_330_259));
        assert_eq!(millis_of_day("03.09.50", '.'), Some(11_390_000));
        for bad in ["3:08:50.259", "03:08:60.000", "03:08:50.25", "03:08", "03:08:50:1", "aa:bb:cc"]
        {
            assert_eq!(millis_of_day(bad, ':'), None, "{bad}");
        }
        assert_eq!(millis_of_day("03.09.50.1", '.'), None);
    }
}
