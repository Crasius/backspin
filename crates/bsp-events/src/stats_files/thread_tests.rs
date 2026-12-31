//! Tests of the stats thread on folders and a database of the test's own (rule `testing`,
//! platform and OS integration, kept cheap): a made-up game without a history, and Aim Lab with
//! its real reader and statement. The one test on the machine's own files is `local:` and ignored.

use std::sync::mpsc::{self, Receiver};

use bsp_integration::{Code, Game, Native, StatsError, StatsReader, StatsRoot, StatsRun};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::TimeSpan;
use bsp_sqlite::{Access, Database};

use super::*;
use crate::stats_files::{Highscore, Run, StatsRoots, find_stats};

static GAME: Game = Game {
    stats: Some(StatsDef {
        root: StatsRoot::SteamInstall("Game"),
        folder: &["stats"],
        series_word: "series",
        history: None,
        highscore: "highscore",
    }),
    code: Code { stats: Some(StatsReader { series_prefix, read }), ..Code::NONE },
    ..Game::listed("kovaaks", "Test", &[], None)
};

/// The definition and the code of `game`, as [`StatsThread::start`] takes them.
fn parts(game: &'static Game) -> (&'static StatsDef, Arc<dyn GameCode>) {
    (game.stats.as_ref().expect("a stats game"), Arc::new(Native::new(game)))
}

fn series_prefix(name: &str) -> Option<&str> {
    name.strip_suffix(".run").map(|_| "")
}

fn read(_: &str, text: &str) -> Result<StatsRun, StatsError> {
    let score = text.trim().parse().map_err(|_| StatsError::Incomplete)?;
    let (length, title) = (TimeSpan::from_secs(60), format!("{score}"));
    let series = "run".to_owned();
    let (ended, facets, history) = (None, Vec::new(), Vec::new());
    Ok(StatsRun { series, score, length, ended, title, facets, history })
}

/// A fresh, empty folder for one test; removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bsp-events-{}-{name}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _left_for_the_os = fs::remove_dir_all(&self.0);
    }
}

fn next(updates: &Receiver<StatsUpdate>) -> StatsUpdate {
    updates.recv().expect("the thread runs")
}

/// Puts the run file `name` with `score` into `folder`, whole and last written `after` the file
/// `earlier`: made beside the folder, then moved in; returns that write. Why not written in place: the watcher
/// tells a new file by the millisecond of its write (module `watcher`, New), and the test
/// writes its next run as soon as the thread reported the one before, which can be the same
/// millisecond; such a file is never new. A game's runs lie seconds apart. The move is also
/// the one signal the thread gets of the file, which is what once let it sleep over a run
/// (module doc, Wakes).
fn put(folder: &Path, name: &str, score: u32, earlier: &Path, after: Duration) -> WallTime {
    let written = fs::metadata(earlier).unwrap().modified().unwrap() + after;
    let made = folder.with_file_name(name);
    fs::write(&made, format!("{score}\n")).unwrap();
    File::options().write(true).open(&made).unwrap().set_modified(written).unwrap();
    fs::rename(&made, folder.join(name)).unwrap();
    wall(written)
}

/// The thread watches a real folder: a folder that is not there yet is one failure, the
/// runs there when it first reads are history, a better run written later is a highscore
/// with its file's write time, a worse one a run with the best it did not beat and its own
/// write time, and the join returns with the counters.
#[test]
fn the_thread_reports_the_runs_written_into_its_folder() {
    let dir = TempDir::new("stats-thread");
    let folder = dir.0.join("stats");
    let game = GameId::new("kovaaks");
    let (sink, updates) = mpsc::channel();
    let place = StatsPlace { folder: folder.clone(), history: None };
    // Advance the one retry for the missing folder when the move completes. The two
    // later moves must wake the thread through Windows, without another timer tick.
    let (ready, moved) = mpsc::channel();
    let thread = StatsThread::start_with_retry(
        game.clone(),
        parts(&GAME),
        place,
        (|| (), move |update, _: Option<&()>| sink.send(update).unwrap()),
        move || {
            moved.recv().expect("only the missing folder needs a retry");
            Duration::ZERO
        },
    )
    .unwrap();
    assert!(matches!(next(&updates), StatsUpdate::Failed(of, _) if of == game));

    // The folder appears with its history at once, so its first listing holds `1.run`.
    let made = dir.0.join("made");
    fs::create_dir(&made).unwrap();
    fs::write(made.join("1.run"), "10\n").unwrap();
    fs::rename(&made, &folder).unwrap();
    ready.send(()).unwrap();
    drop(ready);
    assert_eq!(next(&updates), StatsUpdate::Watching(game.clone()));
    let history = folder.join("1.run");
    let ended = put(&folder, "2.run", 11, &history, Duration::from_secs(1));
    let StatsUpdate::Highscore(of, highscore) = next(&updates) else { panic!("a highscore") };
    assert_eq!((&of, highscore.title.as_str(), highscore.ended), (&game, "11", ended));
    let worse = Run {
        title: "9".to_owned(),
        best: 11.0,
        length: TimeSpan::from_secs(60),
        ended: put(&folder, "3.run", 9, &history, Duration::from_secs(2)),
        facets: Vec::new(),
    };
    assert_eq!(next(&updates), StatsUpdate::Run(game, worse));

    let counts = thread.join();
    assert!(counts.runs == 2 && counts.highscores == 1, "{counts:?}");
    assert!(counts.listings >= 3 && counts.failures >= 1, "{counts:?}");
}

