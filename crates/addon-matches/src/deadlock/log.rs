//! Deadlock's own log, `console.log`, which the game writes with the launch option `-condebug`:
//! the number of each match and when it ran. A line starts with the local time, without a year.
//!
//! Only what is new since the last look is read; the game starts the file anew at every start.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use bsp_model::time::WallTime;

/// The bytes at the file's start that tell one file from the next (our own).
const HEAD: usize = 256;
/// The most bytes read in one look (our own; ten minutes of play write half a megabyte).
const MOST: u64 = 64 << 20;
const DAY: i64 = 86_400_000;

/// A match as the log tells it. Times are milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub id: i64,
    /// When the fight began, after the map was loaded.
    pub started: i64,
    /// `None` while it runs.
    pub ended: Option<i64>,
}

/// How far the log was read.
#[derive(Debug, Default)]
pub struct Log {
    head: Vec<u8>,
    read: u64,
    /// The match whose lobby is open.
    lobby: Option<i64>,
    seen: Vec<Seen>,
}

impl Log {
    /// Reads what `file` holds more than at the last look; every match it told since its start.
    /// `offset` is the minutes to add to UTC for the log's times.
    pub fn look(&mut self, file: &Path, offset: i32) -> io::Result<&[Seen]> {
        let mut log = File::open(file)?;
        let about = log.metadata()?;
        let mut head = Vec::new();
        log.by_ref().take(HEAD as u64).read_to_end(&mut head)?;
        if about.len() < self.read || !head.starts_with(&self.head) {
            *self = Self::default();
        }
        self.head = head;
        log.seek(SeekFrom::Start(self.read))?;
        let mut new = Vec::new();
        log.take(MOST).read_to_end(&mut new)?;
        // The last line may still be written.
        new.truncate(new.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1));
        self.read += new.len() as u64;
        let written = about.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        let written = i64::try_from(written.as_millis()).unwrap_or_default();
        for line in String::from_utf8_lossy(&new).lines() {
            self.line(line, written, offset);
        }
        Ok(&self.seen)
    }

    fn line(&mut self, line: &str, written: i64, offset: i32) {
        // "12/26 15:44:55 ".
        let Some((stamp, text)) = line.split_at_checked(15) else { return };
        let lobby = || text.strip_prefix("Lobby ")?.split_once(" for Match ")?.1.split_once(' ');
        let state = text.strip_prefix("OnGameStateChanged: ");
        let lobby = lobby();
        if state.is_none() && lobby.is_none() {
            return;
        }
        let Some(at) = time(stamp, written, offset) else { return };
        if let Some((id, what)) = lobby {
            if what == "created" {
                self.lobby = id.parse().ok();
            } else {
                self.end(at);
                self.lobby = None;
            }
        }
        match state.and_then(|state| state.split(' ').next()) {
            // The hideout between matches has the same states, but no lobby.
            Some("GameInProgress") => {
                let Some(id) = self.lobby else { return };
                match self.seen.iter_mut().find(|of| of.id == id) {
                    // The user came back to it.
                    Some(known) => known.ended = None,
                    None => self.seen.push(Seen { id, started: at, ended: None }),
                }
            }
            Some("PostGame") => self.end(at),
            _ => {}
        }
    }

    fn end(&mut self, at: i64) {
        if let Some(last) = self.seen.last_mut().filter(|last| Some(last.id) == self.lobby) {
            last.ended.get_or_insert(at);
        }
    }
}

/// "12/26 15:44:55 " as milliseconds since the Unix epoch, in the last year before `written`.
fn time(stamp: &str, written: i64, offset: i32) -> Option<i64> {
    let mut parts = stamp.trim_end().split(['/', ' ', ':']).map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (month, day, hour, minute, second) = (next()?, next()?, next()?, next()?, next()?);
    let year =
        i64::from(WallTime::from_unix_millis(written).with_offset_minutes(offset).to_civil().year);
    let at = |year| {
        let seconds = ((days(year, month, day) * 24 + hour) * 60 + minute) * 60 + second;
        seconds * 1000 - i64::from(offset) * 60_000
    };
    // A log over New Year's Eve.
    Some(if at(year) > written + DAY { at(year - 1) } else { at(year) })
}

/// The days from the Unix epoch to a date (Howard Hinnant's civil-to-days).
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Lines of a real log, with one hideout before and one after the match.
    const LINES: &str = "\
12/26 15:44:07 OnGameStateChanged: GameInProgress (7)
12/26 15:44:55 [SteamNetSockets] Received Steam datagram ticket for server. match_id=161
12/26 15:44:55 Lobby 174284533699944583 for Match 161 created
 VMDL Camera Pose Success! \"é\"
12/26 15:45:00 OnGameStateChanged: WaitingForPlayersToJoin (2)
12/26 15:45:12 OnGameStateChanged: GameInProgress (7)
";
    const END: &str = "\
12/26 15:54:31 OnGameStateChanged: PostGame (8)
12/26 15:54:31 Lobby 174284533699944583 for Match 161 destroyed
12/26 15:54:44 OnGameStateChanged: GameInProgress (7)
";
    /// 2026-12-26 15:45:12, four hours behind UTC.
    const START: i64 = 1_798_314_312_000;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bsp-deadlock-{}-{name}.log", std::process::id()))
    }

    #[test]
    fn a_time_is_of_the_last_year_it_fits() {
        assert_eq!(time("12/26 15:45:12 ", START, -240), Some(START));
        assert_eq!(time("12/31 23:59:59 ", 1_798_761_600_000 + 5_000, 0), Some(1_798_761_599_000));
        assert_eq!(time("[Client] CL:  x", START, 0), None);
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2024, 2, 29), 19_782);
    }

    #[test]
    fn a_match_is_told_while_it_runs_and_when_it_is_over() {
        let mut log = Log::default();
        let mut say = |lines: &str| {
            lines.lines().for_each(|line| log.line(line, START + 60_000, -240));
            log.seen.clone()
        };
        let mut seen = Seen { id: 161, started: START, ended: None };
        assert_eq!(say(LINES), [seen], "the hideout is no match");
        seen.ended = Some(START + 559_000);
        assert_eq!(say(END), [seen]);
    }

    #[test]
    fn a_match_the_user_comes_back_to_goes_on() {
        let mut log = Log::default();
        let back = LINES.lines().skip(2).map(|line| line.replace(" 15:4", " 15:5"));
        let lines = LINES.lines().chain(END.lines()).map(str::to_owned).chain(back);
        lines.for_each(|line| log.line(&line, START + 900_000, -240));
        assert_eq!(log.seen, [Seen { id: 161, started: START, ended: None }]);
    }

    #[test]
    fn only_new_lines_are_read_and_a_new_file_from_its_start() {
        let file = file("tail");
        let mut log = Log::default();
        let (first, half) = (LINES, "12/26 15:54:31 OnGameState");
        std::fs::write(&file, format!("{first}{half}")).unwrap();
        assert_eq!(log.look(&file, -240).unwrap().len(), 1);
        assert_eq!(log.read, first.len() as u64, "a line half written waits");
        std::fs::write(&file, format!("{first}{END}")).unwrap();
        assert!(log.look(&file, -240).unwrap()[0].ended.is_some());
        let next = LINES.replace("161", "162").replace("15:44:07", "16:44:07");
        std::fs::write(&file, format!("{next}{END}{END}")).unwrap();
        let seen: Vec<_> = log.look(&file, -240).unwrap().iter().map(|seen| seen.id).collect();
        assert_eq!(seen, [162], "the game started the file anew, and it is longer already");
        std::fs::remove_file(file).unwrap();
    }
}
