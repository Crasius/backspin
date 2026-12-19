//! Must-tests of the stats watch on the control thread (rule `testing`, pure domain logic) with
//! fake threads: no test reads the user's stats folder.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_events::stats_files::{Highscore, Run};
use bsp_model::clip::FacetKind;

use super::*;

fn kovaaks_id() -> GameId {
    GameId::new("kovaaks")
}

fn kovaaks() -> &'static Game {
    bsp_games::by_id(&kovaaks_id()).expect("a registered game")
}

fn profile(id: &str) -> GameProfile {
    bsp_games::catalog().by_id(&GameId::new(id)).expect("a catalog game").clone()
}

fn at(secs: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(secs)
}

/// A stats thread that only says when it was joined.
struct Fake {
    game: GameId,
    joined: Arc<AtomicBool>,
}

impl StatsWorker for Fake {
    fn game(&self) -> &GameId {
        &self.game
    }

    fn join(self) -> StatsCounts {
        self.joined.store(true, Ordering::Relaxed);
        StatsCounts::default()
    }
}

#[test]
fn a_kovaaks_session_wants_its_stats_folder_until_the_owner_switches_the_game_off() {
    let on = AutoClipSettings::default();
    assert_eq!(wanted(Some(&profile("kovaaks")), &on).map(|g| g.id), Some("kovaaks"));
    assert_eq!(wanted(Some(&profile("cs2")), &on).map(|g| g.id), None, "a push game");
    assert_eq!(wanted(None, &on).map(|g| g.id), None, "no session");
    let mut off = on;
    off.disabled_games = vec![kovaaks_id()];
    assert_eq!(wanted(Some(&profile("kovaaks")), &off).map(|g| g.id), None);
    assert_eq!(label(&kovaaks_id()), "KovaaK's integration");
}

/// A run's end on the wall clock maps back from the arrival; a file time after the arrival (a
/// clock set back) maps to the arrival.
#[test]
fn a_file_time_maps_to_the_engine_clock_by_the_arrival() {
    let arrival = Arrival { at: at(100), wall: WallTime::from_unix_millis(1_000_000) };
    assert_eq!(
        arrival.time_of(WallTime::from_unix_millis(998_500)),
        at(100) - TimeSpan::from_millis(1_500)
    );
    assert_eq!(arrival.time_of(WallTime::from_unix_millis(1_000_700)), at(100));
}

/// A folder not found is reported once and tried again every [`RETRY_EVERY`]; a started watch
/// is joined once the game is no longer wanted.
#[test]
fn a_missing_folder_is_reported_once_and_tried_again_and_a_switch_off_joins_the_thread() {
    let mut watch = StatsWatch::<Fake>::default();
    let mut failures = Vec::new();
    let missing = |_, _| Err("the stats folder was not found".to_owned());
    watch.follow(&[kovaaks()], at(0), missing, |what, why| failures.push((what.to_owned(), why)));
    watch.follow(&[kovaaks()], at(10), |_, _| unreachable!("not yet"), |_, _| {});
    assert!(!watch.retry_due(at(29)) && watch.retry_due(at(30)));
    watch.follow(&[kovaaks()], at(30), missing, |what, why| {
        failures.push((what.to_owned(), why));
    });
    let reported = ("KovaaK's integration".to_owned(), "the stats folder was not found".to_owned());
    assert_eq!(failures, [reported], "once, not at every try");
    let failure = watch.seen(&kovaaks_id()).and_then(|seen| seen.failure.clone());
    assert_eq!(failure.as_deref(), Some("the stats folder was not found"));

    let joined = Arc::new(AtomicBool::new(false));
    let start = |game: &Game, _| Ok(Fake { game: game.game_id(), joined: Arc::clone(&joined) });
    watch.follow(&[kovaaks()], at(60), start, |_, _| panic!("it started"));
    assert_eq!(watch.seen(&kovaaks_id()), Some(&StatsSeen::default()), "a start begins afresh");
    assert!(!watch.retry_due(at(1_000)));
    watch.follow(&[kovaaks()], at(61), |_, _| unreachable!("it runs"), |_, _| {});
    watch.follow(&[], at(62), |_, _| unreachable!("nothing is wanted"), |_, _| {});
    assert!(joined.load(Ordering::Relaxed), "joined at the switch");
    assert_eq!(watch.seen(&kovaaks_id()), None, "no longer wanted");
}

