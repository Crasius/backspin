//! Must-tests of the integration status (rule `testing`): the state order of one source, and
//! engine-level runs of the control thread (the harness of `detect_tests`, wakes every 250 ms, a
//! status publish every second) for a screen-rules, a push and a poll game: the states, the last
//! event and how often a list goes out.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use bsp_events::poll::PollUpdate;
use bsp_model::event::{Confidence, Event, EventSource};
use bsp_model::game::GameCatalog;
use bsp_model::time::Clock;
use bsp_testkit::Watchdog;

use super::super::ControlMessage;
use super::super::detect_tests::{Harness, at, settings};
use super::*;
use crate::detect::{DetectorReport, DetectorWatch};
use crate::test_kinds::declared;

/// The harness clock's wall time at QPC time 0.
const WALL_AT_ZERO: i64 = 1_762_500_000_000;

/// The source of `game` in the last list sent.
fn last(harness: &mut Harness, game: &str) -> SourceStatus {
    let lists = harness.integration_lists();
    let list = lists.last().expect("a list was sent");
    let entry = list.iter().find(|entry| entry.game.as_str() == game).expect("the game is listed");
    entry.sources.first().cloned().expect("the game has a source")
}

#[test]
fn a_source_is_off_before_a_problem_before_not_running_before_receiving_or_waiting() {
    let now = at(100);
    let base = Seen {
        on: true,
        problem: None,
        runs: true,
        data: Some(at(97)),
        fresh: TimeSpan::from_secs(5),
        mode_off: None,
    };
    assert_eq!(state(base, now), SourceState::Receiving);
    let mode = bsp_games::by_id(&GameId::new("cs2")).and_then(|cs2| cs2.mode("deathmatch"));
    let deathmatch = Seen { mode_off: mode.map(|mode| (mode, "de_dust2")), ..base };
    let off = SourceState::ModeOff { mode: "deathmatch".to_owned(), map: "de_dust2".to_owned() };
    assert_eq!(state(deathmatch, now), off, "receiving, in a mode kept off");
    assert_eq!(state(Seen { data: Some(at(94)), ..deathmatch }, now), SourceState::Waiting);
    assert_eq!(state(Seen { data: Some(at(95)), ..base }, now), SourceState::Receiving, "bound");
    assert_eq!(state(Seen { data: Some(at(94)), ..base }, now), SourceState::Waiting);
    assert_eq!(state(Seen { data: None, ..base }, now), SourceState::Waiting);
    assert_eq!(state(Seen { runs: false, ..base }, now), SourceState::NotRunning);
    let taken = Seen { runs: false, problem: Some(Problem::PortInUse(52_317)), ..base };
    assert_eq!(state(taken, now), SourceState::PortInUse { port: 52_317 }, "game not running");
    let denied = Seen { problem: Some(Problem::Reason("the config file: denied")), ..base };
    let reason = "the config file: denied".to_owned();
    assert_eq!(state(denied, now), SourceState::Problem { reason });
    assert_eq!(state(Seen { on: false, ..taken }, now), SourceState::Off);
}

#[test]
fn the_detectors_ticks_events_and_stop_show_in_its_games_status_and_only_changes_go_out() {
    let _watchdog = Watchdog::new("integration status, screen rules", Duration::from_secs(60));
    let mut harness = Harness::new("status-hud", "the-finals", settings());
    harness.run_to(at(1));
    let lists = harness.integration_lists();
    assert_eq!(lists.len(), 1, "the first publish sends the list");
    // Every catalog game with sources, in the catalog's order (module doc of `integrations`,
    // Sources), whichever games the registry ships.
    let games: Vec<&GameId> = lists[0].iter().map(|entry| &entry.game).collect();
    let catalog = harness.control.catalog.games();
    let sourced: Vec<&GameId> =
        catalog.iter().filter(|game| !game.sources.is_empty()).map(|game| &game.id).collect();
    assert_eq!(games, sourced, "games with sources");
    assert!(sourced.len() < catalog.len(), "a game without sources is left out");
    let finals = lists[0].iter().find(|entry| entry.game.as_str() == "the-finals");
    assert_eq!(finals.map(|entry| entry.auto_clips), Some(true));
    let waiting = SourceStatus {
        source: GameSource::ScreenRules,
        state: SourceState::Waiting,
        last_event: None,
    };
    assert_eq!(last(&mut harness, "the-finals"), waiting, "no detector pass yet");
    assert_eq!(last(&mut harness, "cs2").state, SourceState::Off);
    assert_eq!(last(&mut harness, "league-of-legends").state, SourceState::NotRunning);

    // The detector's first pass, seen by the publish at 1.25 s.
    let report = Arc::new(DetectorReport::default());
    let watch = DetectorWatch::running(Arc::clone(&report));
    harness.control.holder_run_mut().live.as_mut().expect("a session").watch_detector(watch);
    report.ticked();
    harness.run_to(at(3));
    assert_eq!(last(&mut harness, "the-finals").state, SourceState::Receiving);
    let kill = declared("the-finals", "kill");
    let kill = Event::new(kill, at(2) + TimeSpan::from_millis(500), EventSource::Detector);
    let kill = Event { confidence: Confidence::from_percent(90), ..kill };
    harness.control.handle(ControlMessage::Detected(GameId::new("the-finals"), kill));
    harness.run_to(at(4));
    let wall = WallTime::from_unix_millis(WALL_AT_ZERO + 2500);
    assert_eq!(last(&mut harness, "the-finals").last_event, Some(wall), "the kill's own time");

    // No pass for longer than the bound: waiting; then a GPU error stops it.
    harness.run_to(at(8));
    assert_eq!(last(&mut harness, "the-finals").state, SourceState::Waiting);
    let lost = "the detector stopped until the game starts again: the device was removed";
    report.stop(lost.to_owned());
    harness.run_to(at(9));
    let state = last(&mut harness, "the-finals").state;
    assert_eq!(state, SourceState::Problem { reason: lost.to_owned() });
    // Sent: the first list, receiving, the kill, waiting, the stop; nine publishes in all. Every
    // list after the first changed the-finals' entry and nothing else.
    let lists = harness.integration_lists();
    assert_eq!(lists.len(), 5);
    let others = |list: &[GameIntegration]| -> Vec<GameIntegration> {
        list.iter().filter(|entry| entry.game.as_str() != "the-finals").cloned().collect()
    };
    let finals = |list: &[GameIntegration]| {
        list.iter().find(|entry| entry.game.as_str() == "the-finals").cloned()
    };
    for pair in lists.windows(2) {
        assert_eq!(others(&pair[0]), others(&pair[1]), "only the-finals' entry changes");
        assert_ne!(finals(&pair[0]), finals(&pair[1]), "each list sent is a change");
    }
    harness.end();
}