/// The table and the index of Aim Lab's database as the game writes them, with runs of the task
/// `Task.A` in mode 42: 118 and 123 points before the watched run, the watched run's own row
/// (125), a run that started after it (130), 999 points in another mode, and another task's run.
const KLUTCH: &str = r#"
    CREATE TABLE "TaskData"(
    "taskId" integer primary key autoincrement not null ,
    "klutchId" varchar(140) ,
    "createDate" datetime ,
    "taskName" varchar(140) ,
    "score" integer ,
    "mode" integer ,
    "aimlab_map" integer ,
    "aimlab_version" varchar(140) ,
    "weaponType" varchar(140) ,
    "weaponName" varchar(140) ,
    "performanceClass" varchar(140) ,
    "workshopId" varchar(140) ,
    "performance" varchar(140) ,
    "playId" varchar(140) ,
    "startedAt" datetime ,
    "endedAt" datetime ,
    "hasReplay" integer ,
    "weaponSkin" varchar(140) , appID text);
    CREATE INDEX idx_taskdata_taskname_createdate ON TaskData (taskName, createDate);
    INSERT INTO TaskData (taskName, score, mode, playId, startedAt, createDate) VALUES
        ('Task.A', 118, 42, 'play-1', '2026-05-11 20:40:00', '2026-05-11 20:41:00'),
        ('Task.A', 123, 42, 'play-2', '2026-05-11 20:45:46', '2026-05-11 20:46:46'),
        ('Task.A', 125, 42, 'play-3', '2026-05-11 20:47:35', '2026-05-11 20:48:35'),
        ('Task.A', 130, 42, 'play-9', '2026-05-12 09:00:00', '2026-05-12 09:01:00'),
        ('Task.A', 999, 10, NULL, NULL, '2025-03-14 18:16:19'),
        ('Task.B', 5000, 42, 'play-0', '2026-05-10 10:00:00', '2026-05-10 10:01:00');
"#;

/// 2026-05-11 20:47:35.540 UTC, the start of the run `play-3`.
const STARTED: i64 = 1_778_532_455_540;

/// A replay file of Aim Lab with what a run needs of it (`game-aimlab`, module `replay`).
fn replay(task: &str, score: u32, started: i64) -> String {
    let ended = started + 60_004;
    format!(
        r#"{{"endedAt": {ended}, "metaData": {{"taskCompleted": true}}, "modeId": 42,
        "score": {score}.0, "startedAt": {started}, "taskId": "{task}", "taskName": "{task}"}}"#
    )
}

/// Puts the replay file `name` with `text` into `folder` as [`put`] does a run file.
fn put_replay(folder: &Path, name: &str, text: &str, earlier: &Path, after: Duration) {
    let written = fs::metadata(earlier).unwrap().modified().unwrap() + after;
    let made = folder.with_file_name(name);
    fs::write(&made, text).unwrap();
    File::options().write(true).open(&made).unwrap().set_modified(written).unwrap();
    fs::rename(&made, folder.join(name)).unwrap();
}