/// The folder's states set what was seen, a failure is reported, and a highscore is an event at
/// the run's end with its title; every run tells when it was played and its facets, a highscore
/// or not; an update of a game no longer watched is dropped.
#[test]
fn updates_set_what_was_seen_and_a_run_tells_its_span_facets_and_highscore() {
    let mut watch = StatsWatch::<Fake>::default();
    let joined = Arc::new(AtomicBool::new(false));
    let start = |game: &Game, _| Ok(Fake { game: game.game_id(), joined: Arc::clone(&joined) });
    watch.follow(&[kovaaks()], at(0), start, |_, _| {});
    let arrival = Arrival { at: at(100), wall: WallTime::from_unix_millis(1_000_000) };
    let no_event = |event: Event, _| panic!("no highscore: {event:?}");
    let no_run = |span, _| panic!("no run: {span:?}");

    watch.take(StatsUpdate::Watching(kovaaks_id()), arrival, no_run, no_event, |_, _| {});
    let watching = StatsSeen { watching: Some(at(100)), failure: None };
    assert_eq!(watch.seen(&kovaaks_id()), Some(&watching));
    let mut failed = None;
    let failure = StatsUpdate::Failed(kovaaks_id(), "a run file did not read".to_owned());
    let fail = |what: &str, why| failed = Some((what.to_owned(), why));
    watch.take(failure, arrival, no_run, no_event, fail);
    assert_eq!(failed.map(|(what, _)| what).as_deref(), Some("KovaaK's integration"));
    assert_eq!(watch.seen(&kovaaks_id()).map(|s| s.watching), Some(None));

    let run = TimeSpan::from_secs(60);
    let title = "VT FlyTS Advanced S5 - 541".to_owned();
    let ended = WallTime::from_unix_millis(999_000);
    let facets =
        vec![Facet { kind: FacetKind::Scenario, value: "VT FlyTS Advanced S5".to_owned() }];
    let highscore = Highscore { run, title: title.clone(), ended, facets: facets.clone() };
    let (mut heard, mut played) = (None, None);
    let update = StatsUpdate::Highscore(kovaaks_id(), highscore.clone());
    let out = |event, title| heard = Some((event, title));
    watch.take(update, arrival, |span, facets| played = Some((span, facets)), out, |_, _| {});
    let (event, heard_title) = heard.expect("an event");
    // The kind KovaaK's names for a highscore, its own definition, with the run as the lead.
    let kind = kovaaks().stats.as_ref().expect("a stats game").highscore;
    assert!(std::ptr::eq(event.kind.def(), kind), "{:?}", event.kind);
    assert_eq!((event.lead, event.time, heard_title), (run, at(99), title.clone()));
    assert_eq!(played, Some(((at(39), at(99)), facets.clone())), "the run's 60 s up to its end");

    // A run that beat nothing, 30 s long, written half a second before the arrival.
    let ended = WallTime::from_unix_millis(999_500);
    let (length, best) = (TimeSpan::from_secs(30), 600.0);
    let worse = Run { title, best, length, ended, facets: facets.clone() };
    let mut played = None;
    let update = StatsUpdate::Run(kovaaks_id(), worse);
    watch.take(update, arrival, |span, facets| played = Some((span, facets)), no_event, |_, _| {});
    let half = TimeSpan::from_millis(500);
    assert_eq!(played, Some(((at(70) - half, at(100) - half), facets)));

    watch.follow(&[], at(200), |_, _| unreachable!("nothing is wanted"), |_, _| {});
    let late = StatsUpdate::Highscore(kovaaks_id(), highscore);
    watch.take(late, arrival, no_run, no_event, |_, _| panic!("dropped"));
}

/// A highscore still queued when the thread of a game that is still wanted has stopped is an
/// event all the same: the kind comes with the wanted game, not with the running thread.
#[test]
fn a_late_highscore_of_a_stopped_but_wanted_game_is_still_an_event() {
    let mut watch = StatsWatch::<Fake>::default();
    let joined = Arc::new(AtomicBool::new(false));
    let start = |game: &Game, _| Ok(Fake { game: game.game_id(), joined: Arc::clone(&joined) });
    watch.follow(&[kovaaks()], at(0), start, |_, _| {});
    watch.stop();
    assert!(joined.load(Ordering::Relaxed), "stopped");
    let arrival = Arrival { at: at(100), wall: WallTime::from_unix_millis(1_000_000) };
    let ended = WallTime::from_unix_millis(1_000_000);
    let highscore = Highscore {
        run: TimeSpan::from_secs(60),
        title: "A - 1".to_owned(),
        ended,
        facets: vec![],
    };
    let mut heard = None;
    let update = StatsUpdate::Highscore(kovaaks_id(), highscore);
    watch.take(update, arrival, |_, _| {}, |event, _| heard = Some(event), |_, _| {});
    let kind = kovaaks().stats.as_ref().expect("a stats game").highscore;
    assert!(heard.as_ref().is_some_and(|event| std::ptr::eq(event.kind.def(), kind)), "{heard:?}");
}

/// Two running games each have a watch of their own: one that fails waits for its own
/// retry while the other runs, an update of either goes to its own game, and the game whose run
/// ended is joined while the other's thread keeps running.
#[test]
fn each_running_game_has_its_own_watch_that_starts_fails_and_stops_on_its_own() {
    let aimlab = bsp_games::by_id(&GameId::new("aimlab")).expect("a registered game");
    let mut watch = StatsWatch::<Fake>::default();
    let joined = Arc::new(AtomicBool::new(false));
    let start = |game: &Game, _| {
        if game.game_id() == aimlab.game_id() {
            return Err("the stats folder was not found".to_owned());
        }
        Ok(Fake { game: game.game_id(), joined: Arc::clone(&joined) })
    };
    let mut failures = Vec::new();
    watch.follow(&[kovaaks(), aimlab], at(0), start, |what, _| failures.push(what.to_owned()));
    assert_eq!(failures, ["Aimlabs integration"], "only the game whose folder is missing");
    assert!(watch.retry_due(at(30)));
    let arrival = Arrival { at: at(40), wall: WallTime::from_unix_millis(1_000_000) };
    let no_event = |event: Event, _| panic!("no highscore: {event:?}");
    watch.take(StatsUpdate::Watching(kovaaks_id()), arrival, |_, _| {}, no_event, |_, _| {});
    let watching = StatsSeen { watching: Some(at(40)), failure: None };
    assert_eq!(watch.seen(&kovaaks_id()), Some(&watching));
    assert!(watch.seen(&aimlab.game_id()).is_some_and(|seen| seen.failure.is_some()));
    // Aim Lab's run ends: KovaaK's thread keeps running and is not tried again.
    watch.follow(&[kovaaks()], at(50), |_, _| unreachable!("it runs"), |_, _| {});
    assert!(!joined.load(Ordering::Relaxed), "KovaaK's thread runs on");
    assert_eq!(watch.seen(&aimlab.game_id()), None, "Aim Lab is no longer wanted");
    assert!(!watch.retry_due(at(1_000)), "nothing waits for a retry");
}
