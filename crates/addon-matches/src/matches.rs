//! The matches on the disk, one JSON file each, and which of them a clip is from.

use std::path::{Path, PathBuf};
use std::{fs, io};

use bsp_store::atomic::write_json;
use serde::{Deserialize, Serialize};

use crate::history::LOADING;
use crate::league::Seen;

/// Arena, as the game names it.
pub const ARENA: &str = "CHERRY";
/// How far two readings of one match's start may lie apart, in milliseconds: a match whose API
/// went silent and came back is the same match.
const SAME_START: i64 = 60_000;
/// How long after a match's end a clip of it may still be saved, in milliseconds.
const AFTER: i64 = 60_000;
/// How old the file of a running match may be, in milliseconds.
const REWRITE: i64 = 60_000;

/// One match. Times are milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub started: i64,
    /// When it was last seen running.
    pub ended: i64,
    pub champion: String,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub mode: String,
    /// The game's own time when it was last seen.
    #[serde(default)]
    pub seconds: i64,
    #[serde(default)]
    pub won: Option<bool>,
    /// The team's place in Arena, from 1.
    #[serde(default)]
    pub place: Option<u32>,
    /// Whether the client's history told it: only that knows a remake and the place in Arena.
    #[serde(default)]
    pub confirmed: bool,
    /// The champion's id, which names its picture ([`crate::portraits`]); the history tells it.
    #[serde(default)]
    pub champion_id: Option<i64>,
    /// The client's numbers of the match and of the player in it: they name its kills
    /// ([`crate::feeds`]); the history tells them.
    #[serde(default)]
    pub game: Option<(i64, i64)>,
    /// The queue it was played in, by Riot's number ([`crate::words::queue`]); the history tells it.
    #[serde(default)]
    pub queue: Option<i64>,
}

/// The matches, in the order they were played.
pub struct Matches {
    folder: PathBuf,
    list: Vec<Match>,
    /// The end the last match's file holds.
    written: i64,
}

impl Matches {
    /// The matches kept in `folder`; a file that does not read is left alone and skipped.
    pub fn open(folder: PathBuf) -> Self {
        let files = fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut list: Vec<Match> = files
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            // A match's file is named by its start; the folder holds the add-on's own files too.
            .filter(|path| {
                path.file_stem().is_some_and(|name| {
                    name.to_str().is_some_and(|name| name.parse::<i64>().is_ok())
                })
            })
            .filter_map(|path| read(&path))
            .collect();
        list.sort_by_key(|found| found.started);
        let written = list.last().map_or(0, |last| last.ended);
        Self { folder, list, written }
    }

    /// Where the matches are kept.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Takes what a round saw at `now`, and writes the match when its facts changed, or a minute
    /// after the last write so that a crash costs little.
    pub fn see(&mut self, seen: &Seen, now: i64) -> io::Result<()> {
        #[expect(clippy::cast_possible_truncation, reason = "a match's length fits")]
        let millis = (seen.game_time * 1000.0) as i64;
        let mut found = Match {
            started: now - millis,
            ended: now,
            champion: seen.champion.clone(),
            kills: seen.kills,
            deaths: seen.deaths,
            assists: seen.assists,
            mode: seen.mode.clone(),
            seconds: millis / 1000,
            won: seen.won,
            place: None,
            confirmed: false,
            champion_id: None,
            game: None,
            queue: None,
        };
        let last = self.list.pop_if(|last| {
            // The game's time stands still in a pause, which moves the start it gives.
            let goes_on = now - last.ended <= SAME_START && found.seconds >= last.seconds;
            let is_same_start = (last.started - found.started).abs() <= SAME_START;
            last.champion == found.champion && (goes_on || is_same_start)
        });
        if let Some(last) = &last {
            found.started = last.started;
            found.won = found.won.or(last.won);
            found.place = last.place;
        }
        let is_same =
            last.is_some_and(|last| Match { ended: now, seconds: found.seconds, ..last } == found);
        self.list.push(found);
        if is_same && now - self.written < REWRITE { Ok(()) } else { self.close() }
    }

    /// Writes the last match as it was last seen.
    pub fn close(&mut self) -> io::Result<()> {
        let Some(last) = self.list.last() else {
            return Ok(());
        };
        self.write(last)?;
        self.written = last.ended;
        Ok(())
    }