#[test]
fn a_profile_that_does_not_load_is_a_problem_while_the_game_does_not_run() {
    let _watchdog = Watchdog::new("integration status, profile", Duration::from_secs(60));
    let mut harness = Harness::new("status-profile", "the-finals", settings());
    let mine = GameProfile {
        id: GameId::new("my-game"),
        name: "My Game".to_owned(),
        executables: vec!["mygame.exe".to_owned()],
        sources: vec![GameSource::ScreenRules],
    };
    harness.control.catalog = GameCatalog::new(vec![mine]);
    harness.run_to(at(1));
    let reason = "the HUD profile did not load: My Game has no screen rules".to_owned();
    assert_eq!(last(&mut harness, "my-game").state, SourceState::Problem { reason });
    harness.end();
}

#[test]
fn a_push_source_waits_receives_and_waits_again_after_its_bound() {
    let _watchdog = Watchdog::new("integration status, push", Duration::from_secs(60));
    let mut installed = settings();
    installed.integrations.installed = BTreeSet::from([GameId::new("dota-2")]);
    let mut harness = Harness::new("status-push", "dota-2", installed);
    harness.run_to(at(1));
    assert_eq!(last(&mut harness, "dota-2").state, SourceState::Waiting);
    let game = bsp_games::by_id(&GameId::new("dota-2")).expect("Dota 2 is registered");
    let gsi = game.gsi.as_ref().expect("Dota 2 pushes");
    let dashboard = gsi.tracker.parse(game.game_id(), b"{}").expect("an empty payload");
    harness.control.handle(ControlMessage::Gsi(Box::new(dashboard), at(1)));
    harness.run_to(at(2));
    assert_eq!(last(&mut harness, "dota-2").state, SourceState::Receiving);
    // The last payload at 1 s: receiving until 36 s, waiting at the publish after.
    harness.run_to(at(36));
    assert_eq!(last(&mut harness, "dota-2").state, SourceState::Receiving);
    harness.run_to(at(37));
    assert_eq!(last(&mut harness, "dota-2").state, SourceState::Waiting);
    assert_eq!(last(&mut harness, "cs2").state, SourceState::Off, "not installed");
    harness.end();
}

#[test]
fn a_poll_source_follows_its_answers_and_failures_and_the_owners_switch() {
    let api = || GameId::new("league-of-legends");
    let _watchdog = Watchdog::new("integration status, poll", Duration::from_secs(60));
    let mut harness = Harness::new("status-poll", "league-of-legends", settings());
    harness.run_to(at(1));
    assert_eq!(last(&mut harness, "league-of-legends").state, SourceState::Waiting);
    let failed = PollUpdate::Failed(api(), "a malformed response".to_owned());
    let reason = "a malformed response".to_owned();
    for (update, then) in [
        (PollUpdate::Answering(api()), SourceState::Receiving),
        (failed, SourceState::Problem { reason }),
        (PollUpdate::Answering(api()), SourceState::Receiving),
        (PollUpdate::Silent(api()), SourceState::Waiting),
    ] {
        let now = harness.control.clock.now();
        harness.control.handle(ControlMessage::Poll(Box::new(update), now));
        harness.run_to(now + TimeSpan::from_secs(1));
        assert_eq!(last(&mut harness, "league-of-legends").state, then);
    }

    let mut off = settings();
    off.auto_clips.disabled_games = vec![GameId::new("league-of-legends")];
    super::super::settings::set_sent(&mut harness.control, off);
    harness.run_to(at(6));
    let league = last(&mut harness, "league-of-legends");
    assert_eq!(league.state, SourceState::Off);
    harness.end();
}
