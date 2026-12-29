//! Must-tests of the watcher (rule `testing`, pure domain logic) with two made-up games. The
//! first names its run files by their series, `<series>#<n>.run`, and each holds its score and a
//! line end once written. The second names them by a number, `<n>.play`, and each holds
//! `<series> <score>` or `<series> <score> <ended>` (the run's end in Unix milliseconds) and a
//! line end, `quit` for a run the player did not finish; its folder keeps only its latest runs,
//! so it has a history. A run's one facet is its series as a scenario.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_integration::{Code, Game, Native, StatsReader};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::TimeSpan;

use super::*;

static DEF: Game = Game {
    code: Code { stats: Some(StatsReader { series_prefix, read }), ..Code::NONE },
    ..Game::listed("named", "Named", &[], None)
};

/// It has a history; its names tell no series.
static PLAYS: Game = Game {
    code: Code {
        stats: Some(StatsReader { series_prefix: play_prefix, read: read_play }),
        ..Code::NONE
    },
    ..Game::listed("plays", "Plays", &[], None)
};

fn watcher(game: &'static Game) -> Watcher {
    Watcher::new(Arc::new(Native::new(game)), std::ptr::eq(game, &raw const PLAYS))
}

fn series_prefix(name: &str) -> Option<&str> {
    let end = name.strip_suffix(".run")?.find('#')?;
    Some(&name[..=end])
}

fn read(name: &str, text: &str) -> Result<StatsRun, StatsError> {
    let Some(score) = text.strip_suffix('\n') else { return Err(StatsError::Incomplete) };
    let score: f64 = score.parse().map_err(|_| StatsError::Malformed("no score".to_owned()))?;
    let series = name.split('#').next().unwrap_or_default();
    Ok(run_of(series, score, format!("{} {score}", name.trim_end_matches(".run")), None))
}

fn play_prefix(name: &str) -> Option<&str> {
    name.strip_suffix(".play").map(|_| "")
}

fn read_play(_: &str, text: &str) -> Result<StatsRun, StatsError> {
    let Some(line) = text.strip_suffix('\n') else { return Err(StatsError::Incomplete) };
    if line == "quit" {
        return Err(StatsError::Unfinished);
    }
    let mut words = line.split(' ');
    let (series, score) = (words.next().unwrap_or_default(), words.next());
    let malformed = || StatsError::Malformed("no score".to_owned());
    let score: f64 = score.and_then(|score| score.parse().ok()).ok_or_else(malformed)?;
    let ended = words.next().and_then(|ended| ended.parse().ok()).map(WallTime::from_unix_millis);
    Ok(run_of(series, score, format!("{series} {score}"), ended))
}

fn run_of(series: &str, score: f64, title: String, ended: Option<WallTime>) -> StatsRun {
    StatsRun {
        series: series.to_owned(),
        score,
        length: TimeSpan::from_secs(60),
        ended,
        title,
        facets: scenario_of(series),
        history: vec![HistoryValue::Text(series.to_owned())],
    }
}

/// The facets of a run of `series`, or of the run titled `series ...`: what stands before its
/// `#` or its space.
fn scenario_of(series: &str) -> Vec<Facet> {
    let series = series.split(['#', ' ']).next().unwrap_or_default();
    Facet::new(FacetKind::Scenario, series).into_iter().collect()
}

/// The folder and the history: each file's text and last write and how often each was read; the
/// history's best per series, or why it does not answer, and what it was asked.
#[derive(Default)]
struct Folder {
    files: HashMap<String, (String, i64)>,
    reads: HashMap<String, u32>,
    recorded: HashMap<String, f64>,
    history_down: Option<String>,
    asked: Vec<String>,
    /// The scan stops once it asked this often; `None` never.
    stop_after: Option<u32>,
    stop_asked: u32,
}

impl Reads for Folder {
    fn file(&mut self, name: &str) -> io::Result<String> {
        *self.reads.entry(name.to_owned()).or_default() += 1;
        self.files.get(name).map(|(text, _)| text.clone()).ok_or(io::ErrorKind::NotFound.into())
    }