    fn write(&self, found: &Match) -> io::Result<()> {
        write_json(&self.folder.join(format!("{}.json", found.started)), found)
    }

    /// Takes the finished matches of the client's history, the oldest first: each completes the
    /// match seen on this PC, or is new. All are taken; the first that was not written is said.
    pub fn join(&mut self, history: Vec<Match>) -> io::Result<()> {
        let mut result = Ok(());
        for mut found in history {
            let created = found.started;
            let known = self
                .list
                .iter_mut()
                .find(|known| (created..=created + LOADING).contains(&known.started));
            let Some(known) = known else {
                result = result.and(self.write(&found));
                self.list.push(found);
                self.list.sort_by_key(|found| found.started);
                continue;
            };
            if known.started > created {
                // Its start was seen, so its end is known without the loading screen's slack.
                found.started = known.started;
                found.ended = known.ended.max(known.started + found.seconds * 1000);
            }
            if *known != found {
                *known = found.clone();
                result = result.and(self.write(&found));
            }
        }
        result
    }

    /// Whether the last match ended less than an hour before `now` and the client's history has
    /// not told yet how.
    pub fn misses_result(&self, now: i64) -> bool {
        self.list.last().is_some_and(|last| !last.confirmed && now - last.ended < 60 * 60_000)
    }

    /// The client's numbers of every match it told ([`Match::game`]).
    pub fn games(&self) -> Vec<(i64, i64)> {
        self.list.iter().filter_map(|found| found.game).collect()
    }

    pub fn all(&self) -> &[Match] {
        &self.list
    }

    /// The match a clip saved at `created` is from.
    pub fn of_clip(&self, created: i64) -> Option<&Match> {
        self.list.iter().rev().find(|found| found.holds(created))
    }
}

impl Match {
    /// Whether a clip saved at `created` is from this match.
    pub fn holds(&self, created: i64) -> bool {
        (self.started..=self.ended + AFTER).contains(&created)
    }
}