/// Aim Lab through the real thread, its real reader and statement and a database of the
/// test's own in the game's layout: a run is judged against the earlier runs the
/// history holds, never against its own row, a later run, another mode or another task; it
/// ends when its file says, not when the file was written; a task the history does not know
/// is a first run; and without the database a run is told as unread and judged by the folder.
#[test]
fn an_aim_lab_run_is_judged_by_the_games_history() {
    let dir = TempDir::new("stats-aimlab");
    let game = bsp_games::crates::whole(&GameId::new("aimlab")).expect("Aim Lab is registered");
    let player = dir.0.join(r"Statespace\aimlab_tb\Users\FFFFFFFFFFFFFFFF");
    let folder = player.join("Replay");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(player.join("LocalDB")).unwrap();
    // The replay folder still holds one older run of the task, below the history's best.
    fs::write(folder.join("play-2.json"), replay("Task.A", 123, STARTED - 109_000)).unwrap();
    let roots = StatsRoots { steam: None, local_low: Some(dir.0.clone()) };
    let place = find_stats(game, &roots).unwrap();
    let database = place.history.clone().expect("Aim Lab has a history");
    Database::open(&database, Access::Write, Duration::ZERO).unwrap().run(KLUTCH).unwrap();

    let id = game.game_id();
    let (sink, updates) = mpsc::channel();
    let send = move |update, _: Option<&()>| sink.send(update).unwrap();
    let thread = StatsThread::start(id.clone(), parts(game), place, || (), send).unwrap();
    assert_eq!(next(&updates), StatsUpdate::Watching(id.clone()));
    let history = folder.join("play-2.json");
    let put_later = |name: &str, text: &str, secs| {
        put_replay(&folder, name, text, &history, Duration::from_secs(secs));
    };
    let facets = |task: &str| vec![Facet { kind: FacetKind::Scenario, value: task.to_owned() }];
    let run = TimeSpan::from_millis(60_004);
    let ended = |started: i64| WallTime::from_unix_millis(started + 60_004);

    put_later("play-3.json", &replay("Task.A", 125, STARTED), 1);
    let title = "Task.A - 125".to_owned();
    let best = Highscore { run, title, ended: ended(STARTED), facets: facets("Task.A") };
    assert_eq!(next(&updates), StatsUpdate::Highscore(id.clone(), best), "above 123");

    let started = STARTED + 120_000;
    put_later("play-4.json", &replay("Task.A", 124, started), 2);
    let title = "Task.A - 124".to_owned();
    let worse =
        Run { title, best: 125.0, length: run, ended: ended(started), facets: facets("Task.A") };
    assert_eq!(next(&updates), StatsUpdate::Run(id, worse));

    put_later("play-5.json", &replay("Task.B", 4000, started), 3);
    let StatsUpdate::Run(_, below) = next(&updates) else { panic!("below the history") };
    assert_eq!((below.title.as_str(), below.best), ("Task.B - 4000", 5000.0));
    put_later("play-6.json", &replay("Task.C", 7, started), 4);
    let StatsUpdate::Highscore(_, first) = next(&updates) else { panic!("a first run") };
    assert_eq!(first.title, "Task.C - 7");

    fs::remove_file(&database).unwrap();
    put_later("play-7.json", &replay("Task.D", 1, started), 5);
    let StatsUpdate::HistoryUnread(_, why) = next(&updates) else { panic!("no database") };
    assert!(why.contains("Klutch.bytes") && why.contains("SQLite error"), "{why}");
    let StatsUpdate::Highscore(_, alone) = next(&updates) else { panic!("by the folder") };
    assert_eq!(alone.title, "Task.D - 1");
    assert!(!database.exists(), "a question makes no database");

    let counts = thread.join();
    assert!(counts.runs == 5 && counts.highscores == 3, "{counts:?}");
    assert_eq!(counts.failures, 1, "the unread history: {counts:?}");
}

/// The machine's own Aim Lab files, read only (rule `testing`, RS-TEST-06): `BSP_LOCAL_LOCALLOW`
/// names the user's `AppData\LocalLow`. The latest five runs of the replay folder are judged as
/// the thread judges them when it started before them, with the real reads of the folder and of
/// the game's history, and printed; the database and its folder are afterwards as they were.
#[test]
#[ignore = "local: the machine's Aim Lab files (BSP_LOCAL_LOCALLOW)"]
fn local_the_latest_runs_of_the_owners_aim_lab_are_judged() {
    let local_low = std::env::var_os("BSP_LOCAL_LOCALLOW").expect("BSP_LOCAL_LOCALLOW is set");
    let game = bsp_games::crates::whole(&GameId::new("aimlab")).expect("Aim Lab is registered");
    let (def, code) = parts(game);
    let is_run = game.code.stats.unwrap().series_prefix;
    let roots = StatsRoots { steam: None, local_low: Some(PathBuf::from(local_low)) };
    let place = find_stats(game, &roots).unwrap();
    let database = place.history.clone().expect("Aim Lab has a history");
    let state = |database: &Path| {
        let meta = fs::metadata(database).unwrap();
        let mut beside: Vec<_> = fs::read_dir(database.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        beside.sort();
        (meta.len(), meta.modified().unwrap(), beside)
    };
    let before = state(&database);

    let mut listing = list(&place.folder).unwrap();
    listing.sort_by(|a, b| (a.written, &a.name).cmp(&(b.written, &b.name)));
    let runs: Vec<&Entry> = listing.iter().filter(|entry| is_run(&entry.name).is_some()).collect();
    let first_judged = runs[runs.len().saturating_sub(5)].written;
    let baseline: Vec<Entry> =
        listing.iter().filter(|entry| entry.written < first_judged).cloned().collect();
    let stop = Arc::new(StopSignal::new().unwrap());
    let mut disk = Disk { folder: place.folder, history: def.history.zip(place.history), stop };
    let mut watcher = Watcher::new(code, def.history.is_some());
    assert_eq!(watcher.scan(&baseline, &mut disk), [], "the baseline");
    let found = watcher.scan(&listing, &mut disk);
    println!("{} run files, {} judged:", runs.len(), found.len());
    for found in &found {
        match found {
            Found::Highscore(run) => println!("HIGHSCORE  {} ({})", run.title, run.run),
            Found::Run(run) => println!("no         {} (best earlier {})", run.title, run.best),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(found.len(), 5);
    assert_eq!(state(&database), before, "the database and its folder are untouched");
}