    fn history(&mut self, values: &[HistoryValue]) -> Result<Option<f64>, String> {
        let [HistoryValue::Text(series)] = values else { panic!("the run's values: {values:?}") };
        self.asked.push(series.clone());
        self.history_down.clone().map_or_else(|| Ok(self.recorded.get(series).copied()), Err)
    }

    fn stop(&mut self) -> bool {
        self.stop_asked += 1;
        self.stop_after.is_some_and(|after| self.stop_asked > after)
    }
}

impl Folder {
    fn write(&mut self, name: &str, text: &str, written: i64) {
        self.files.insert(name.to_owned(), (text.to_owned(), written));
    }

    /// Lists the folder and lets `watcher` scan it.
    fn scan(&mut self, watcher: &mut Watcher) -> Vec<Found> {
        let listing: Vec<Entry> = self
            .files
            .iter()
            .map(|(name, (_, written))| Entry {
                name: name.clone(),
                written: WallTime::from_unix_millis(*written),
            })
            .collect();
        watcher.scan(&listing, self)
    }

    fn read_count(&self, name: &str) -> u32 {
        self.reads.get(name).copied().unwrap_or(0)
    }
}

fn highscore(title: &str, ended: i64) -> Found {
    let ended = WallTime::from_unix_millis(ended);
    let (run, facets) = (TimeSpan::from_secs(60), scenario_of(title));
    Found::Highscore(Highscore { run, title: title.to_owned(), ended, facets })
}

fn run(title: &str, best: f64, ended: i64) -> Found {
    let ended = WallTime::from_unix_millis(ended);
    let (length, facets) = (TimeSpan::from_secs(60), scenario_of(title));
    Found::Run(Run { title: title.to_owned(), best, length, ended, facets })
}

/// The runs before the watch are history; a later run beats its series' best earlier run only
/// with a higher score, the first run of a series is a highscore, and a series' files
/// are read once.
#[test]
fn a_new_run_is_a_highscore_above_the_best_earlier_run_of_its_series_or_as_its_first() {
    let mut folder = Folder::default();
    folder.write("a#1.run", "10\n", 1);
    folder.write("a#2.run", "12\n", 2);
    folder.write("b#1.run", "50\n", 3);
    folder.write("notes.txt", "mine\n", 4);
    let mut watcher = watcher(&DEF);
    assert_eq!(folder.scan(&mut watcher), [], "the baseline");
    assert!(folder.reads.is_empty(), "the baseline reads nothing");

    folder.write("a#3.run", "12\n", 10);
    let as_good = [run("a#3 12", 12.0, 10)];
    assert_eq!(folder.scan(&mut watcher), as_good, "as good as the best is no highscore");
    folder.write("a#4.run", "12.5\n", 20);
    assert_eq!(folder.scan(&mut watcher), [highscore("a#4 12.5", 20)]);
    folder.write("c#1.run", "1\n", 30);
    assert_eq!(folder.scan(&mut watcher), [highscore("c#1 1", 30)], "the first run of a series");
    folder.write("c#2.run", "0.5\n", 40);
    folder.write("a#5.run", "13\n", 41);
    let both = [run("c#2 0.5", 1.0, 40), highscore("a#5 13", 41)];
    assert_eq!(folder.scan(&mut watcher), both, "oldest first, below the first run's best");
    assert_eq!(folder.scan(&mut watcher), [], "nothing new");

    let read = |name: &str| folder.read_count(name);
    assert_eq!((read("a#1.run"), read("a#2.run"), read("a#5.run")), (1, 1, 1));
    assert_eq!((read("b#1.run"), read("notes.txt")), (0, 0), "another series, no run file");
    assert!(folder.asked.is_empty(), "a game without a history asks none");
}