fn read(path: &Path) -> Option<Match> {
    let read = fs::read(path);
    match read.and_then(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::from)) {
        Ok(found) => Some(found),
        Err(e) => {
            tracing::warn!("{} does not read: {e}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn seen(kills: u32, game_time: f64) -> Seen {
        Seen {
            champion: "Kha'Zix".to_owned(),
            kills,
            deaths: 1,
            assists: 2,
            mode: "KIWI".to_owned(),
            game_time,
            won: None,
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("bsp-matches-{}-{name}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        folder
    }

    #[test]
    fn a_match_survives_a_restart_with_its_last_score() {
        let folder = folder("restart");
        let mut matches = Matches::open(folder.clone());
        matches.see(&seen(1, 60.0), 10 * MIN).unwrap();
        matches.see(&Seen { won: Some(true), ..seen(4, 120.0) }, 11 * MIN).unwrap();
        matches.close().unwrap();
        let again = Matches::open(folder.clone());
        let found = again.of_clip(10 * MIN).expect("the clip's match");
        assert_eq!((found.kills, found.won), (4, Some(true)));
        assert_eq!((found.started, found.ended), (9 * MIN, 11 * MIN));
        assert_eq!(again.list.len(), 1, "one match, not one per round");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_clip_belongs_to_the_match_it_was_saved_in() {
        let folder = folder("clip");
        let mut matches = Matches::open(folder.clone());
        matches.see(&seen(1, 0.0), 10 * MIN).unwrap();
        matches.see(&seen(2, 600.0), 20 * MIN).unwrap();
        matches.see(&seen(7, 0.0), 25 * MIN).unwrap();
        matches.see(&seen(7, 60.0), 26 * MIN).unwrap();
        let kills = |at: i64| matches.of_clip(at).map(|found| found.kills);
        assert_eq!(kills(9 * MIN), None, "before the first match");
        assert_eq!(kills(15 * MIN), Some(2));
        assert_eq!(kills(20 * MIN + 30_000), Some(2), "saved just after the end");
        assert_eq!(kills(23 * MIN), None, "between two matches");
        assert_eq!(kills(25 * MIN + 1), Some(7));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_file_does_not_hide_the_others() {
        let folder = folder("broken");
        let mut matches = Matches::open(folder.clone());
        matches.see(&seen(3, 0.0), 10 * MIN).unwrap();
        std::fs::write(folder.join("0.json"), "{").unwrap();
        assert_eq!(Matches::open(folder.clone()).of_clip(10 * MIN).map(|m| m.kills), Some(3));
        assert!(folder.join("0.json").exists(), "left for the user");
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn finished(started: i64, kills: u32, place: Option<u32>) -> Match {
        Match {
            started,
            ended: started + 13 * MIN,
            champion: "Kha'Zix".to_owned(),
            kills,
            deaths: 3,
            assists: 4,
            mode: "CHERRY".to_owned(),
            seconds: 600,
            won: Some(true),
            place,
            confirmed: true,
            champion_id: Some(121),
            game: None,
            queue: None,
        }
    }

    #[test]
    fn the_history_completes_a_seen_match_and_adds_the_others() {
        let folder = folder("history");
        let mut matches = Matches::open(folder.clone());
        // Created at 58, loaded until 60, last seen at 69 with four kills.
        matches.see(&seen(4, 0.0), 60 * MIN).unwrap();
        matches.see(&seen(4, 540.0), 69 * MIN).unwrap();
        assert!(matches.misses_result(70 * MIN));
        let history = vec![finished(20 * MIN, 9, Some(1)), finished(58 * MIN, 5, Some(3))];
        matches.join(history.clone()).unwrap();
        matches.join(history).unwrap();
        assert!(!matches.misses_result(70 * MIN));
        let again = Matches::open(folder.clone());
        assert_eq!(again.list.len(), 2, "one seen and one new, also when asked twice");
        let clip = again.of_clip(65 * MIN).unwrap();
        assert_eq!((clip.started, clip.kills, clip.place), (60 * MIN, 5, Some(3)));
        assert_eq!(again.of_clip(25 * MIN).unwrap().place, Some(1));
        // A file from before the queue was kept gets it the next time the history tells the match.
        let mut told = finished(20 * MIN, 9, Some(1));
        told.queue = Some(420);
        matches.join(vec![told]).unwrap();
        let again = Matches::open(folder.clone());
        assert_eq!(again.of_clip(25 * MIN).unwrap().queue, Some(420));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_remake_before_a_match_does_not_take_its_place() {
        let folder = folder("remake");
        let mut matches = Matches::open(folder.clone());
        matches.see(&seen(4, 0.0), 60 * MIN).unwrap();
        let mut remake = finished(52 * MIN, 0, None);
        remake.seconds = 180;
        matches.join(vec![remake, finished(58 * MIN, 5, None)]).unwrap();
        assert_eq!(matches.of_clip(61 * MIN).map(|found| found.kills), Some(5));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_seen_defeat_waits_for_the_history_which_knows_a_remake() {
        let folder = folder("confirm");
        let mut matches = Matches::open(folder.clone());
        matches.see(&Seen { won: Some(false), ..seen(0, 180.0) }, 60 * MIN).unwrap();
        assert!(matches.misses_result(61 * MIN), "the game's own word is not the last one");
        let mut remake = Match { won: None, ..finished(56 * MIN, 0, None) };
        remake.mode = "CLASSIC".to_owned();
        matches.join(vec![remake]).unwrap();
        assert_eq!(matches.of_clip(59 * MIN).unwrap().won, None);
        assert!(!matches.misses_result(61 * MIN));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_long_pause_does_not_split_a_match() {
        let folder = folder("pause");
        let mut matches = Matches::open(folder.clone());
        matches.see(&seen(1, 600.0), 20 * MIN).unwrap();
        for minute in 21..=25 {
            matches.see(&seen(1, 600.0), minute * MIN).unwrap();
        }
        matches.see(&seen(2, 601.0), 25 * MIN + 1000).unwrap();
        assert_eq!(matches.list.len(), 1);
        matches.see(&seen(0, 0.0), 26 * MIN).unwrap();
        assert_eq!(matches.list.len(), 2, "the next match begins at nought");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_match_that_cannot_be_written_does_not_drop_the_next() {
        let folder = folder("unwritten");
        std::fs::create_dir_all(folder.join(format!("{}.json", 20 * MIN))).unwrap();
        let mut matches = Matches::open(folder.clone());
        let history = vec![finished(20 * MIN, 9, Some(1)), finished(58 * MIN, 5, Some(3))];
        assert!(matches.join(history).is_err(), "said, for the log");
        assert_eq!(matches.of_clip(60 * MIN).map(|found| found.kills), Some(5));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
