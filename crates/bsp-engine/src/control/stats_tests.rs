//! Stats-files events on the control thread (rule `testing`, engine level): a
//! KovaaK's highscore saves an auto clip of its whole run, named by its scenario and score and
//! filed under its scenario, as a manual clip of a run without a highscore is, and an Aim Lab
//! highscore, whose file is written seconds after the run's end, saves the same clip around the
//! run's own end, through the real control and disk paths (the harness of `detect_tests`). The
//! updates come as the stats thread's sink sends them, `ControlMessage::Stats` stamped on
//! arrival; the watch runs on a folder of the test's own, never the user's stats folder.

use std::path::Path;

use bsp_events::stats_files::{Highscore, Run, StatsPlace, StatsThread, StatsUpdate};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::EventSource;
use bsp_model::time::WallTime;
use bsp_testkit::Watchdog;

use super::detect_tests::{Harness, at, markers, near, settings};
use super::*;
use crate::stats_files::Arrival;

const KOVAAKS: &str = "kovaaks";
const TITLE: &str = "VT FlyTS Advanced S5 - 541";
const AIMLAB: &str = "aimlab";
const TASK_TITLE: &str = "VT MiniTS VALORANT - 123";

fn kovaaks() -> GameId {
    GameId::new(KOVAAKS)
}

/// The harness clock's wall time at `secs` (`detect_tests::Harness`).
fn wall(secs: i64) -> WallTime {
    WallTime::from_unix_millis(1_762_500_000_000 + secs * 1000)
}

/// The stats thread's sink delivered `update` at `secs`.
pub(super) fn post(harness: &mut Harness, update: StatsUpdate, secs: i64) {
    harness.run_to(at(secs));
    let arrival = Arrival { at: at(secs), wall: wall(secs) };
    harness.control.handle(ControlMessage::Stats(Box::new(update), arrival));
}

/// The facets of a run of `scenario`, as its file states them and a sidecar holds them.
fn filed(scenario: &str) -> Vec<Facet> {
    vec![Facet { kind: FacetKind::Scenario, value: scenario.to_owned() }]
}

/// A KovaaK's run that ended at `ended` seconds.
pub(super) fn highscore(ended: i64) -> StatsUpdate {
    let highscore = Highscore {
        run: TimeSpan::from_secs(60),
        title: TITLE.to_owned(),
        ended: wall(ended),
        facets: filed("VT FlyTS Advanced S5"),
    };
    StatsUpdate::Highscore(kovaaks(), highscore)
}

/// Watches a folder of the test's own for the run of `game`, as `stats::follow` does for the
/// user's.
pub(super) fn watch(harness: &mut Harness, game: &str, folder: &Path) {
    let game = bsp_games::by_id(&GameId::new(game)).expect("the game is registered");
    let start = |game: &'static bsp_integration::Game, def| {
        let place = StatsPlace { folder: folder.to_path_buf(), history: None };
        StatsThread::start(game.game_id(), def, place, |_| {}).map_err(|e| e.to_string())
    };
    harness.control.stats.follow(&[game], at(0), start, |what, why| panic!("{what}: {why}"));
}

#[test]
fn a_highscore_saves_its_whole_run_named_by_its_scenario_and_score() {
    let _watchdog = Watchdog::new("stats auto clips", Duration::from_secs(60));
    let folder = std::env::temp_dir().join(format!("bsp-engine-stats-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut harness = Harness::new("stats", KOVAAKS, settings());
    // Before the watch runs for the session, an update is no event.
    post(&mut harness, highscore(9), 10);
    assert_eq!(
        harness.control.holder_run().events.within(at(0), at(150)).count(),
        0,
        "not watched yet"
    );

    watch(&mut harness, KOVAAKS, &folder);
    post(&mut harness, StatsUpdate::Watching(kovaaks()), 20);
    // The run ended at 99 s; its file was read a second later.
    post(&mut harness, highscore(99), 100);
    // The next run, 119 s to 139 s, beat nothing; the user saves its last 20 s by hand.
    let worse = Run {
        title: "Popcorn - 12".to_owned(),
        best: 20.0,
        length: TimeSpan::from_secs(20),
        ended: wall(139),
        facets: filed("Popcorn"),
    };
    post(&mut harness, StatsUpdate::Run(kovaaks(), worse), 140);
    clips::save_manual(&mut harness.control, Some(TimeSpan::from_secs(20)), at(140)).unwrap();
    harness.run_to(at(200));
    let manual = harness.clips(ClipKind::Manual, 1);
    assert_eq!(manual[0].facets, filed("Popcorn"), "the run the manual clip shows");
    assert_eq!(manual[0].title, None, "no highscore names it");
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].facets, filed("VT FlyTS Advanced S5"), "the highscore's run");
    // 5 s before the run's start (39 s), 6 s after its end: 34 s to 105 s.
    assert!(near(clips[0].duration, TimeSpan::from_secs(71)), "{}", clips[0].duration);
    let api = EventSource::GameApi;
    assert_eq!(markers(&clips[0]), [("highscore", TimeSpan::from_secs(65), api)]);
    assert_eq!(clips[0].markers[0].lead, TimeSpan::from_secs(60), "the run");
    assert_eq!(clips[0].title.as_deref(), Some(TITLE));
    let names: Vec<String> = harness
        .saved()
        .iter()
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .collect();
    assert!(names.iter().all(|name| name.contains(TITLE)), "{names:?}");

    harness.control.stats.stop();
    harness.end();
    std::fs::remove_dir_all(folder).unwrap();
}