/// A series whose earlier runs all fail to read has no best, so its new run is a highscore.
#[test]
fn a_run_whose_earlier_runs_do_not_read_is_a_highscore() {
    let mut folder = Folder::default();
    folder.write("a#1.run", "ten\n", 1);
    let mut watcher = watcher(&DEF);
    folder.scan(&mut watcher);
    folder.write("a#2.run", "3\n", 10);
    assert_eq!(folder.scan(&mut watcher), [highscore("a#2 3", 10)]);
    assert_eq!(folder.reads.get("a#1.run"), Some(&1), "the earlier run was tried");
}

/// A run file the game is still writing is read again at the next listing; one that never
/// completes and one that does not read are failures, and the watch goes on.
#[test]
fn a_file_being_written_is_read_again_and_a_broken_one_is_a_failure() {
    let mut folder = Folder::default();
    folder.write("a#1.run", "10\n", 1);
    let mut watcher = watcher(&DEF);
    folder.scan(&mut watcher);

    folder.write("a#2.run", "1", 10);
    assert_eq!(folder.scan(&mut watcher), []);
    assert!(watcher.has_pending());
    folder.write("a#2.run", "11\n", 10);
    assert_eq!(folder.scan(&mut watcher), [highscore("a#2 11", 10)]);
    assert!(!watcher.has_pending());

    folder.write("a#3.run", "1", 20);
    for _ in 1..TRIES {
        assert_eq!(folder.scan(&mut watcher), []);
    }
    let never = "a#3.run: never read in full: the stats file is not complete".to_owned();
    assert_eq!(folder.scan(&mut watcher), [Found::Failed(never)]);
    assert!(!watcher.has_pending(), "given up");

    folder.write("a#4.run", "eleven\n", 30);
    let malformed = "a#4.run: the stats file did not read: no score".to_owned();
    assert_eq!(folder.scan(&mut watcher), [Found::Failed(malformed)]);
    folder.write("a#5.run", "12\n", 40);
    assert_eq!(folder.scan(&mut watcher), [highscore("a#5 12", 40)], "the watch goes on");
}

/// A stop between two reads ends the scan before the next read, and a run whose history it
/// stopped is not judged: a part of its history is no best.
#[test]
fn a_stop_ends_the_scan_between_two_reads() {
    let mut folder = Folder::default();
    folder.write("a#1.run", "10\n", 1);
    let mut watcher = watcher(&DEF);
    folder.scan(&mut watcher);
    folder.write("a#2.run", "11\n", 10);
    folder.stop_after = Some(folder.stop_asked + 1);
    assert_eq!(folder.scan(&mut watcher), [], "the history stopped");
    assert_eq!(folder.reads.get("a#1.run"), None, "no read after the stop");
}

/// Where a file's name tells no series, the run's own series picks its earlier runs among every
/// run file of the folder, and the game's history counts beside them: a run is a highscore only
/// above the best of both, and each series asks the history once.
#[test]
fn a_series_read_from_the_files_is_judged_by_the_folder_and_the_history() {
    let mut folder = Folder::default();
    folder.write("1.play", "flick 30\n", 1);
    folder.write("2.play", "track 900\n", 2);
    folder.write("1.replay", "flick 999\n", 3);
    folder.recorded.insert("flick".to_owned(), 40.0);
    let mut watcher = watcher(&PLAYS);
    assert_eq!(folder.scan(&mut watcher), [], "the baseline");

    folder.write("3.play", "flick 35\n", 10);
    let below_history = [run("flick 35", 40.0, 10)];
    assert_eq!(folder.scan(&mut watcher), below_history, "above the folder's 30, below the 40");
    assert_eq!(folder.read_count("2.play"), 1, "every earlier run file is read for its series");
    assert_eq!(folder.read_count("1.replay"), 0, "no run file");
    folder.write("4.play", "flick 41\n", 20);
    assert_eq!(folder.scan(&mut watcher), [highscore("flick 41", 20)]);
    folder.write("5.play", "track 950\n", 30);
    let above_folder = [highscore("track 950", 30)];
    assert_eq!(folder.scan(&mut watcher), above_folder, "the history holds no run of track");
    folder.write("6.play", "switch 7\n", 40);
    assert_eq!(folder.scan(&mut watcher), [highscore("switch 7", 40)], "a first run");
    assert_eq!(folder.asked, ["flick", "track", "switch"], "once per series");
}

