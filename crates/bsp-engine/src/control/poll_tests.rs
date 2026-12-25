//! Poll events on the control thread (rule `testing`, engine level): League of Legends
//! snapshots of the player's kills save an auto clip with its markers at the kills' times when the
//! run's game runs that poll source, through the real control and disk paths (the harness of
//! `detect_tests`). The updates come as a poll thread's sink sends them, `ControlMessage::Poll`
//! stamped on arrival, each snapshot read by League's own round (`PollRound`) from JSON answers
//! of the test's own; no poll thread runs and nothing dials the game's port.

use bsp_events::poll::PollUpdate;
use bsp_integration::{LoopbackGet, RoundError};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::EventSource;
use bsp_testkit::Watchdog;

use super::detect_tests::{Harness, KILL, at, markers, near, settings};
use super::*;

const LEAGUE: &str = "league-of-legends";

fn league() -> GameId {
    GameId::new(LEAGUE)
}

/// League's API as the test answers it: each path's JSON body.
struct Answers(Vec<(&'static str, String)>);

impl LoopbackGet for Answers {
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
        let body = self.0.iter().find(|(asked, _)| *asked == path).map(|(_, body)| body.as_bytes());
        body.ok_or_else(|| RoundError::Failed(format!("unexpected GET {path}")))
    }
}

/// The player's snapshot of an ARAM match at `game_time` with `events`, each an id and its match
/// time: the start (id 0) or a kill by the player, read by League's round as the poll thread reads
/// it.
fn snapshot(game_time: f64, events: &[(i64, f64)]) -> PollUpdate {
    let event = |&(id, time): &(i64, f64)| match id {
        0 => format!(r#"{{"EventID":0,"EventName":"GameStart","EventTime":{time}}}"#),
        _ => format!(
            r#"{{"EventID":{id},"EventName":"ChampionKill","EventTime":{time},
                "KillerName":"Riot Tuxedo","VictimName":"Riot Gene","Assisters":[]}}"#
        ),
    };
    let events: Vec<String> = events.iter().map(event).collect();
    let mut api = Answers(vec![
        ("/liveclientdata/activeplayername", r#""Riot Tuxedo#TXC1""#.to_owned()),
        ("/liveclientdata/eventdata", format!(r#"{{"Events":[{}]}}"#, events.join(","))),
        ("/liveclientdata/gamestats", format!(r#"{{"gameMode":"ARAM","gameTime":{game_time}}}"#)),
    ]);
    let game = bsp_games::by_id(&league()).expect("League is registered");
    let poll = game.poll.as_ref().expect("League polls");
    let snapshot = poll.tracker.round().read(&mut api).expect("the round reads the answers");
    PollUpdate::Snapshot(league(), snapshot)
}

/// The poll thread's sink delivered `update` at `secs`.
fn post(harness: &mut Harness, update: PollUpdate, secs: i64) {
    harness.run_to(at(secs));
    harness.control.handle(ControlMessage::Poll(Box::new(update), at(secs)));
}

#[test]
fn the_owners_kills_save_an_auto_clip_with_their_markers_at_the_kills_times() {
    let _watchdog = Watchdog::new("poll auto clips", Duration::from_secs(60));
    let mut harness = Harness::new("poll", LEAGUE, settings());
    post(&mut harness, PollUpdate::Answering(league()), 99);
    post(&mut harness, snapshot(50.0, &[(0, 0.03)]), 99);
    // The kill happened 2 s of match time before the snapshot arrived at 100 s: at 98 s.
    post(&mut harness, snapshot(52.0, &[(0, 0.03), (1, 50.0)]), 100);
    post(&mut harness, snapshot(53.0, &[(0, 0.03), (1, 50.0)]), 101);
    post(&mut harness, snapshot(57.0, &[(0, 0.03), (1, 50.0), (2, 55.0)]), 105);
    harness.run_to(at(200));
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1, "each kill counts once");
    // The kills make a multi-kill and bring its 12 s before and 4 s after: 86 s to 107 s.
    assert!(near(clips[0].duration, TimeSpan::from_secs(21)), "{}", clips[0].duration);
    let (api, secs) = (EventSource::GameApi, TimeSpan::from_secs);
    assert_eq!(markers(&clips[0]), [(KILL, secs(12), api), (KILL, secs(17), api)]);
    assert_eq!((clips[0].kind, clips[0].game.as_str()), (ClipKind::Auto, LEAGUE));
    let mode = Facet { kind: FacetKind::Mode, value: "ARAM".to_owned() };
    assert_eq!(clips[0].facets, [mode], "filed under the match's mode as the API names it");
    harness.end();
}

#[test]
fn poll_events_and_failures_route_only_while_the_runs_game_runs_the_source() {
    let _watchdog = Watchdog::new("poll routing", Duration::from_secs(60));
    let mut off = settings();
    off.auto_clips.disabled_games = vec![GameId::new(LEAGUE)];
    // League's API answers while CS2 runs; League runs but the user switched it off.
    for (name, game, settings) in [("poll-other", "cs2", settings()), ("poll-off", LEAGUE, off)] {
        let mut harness = Harness::new(name, game, settings);
        post(&mut harness, snapshot(50.0, &[(0, 0.03)]), 99);
        post(&mut harness, snapshot(52.0, &[(0, 0.03), (1, 50.0)]), 100);
        post(&mut harness, PollUpdate::Failed(league(), "a malformed response".to_owned()), 101);
        harness.run_to(at(120));
        let recent = harness.control.holder_run().events.within(at(0), at(150)).count();
        let stats = harness.control.holder_run().policy.stats();
        assert_eq!((recent, stats.requests), (0, 0), "{name}");
        assert_eq!(harness.failures(), [], "{name}");
        assert!(harness.saved().is_empty(), "{name}");
        harness.end();
    }
}

#[test]
fn a_failure_is_told_under_the_label_and_a_silent_api_starts_a_new_baseline() {
    let _watchdog = Watchdog::new("poll states", Duration::from_secs(60));
    let mut harness = Harness::new("poll-states", LEAGUE, settings());
    post(&mut harness, PollUpdate::Failed(league(), "a malformed response".to_owned()), 98);
    let failure = ("League of Legends integration".to_owned(), "a malformed response".to_owned());
    assert_eq!(harness.failures(), [failure]);

    post(&mut harness, snapshot(50.0, &[(0, 0.03)]), 99);
    post(&mut harness, PollUpdate::Silent(league()), 100);
    // A new match: its first snapshot, kill and all, is the baseline.
    post(&mut harness, snapshot(52.0, &[(0, 0.03), (1, 50.0)]), 101);
    harness.run_to(at(120));
    assert_eq!(harness.control.holder_run().events.within(at(0), at(150)).count(), 0);
    assert!(harness.saved().is_empty(), "no clip of the old match's kill");
    harness.end();
}
