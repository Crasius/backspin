//! Must-tests of Dota 2 GSI parsing and event derivation (rule `testing`, parsers of external
//! data) on the fixtures in `tests/fixtures/` (see the README there: written by hand from
//! the cited open-source clients, not captured).

use std::path::PathBuf;

use bsp_integration::GsiTracker;
use bsp_model::event::{Confidence, Event, EventKind, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};
use game_dota2::{Dota2Payload, Dota2Tracker, GAME, MatchId, Side, events};
use serde_json::Value;

const KILL: EventKind = EventKind::of(&events::KILL);
const ASSIST: EventKind = EventKind::of(&events::ASSIST);
const DEATH: EventKind = EventKind::of(&events::DEATH);
const MATCH_WIN: EventKind = EventKind::of(&events::MATCH_WIN);

/// The kind of `event`, held to what the game declares: the event carries the game's
/// own definition, and nothing rides on it, no value and no lead.
fn kind_of(event: Event) -> EventKind {
    let id = event.kind.id();
    let own = GAME.event(id).is_some_and(|def| std::ptr::eq(def, event.kind.def()));
    assert!(own, "`{id}` is not one of the game's own kinds");
    assert_eq!((event.value, event.lead), (0, TimeSpan::ZERO), "`{id}`");
    event.kind
}

fn json(name: &str) -> Value {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = PathBuf::from(root).join("tests").join("fixtures").join(name);
    let bytes = std::fs::read(path).expect("the fixture exists");
    serde_json::from_slice(&bytes).expect("the fixture is JSON")
}

fn load(name: &str) -> Dota2Payload {
    with(name, &[])
}

/// The fixture `name` with the values at the JSON pointers of `changes` replaced.
fn with(name: &str, changes: &[(&str, Value)]) -> Dota2Payload {
    let mut value = json(name);
    for (pointer, new) in changes {
        *value.pointer_mut(pointer).expect("the fixture has the field") = new.clone();
    }
    serde_json::from_value(value).expect("the fixture is a valid payload")
}

fn kills(kills: i64) -> Dota2Payload {
    with("playing_start.json", &[("/player/kills", kills.into())])
}

/// A tracker fed at chosen seconds; each feed returns the kinds of the events.
struct Feed {
    tracker: Dota2Tracker,
}

impl Feed {
    fn new() -> Self {
        Self { tracker: Dota2Tracker::new() }
    }

    fn at(&mut self, secs: i64, payload: &Dota2Payload) -> Vec<EventKind> {
        let now = Timestamp::from_hns(0) + TimeSpan::from_secs(secs);
        self.tracker.feed(payload, now).map(kind_of).collect()
    }
}

#[test]
fn kills_assists_and_deaths_after_the_baseline_are_certain_game_api_events() {
    let mut feed = Feed::new();
    assert_eq!(feed.at(1, &load("playing_start.json")), [], "the first payload is the baseline");
    let now = Timestamp::from_hns(0) + TimeSpan::from_secs(2);
    let events: Vec<_> = feed.tracker.feed(&load("playing_kill.json"), now).collect();
    assert_eq!(events.len(), 1);
    let kill = &events[0];
    assert_eq!((kill.kind, kill.time), (KILL, now));
    assert_eq!((kill.confidence, kill.source), (Confidence::CERTAIN, EventSource::GameApi));
    assert_eq!(feed.at(3, &load("playing_assist_death.json")), [ASSIST, DEATH]);
    assert_eq!(feed.at(4, &load("playing_assist_death.json")), [], "an unchanged payload");
}

/// One kill is one event, also in a quick run of kills: the run's count is no event of its own;
/// the trigger policy counts a fight's kills.
#[test]
fn a_run_of_kills_is_one_kill_event_each_and_no_count() {
    let mut feed = Feed::new();
    feed.at(0, &kills(0));
    assert_eq!(feed.at(10, &kills(1)), [KILL]);
    assert_eq!(feed.at(12, &kills(2)), [KILL], "the second kill of the run");
    assert_eq!(feed.at(13, &kills(3)), [KILL], "its third");
    assert_eq!(feed.at(14, &kills(5)), [KILL, KILL], "two in one payload");
}