/// A history that does not answer is told before its run, and the run is judged by the folder's
/// earlier runs alone.
#[test]
fn a_history_that_does_not_answer_is_told_and_the_folder_judges_alone() {
    let mut folder = Folder::default();
    folder.write("1.play", "flick 30\n", 1);
    folder.recorded.insert("flick".to_owned(), 40.0);
    folder.history_down = Some("the database is locked".to_owned());
    let mut watcher = watcher(&PLAYS);
    folder.scan(&mut watcher);
    folder.write("2.play", "flick 35\n", 10);
    let unread = Found::HistoryUnread("the database is locked".to_owned());
    assert_eq!(folder.scan(&mut watcher), [unread, highscore("flick 35", 10)]);
    folder.write("3.play", "flick 20\n", 20);
    assert_eq!(folder.scan(&mut watcher), [run("flick 20", 35.0, 20)], "the series keeps its best");
}

/// A run ended when its file says so, never after the file's last write; a run the player did
/// not finish is no run and no failure; a stop before the history is asked leaves the run
/// unjudged.
#[test]
fn a_run_ends_when_its_file_says_and_an_unfinished_run_is_dropped() {
    let mut folder = Folder::default();
    let mut watcher = watcher(&PLAYS);
    folder.scan(&mut watcher);
    folder.write("1.play", "flick 30 6000\n", 10_000);
    assert_eq!(folder.scan(&mut watcher), [highscore("flick 30", 6_000)], "written 4 s later");
    folder.write("2.play", "flick 31 99000\n", 20_000);
    assert_eq!(folder.scan(&mut watcher), [highscore("flick 31", 20_000)], "a clock set back");
    folder.write("3.play", "quit\n", 30_000);
    assert_eq!(folder.scan(&mut watcher), []);
    assert!(!watcher.has_pending(), "not read again");

    folder.write("4.play", "track 5\n", 40_000);
    // The scan asks before the new file, before each of the three earlier files and before the
    // history; the last one stops it.
    folder.stop_after = Some(folder.stop_asked + 4);
    assert_eq!(folder.scan(&mut watcher), [], "stopped before the history");
    assert_eq!(folder.asked, ["flick"], "the history was not asked for track");
}

/// While the game's add-on is gone nothing is taken as seen, which is said once: the run written
/// meanwhile is judged when it is back, against its earlier runs.
#[test]
fn a_run_written_while_the_games_code_was_gone_is_judged_later() {
    struct Shaky(AtomicBool, Native);

    impl GameCode for Shaky {
        fn ask(&self, ask: GameAsk) -> GameAnswer {
            if self.0.load(Ordering::Relaxed) {
                return GameAnswer::Gone("it ended".to_owned());
            }
            self.1.ask(ask)
        }
    }

    let code = Arc::new(Shaky(AtomicBool::new(false), Native::new(&DEF)));
    let asked: Arc<dyn GameCode> = Arc::clone(&code) as _;
    let (mut folder, mut watcher) = (Folder::default(), Watcher::new(asked, false));
    folder.write("a#1.run", "5\n", 10);
    assert_eq!(folder.scan(&mut watcher), []);
    code.0.store(true, Ordering::Relaxed);
    folder.write("a#2.run", "7\n", 20);
    assert_eq!(folder.scan(&mut watcher), [Found::Failed("it ended".to_owned())]);
    assert_eq!(folder.scan(&mut watcher), [], "said once");
    assert!(watcher.has_pending(), "it is looked at again");
    code.0.store(false, Ordering::Relaxed);
    assert_eq!(folder.scan(&mut watcher), [highscore("a#2 7", 20)]);
    assert!(!watcher.has_pending());
}
