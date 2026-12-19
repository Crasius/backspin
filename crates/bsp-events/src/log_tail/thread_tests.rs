//! The tail thread on a file of the test's own with a tracker of the test's own (rule `testing`,
//! must-tests of the log source): the baseline at the start, live appends, a report query only
//! of a match that ended while the thread ran, a new file after a restart, the stop.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::vec::Drain;

use bsp_integration::{LogMatch, LogTracker, LogTrackerDef};
use bsp_model::game::ModeDef;
use bsp_model::time::WallTime;

use super::*;

static MODE: ModeDef = ModeDef {
    key: "ranked",
    label: "Ranked",
    in_a_match: "Ranked",
    on_by_default: true,
    switch: true,
};

/// `<millis> in`, `<millis> out`, `<millis> end`: a match entered, left, ended.
#[derive(Debug, Default)]
struct Lines {
    out: Vec<LogFact>,
    ended: Option<i64>,
}

impl LogTracker for Lines {
    fn feed(&mut self, line: &str) -> Drain<'_, LogFact> {
        let (millis, word) = line.split_once(' ').unwrap_or_default();
        let at = WallTime::from_unix_millis(millis.parse().unwrap_or_default());
        let entered = LogMatch {
            started: at,
            key: Some(millis.to_owned()),
            mode: &MODE,
            mode_value: "ranked".to_owned(),
            facets: Vec::new(),
        };
        match word {
            "in" => self.out.push(LogFact::Match { at, current: Some(entered) }),
            "out" => self.out.push(LogFact::Match { at, current: None }),
            "end" => {
                self.ended = Some(at.as_unix_millis());
                self.out.push(LogFact::MatchEnded { at });
            }
            _ => {}
        }
        self.out.drain(..)
    }

    fn report_query(&mut self) -> Option<LogQuery> {
        self.ended.take().map(LogQuery::new)
    }
}

static DEF: LogDef = LogDef {
    root: LogRoot::LocalAppData,
    folder: &["Game", "Logs"],
    file: "Game.log",
    tracker: LogTrackerDef::of::<Lines>(),
};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bsp-events-log-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn append(path: &PathBuf, text: &str) {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
}

/// The next update, waiting a few looks at most.
fn next(updates: &Receiver<LogUpdate>) -> LogUpdate {
    updates.recv_timeout(Duration::from_secs(10)).expect("an update")
}

fn at(fact: &LogFact) -> i64 {
    let at = match fact {
        LogFact::Match { at, .. } | LogFact::Round { at, .. } | LogFact::MatchEnded { at } => at,
    };
    at.as_unix_millis()
}

#[test]
fn the_tail_keeps_the_baseline_reads_appends_and_follows_a_new_file() {
    let _watchdog = bsp_testkit::Watchdog::new("log tail thread", Duration::from_secs(60));
    let dir = scratch("thread");
    let path = dir.join("Game.log");
    // Before the session: a match entered, ended and left, then the current one entered.
    append(&path, "header\n10 in\n20 end\n30 out\n40 in\n");
    let (sender, updates) = mpsc::channel();
    let game = GameId::new("test");
    let send = move |update| sender.send(update).unwrap();
    let thread = LogTailThread::start(game.clone(), &DEF, path.clone(), send).unwrap();
    assert!(matches!(next(&updates), LogUpdate::Reading(ref g) if *g == game));
    let LogUpdate::Facts(_, baseline) = next(&updates) else { panic!("the baseline's facts") };
    let times: Vec<i64> = baseline.iter().map(at).collect();
    assert_eq!(times, [30, 40], "the left match leaves only that it was left; no query");

    append(&path, "50 end\n");
    let LogUpdate::Facts(_, live) = next(&updates) else { panic!("the live facts") };
    assert_eq!(live, [LogFact::MatchEnded { at: WallTime::from_unix_millis(50) }]);
    let LogUpdate::Report(_, query) = next(&updates) else { panic!("the live match's query") };
    assert_eq!(query.get::<i64>(), Some(&50));

    // The game starts again: a new file, read from its start by a new tracker.
    fs::rename(&path, dir.join("Game-backup-1.log")).unwrap();
    append(&path, "new header, longer than the old file was before\n60 in\n70 out\n");
    let LogUpdate::Facts(_, fresh) = next(&updates) else { panic!("the new file's facts") };
    let times: Vec<i64> = fresh.iter().map(at).collect();
    assert_eq!(times, [60, 70], "live lines, nothing dropped");
    let counts = thread.join();
    assert_eq!((counts.files, counts.failures, counts.facts), (1, 0, 5));
    assert_eq!(counts.lines, 9);
    assert!(updates.try_recv().is_err(), "nothing after the stop");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_path_lies_below_the_users_local_app_data() {
    let path = log_path(&DEF).unwrap();
    assert!(path.is_absolute());
    assert!(path.ends_with("Game\\Logs\\Game.log"), "{}", path.display());
}