#[test]
fn the_first_payload_the_dashboard_a_new_match_and_falling_totals_set_only_a_baseline() {
    let mut feed = Feed::new();
    assert_eq!(feed.at(1, &kills(1)), [], "the recorder started mid-match");
    assert_eq!(feed.at(2, &kills(2)), [KILL]);
    assert_eq!(feed.at(3, &load("menu.json")), []);
    assert_eq!(feed.at(4, &kills(3)), [], "after the dashboard: a reconnect is a new baseline");
    let next_match = with(
        "playing_start.json",
        &[("/map/matchid", "7000000002".into()), ("/player/kills", 5.into())],
    );
    assert_eq!(feed.at(5, &next_match), [], "another match starts from scratch");
    let fell = with(
        "playing_start.json",
        &[("/map/matchid", "7000000002".into()), ("/player/kills", 3.into())],
    );
    assert_eq!(feed.at(6, &fell), []);
    let rose = with(
        "playing_start.json",
        &[("/map/matchid", "7000000002".into()), ("/player/kills", 4.into())],
    );
    assert_eq!(feed.at(7, &rose), [KILL], "a fallen total is the new baseline");
}

#[test]
fn a_jump_in_one_payload_is_bounded() {
    let mut feed = Feed::new();
    feed.at(0, &kills(0));
    let events = feed.at(100, &kills(50));
    assert_eq!(events.iter().filter(|kind| **kind == KILL).count(), 10);
}

#[test]
fn the_match_win_counts_once_and_only_for_the_owners_side() {
    let mut feed = Feed::new();
    feed.at(1, &load("playing_assist_death.json"));
    assert_eq!(feed.at(2, &load("post_game_radiant_win.json")), [MATCH_WIN]);
    assert_eq!(feed.at(3, &load("post_game_radiant_win.json")), [], "once per match");

    let dire = [("/player/team_name", Value::from("dire"))];
    let mut feed = Feed::new();
    feed.at(1, &with("playing_assist_death.json", &dire));
    assert_eq!(feed.at(2, &with("post_game_radiant_win.json", &dire)), [], "Dire lost");

    let mut feed = Feed::new();
    let late = load("post_game_radiant_win.json");
    assert_eq!(feed.at(1, &late), [], "decided before the recorder saw the match");
    assert_eq!(feed.at(2, &late), []);
}

#[test]
fn a_spectators_payload_reports_nothing() {
    let payload = load("spectating.json");
    let player = payload.player.as_ref().expect("the spectator payload has a player block");
    assert_eq!((player.steamid.as_deref(), player.kills), (None, None));
    let mut feed = Feed::new();
    assert_eq!(feed.at(1, &payload), []);
    assert_eq!(feed.at(2, &payload), [], "Radiant's win is not the player's");
}

#[test]
fn unknown_fields_and_a_numeric_match_id_still_read() {
    let payload = load("unknown_fields.json");
    let map = payload.map.as_ref().expect("the payload has a map");
    assert_eq!(map.matchid, Some(MatchId::Number(7_000_000_001)));
    assert_eq!(map.win_team, Some(Side::Other), "an unknown winner is no winner");
    let mut feed = Feed::new();
    feed.at(1, &payload);
    let more = with("unknown_fields.json", &[("/player/kills", 3.into())]);
    assert_eq!(feed.at(2, &more), [KILL]);
}

#[test]
fn a_payload_with_wrong_types_is_rejected() {
    let bytes = serde_json::to_vec(&json("malformed_types.json")).expect("JSON writes");
    assert!(serde_json::from_slice::<Dota2Payload>(&bytes).is_err());
}
