//! The tail thread on a file of the test's own with a tracker of the test's own (rule `testing`,
//! must-tests of the log source): the baseline at the start, live appends, a report query only
//! of a match that ended while the thread ran, a new file after a restart, the stop.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::vec::Drain;

use bsp_integration::{Code, Game, LogMatch, LogTracker, LogTrackerDef, Native};
use bsp_model::time::WallTime;
use serde::{Deserialize, Serialize};

use super::*;

/// `<millis> in`, `<millis> out`, `<millis> end`: a match entered, left, ended.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Lines {
    #[serde(skip)]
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
            mode: "ranked".to_owned(),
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
        self.ended.take().map(|ended| LogQuery::new(&ended))
    }
}

const LOG: LogDef = LogDef {
    root: LogRoot::LocalAppData,
    folder: &["Game", "Logs"],
    file: "Game.log",
    texts: &[" in", " out", " end"],
};

static GAME: Game = Game {
    log: Some(LOG),
    code: Code { log: Some(LogTrackerDef::of::<Lines>()), ..Code::NONE },
    ..Game::listed("test", "Test", &[], None)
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

fn next(updates: &Receiver<LogUpdate>) -> LogUpdate {
    updates.recv().expect("the thread runs")
}

fn at(fact: &LogFact) -> i64 {
    let at = match fact {
        LogFact::Match { at, .. } | LogFact::Round { at, .. } | LogFact::MatchEnded { at } => at,
    };
    at.as_unix_millis()
}

#[test]
fn the_tail_keeps_the_baseline_reads_appends_and_follows_a_new_file() {
    let dir = scratch("thread");
    let path = dir.join("Game.log");
    // Before the session: a match entered, ended and left, then the current one entered.
    append(&path, "header\n10 in\n20 end\n30 out\n40 in\n");
    let (sender, updates) = mpsc::channel();
    let game = GameId::new("test");
    let send = move |update| sender.send(update).unwrap();
    let code = Arc::new(Native::new(&GAME));
    let thread =
        LogTailThread::start_stepped((game.clone(), &LOG), code, path.clone(), send).unwrap();
    assert!(matches!(next(&updates), LogUpdate::Reading(ref g) if *g == game));
    let LogUpdate::Facts(_, baseline) = next(&updates) else { panic!("the baseline's facts") };
    let times: Vec<i64> = baseline.iter().map(at).collect();
    assert_eq!(times, [30, 40], "the left match leaves only that it was left; no query");

    append(&path, "50 end\n");
    thread.look();
    let LogUpdate::Facts(_, live) = next(&updates) else { panic!("the live facts") };
    assert_eq!(live, [LogFact::MatchEnded { at: WallTime::from_unix_millis(50) }]);
    let LogUpdate::Report(_, query) = next(&updates) else { panic!("the live match's query") };
    assert_eq!(query.get::<i64>(), Some(50));

    // The game starts again: a new file, read from its start by a new tracker.
    fs::rename(&path, dir.join("Game-backup-1.log")).unwrap();
    append(&path, "new header, longer than the old file was before\n60 in\n70 out\n");
    thread.look();
    let LogUpdate::Facts(_, fresh) = next(&updates) else { panic!("the new file's facts") };
    let times: Vec<i64> = fresh.iter().map(at).collect();
    assert_eq!(times, [60, 70], "live lines, nothing dropped");
    let counts = thread.join();
    assert_eq!((counts.files, counts.failures, counts.facts), (1, 0, 5));
    assert_eq!(counts.lines, 9);
    assert!(updates.recv().is_err(), "nothing after the stop");
    fs::remove_dir_all(dir).unwrap();
}

/// Its add-on ends and comes back in the middle of a match: what was written meanwhile is said then,
/// once, as live lines of the match the code still knows, its report's query too.
#[test]
fn lines_wait_for_code_that_ended() {
    /// The code of the game, which can be taken away and put back.
    struct Shaky(AtomicBool);

    impl GameCode for Shaky {
        fn ask(&self, ask: GameAsk) -> GameAnswer {
            if self.0.load(Ordering::SeqCst) {
                return GameAnswer::Gone("it ended".to_owned());
            }
            Native::new(&GAME).ask(ask)
        }
    }

    let dir = scratch("ended");
    let path = dir.join("Game.log");
    append(&path, "10 in\n20 end\n30 out\n40 in\n");
    let (sender, updates) = mpsc::channel();
    let send = move |update| sender.send(update).unwrap();
    let code = Arc::new(Shaky(AtomicBool::new(false)));
    let game = GameId::new("test");
    let asked: Arc<dyn GameCode> = Arc::clone(&code) as _;
    let thread = LogTailThread::start_stepped((game, &LOG), asked, path.clone(), send).unwrap();
    assert!(matches!(next(&updates), LogUpdate::Reading(_)));
    assert!(matches!(next(&updates), LogUpdate::Facts(..)));

    code.0.store(true, Ordering::SeqCst);
    append(&path, "50 end\n");
    thread.look();
    append(&path, "60 out\n70 in\n");
    thread.look();
    code.0.store(false, Ordering::SeqCst);
    thread.look();
    thread.look();
    let (mut times, mut query) = (Vec::new(), None);
    while times.len() < 3 || query.is_none() {
        match next(&updates) {
            LogUpdate::Facts(_, facts) => times.extend(facts.iter().map(at)),
            LogUpdate::Report(_, own) => query = own.get::<i64>(),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((times, query), (vec![50, 60, 70], Some(50)));
    assert_eq!(thread.join().failures, 0);
    fs::remove_dir_all(dir).unwrap();
}

/// The game's code gets the lines it looks for and every new file, and nothing of a look without
/// any; what they say has its place all the same, so a new file still ends the baseline.
#[test]
fn the_code_gets_only_the_lines_it_reads() {
    /// Counts the questions and keeps their lines.
    struct Heard(Mutex<Vec<Vec<LogLine>>>);

    impl GameCode for Heard {
        fn ask(&self, ask: GameAsk) -> GameAnswer {
            let GameAsk::Log { lines, .. } = &ask else { panic!("{ask:?}") };
            self.0.lock().unwrap().push(lines.clone());
            Native::new(&GAME).ask(ask)
        }
    }

    let dir = scratch("reads");
    let path = dir.join("Game.log");
    append(&path, "a header\n10 in\nsome noise\n20 end\n");
    let (sender, updates) = mpsc::channel();
    let send = move |update| sender.send(update).unwrap();
    let code = Arc::new(Heard(Mutex::default()));
    let asked: Arc<dyn GameCode> = Arc::clone(&code) as _;
    // It says when a look has read the file: the noise brings no update, and a file that gets another
    // name before is not read to its end.
    let (read, looks) = mpsc::channel();
    let arrive = move || read.send(()).unwrap();
    let own = (GameId::new("test"), LOG);
    let hands = (arrive, move |update, (): &()| send(update));
    let thread = LogTailThread::spawn(own, asked, path.clone(), hands, None).unwrap();
    assert!(matches!(next(&updates), LogUpdate::Reading(_)));
    assert!(matches!(next(&updates), LogUpdate::Facts(..)));
    looks.recv().unwrap();
    append(&path, "more noise\nand more\n");
    thread.look();
    looks.recv().unwrap();
    fs::rename(&path, dir.join("Game-backup-1.log")).unwrap();
    append(&path, "another header, longer than all that the old file held before\n60 out\n");
    thread.look();
    let LogUpdate::Facts(_, fresh) = next(&updates) else { panic!("the new file's facts") };
    assert_eq!(fresh.iter().map(at).collect::<Vec<_>>(), [60]);
    assert_eq!(thread.join().lines, 8, "all of them were read");

    let line = |text: &str| LogLine::Line(text.to_owned());
    let expected = [vec![line("10 in"), line("20 end")], vec![LogLine::NewFile, line("60 out")]];
    assert_eq!(*code.0.lock().unwrap(), expected);
    fs::remove_dir_all(dir).unwrap();
}