/// A highscore whose run started before the replay buffer did (the recorder started in the middle
/// of the run) makes no clip and no failure; the next run, which the buffer holds from its start,
/// makes its clip.
#[test]
fn a_highscore_whose_run_started_before_the_replay_buffer_makes_no_clip() {
    let _watchdog = Watchdog::new("stats late buffer", Duration::from_secs(60));
    let folder = std::env::temp_dir().join(format!("bsp-engine-stats-late-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut harness = Harness::session("stats-late", KOVAAKS, settings());
    harness.stream_from(50);
    watch(&mut harness, KOVAAKS, &folder);
    post(&mut harness, StatsUpdate::Watching(kovaaks()), 51);
    // The first run started at 39 s, before the buffer's first frame at 50 s.
    post(&mut harness, highscore(99), 100);
    // The second started at 120 s.
    post(&mut harness, highscore(180), 181);
    harness.run_to(at(250));
    let clips = harness.auto_clips(1);
    assert_eq!((clips.len(), harness.saved().len()), (1, 1), "only the second run's clip");
    assert!(near(clips[0].duration, TimeSpan::from_secs(71)), "{}", clips[0].duration);
    assert!(harness.failures().is_empty(), "a skipped run is no failure");

    harness.control.stats.stop();
    harness.end();
    std::fs::remove_dir_all(folder).unwrap();
}

/// An Aim Lab highscore: the game writes the run's file seconds after the run ended, so
/// the update arrives late with the run's own end. The clip still runs from 5 s before the run's
/// start to 6 s after its end, named by its task and score and filed under its task; a history
/// that did not answer before it is no failure and no event.
#[test]
fn an_aim_lab_highscore_saves_the_run_that_ended_before_its_file_was_written() {
    let _watchdog = Watchdog::new("stats aim lab", Duration::from_secs(60));
    let folder =
        std::env::temp_dir().join(format!("bsp-engine-stats-aimlab-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let aimlab = GameId::new(AIMLAB);
    let mut harness = Harness::new("stats-aimlab", AIMLAB, settings());
    watch(&mut harness, AIMLAB, &folder);
    post(&mut harness, StatsUpdate::Watching(aimlab.clone()), 20);
    // The run ended at 99 s; its file was written and read 4 s later.
    let unread = StatsUpdate::HistoryUnread(aimlab.clone(), "the database is locked".to_owned());
    post(&mut harness, unread, 103);
    assert_eq!(
        harness.control.holder_run().events.within(at(0), at(150)).count(),
        0,
        "no event of its own"
    );
    let highscore = Highscore {
        run: TimeSpan::from_secs(60),
        title: TASK_TITLE.to_owned(),
        ended: wall(99),
        facets: filed("VT MiniTS VALORANT"),
    };
    post(&mut harness, StatsUpdate::Highscore(aimlab, highscore), 103);
    harness.run_to(at(200));
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].game_name, "Aimlabs");
    assert_eq!(clips[0].facets, filed("VT MiniTS VALORANT"));
    // 5 s before the run's start (39 s), 6 s after its end (99 s): 34 s to 105 s.
    assert!(near(clips[0].duration, TimeSpan::from_secs(71)), "{}", clips[0].duration);
    let marker = ("highscore", TimeSpan::from_secs(65), EventSource::GameApi);
    assert_eq!(markers(&clips[0]), [marker]);
    assert_eq!(clips[0].markers[0].lead, TimeSpan::from_secs(60), "the run");
    assert_eq!(clips[0].title.as_deref(), Some(TASK_TITLE));
    let saved = harness.saved();
    let name = saved[0].file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    assert!(name.starts_with("Aimlabs ") && name.ends_with(TASK_TITLE), "{name}");
    assert!(harness.failures().is_empty(), "an unread history is a log line, no failure");

    harness.control.stats.stop();
    harness.end();
    std::fs::remove_dir_all(folder).unwrap();
}
