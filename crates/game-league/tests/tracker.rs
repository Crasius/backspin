//! Must-tests of League of Legends Live Client Data parsing and event derivation (rule `testing`,
//! parsers of external data) on the fixtures in `tests/fixtures/` (see the README there:
//! Riot's samples and responses written by hand in their shape, not captured).

use std::path::PathBuf;

use bsp_integration::PollTracker;
use bsp_model::clip::FacetKind;
use bsp_model::event::{Confidence, Event, EventKind, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};
use game_league::{
    GAME, LeagueEventName, LeagueEvents, LeagueGameStats, LeagueSnapshot, LeagueTracker,
    MAX_PER_SNAPSHOT, events as kinds,
};
use serde_json::Value;

const KILL: EventKind = EventKind::of(&kinds::KILL);
const ASSIST: EventKind = EventKind::of(&kinds::ASSIST);
const DEATH: EventKind = EventKind::of(&kinds::DEATH);
const MATCH_WIN: EventKind = EventKind::of(&kinds::MATCH_WIN);
const OWNER: &str = "Riot Tuxedo#TXC1";

fn bytes(name: &str) -> Vec<u8> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = PathBuf::from(root).join("tests").join("fixtures").join(name);
    std::fs::read(path).expect("the fixture exists")
}

fn events(name: &str) -> LeagueEvents {
    serde_json::from_slice(&bytes(name)).expect("the fixture is a valid event list")
}

/// The first `count` events of `match.json` as the player's snapshot at `game_time`, in the mode
/// of `gamestats.json`.
fn upto(count: usize, game_time: f64) -> LeagueSnapshot {
    let mut events = events("match.json").events;
    events.truncate(count);
    let game_mode = Some("CLASSIC".to_owned());
    LeagueSnapshot { active_player: OWNER.to_owned(), game_time, game_mode, events }
}

fn second(secs: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(secs)
}

/// A tracker fed at chosen seconds; each feed returns the kinds of the events.
struct Feed {
    tracker: LeagueTracker,
}

impl Feed {
    fn new() -> Self {
        Self { tracker: LeagueTracker::new() }
    }

    fn at(&mut self, secs: i64, snapshot: &LeagueSnapshot) -> Vec<EventKind> {
        self.tracker.feed(snapshot, second(secs)).map(kind_of).collect()
    }
}

/// The kind of `event`, held to what the game declares: the event carries the game's
/// own definition, and nothing rides on it, no value and no lead.
fn kind_of(event: Event) -> EventKind {
    let id = event.kind.id();
    let own = GAME.event(id).is_some_and(|def| std::ptr::eq(def, event.kind.def()));
    assert!(own, "`{id}` is not one of the game's own kinds");
    assert_eq!((event.value, event.lead), (0, TimeSpan::ZERO), "`{id}`");
    event.kind
}

#[test]
fn riots_sample_reads_and_names_the_tracker_does_not_use_are_other() {
    let sample = events("riot_sample_events.json").events;
    assert_eq!(sample.len(), 15, "every event Riot documents");
    let names: Vec<_> = sample.iter().map(|event| event.name).collect();
    let other = LeagueEventName::Other;
    let mut expected = vec![other; 15];
    expected[9] = LeagueEventName::ChampionKill;
    assert_eq!(names, expected, "the game's own multi-kills and its ace are no kind of ours");

    let kill = &sample[9];
    assert_eq!(kill.killer.as_deref(), Some("Riot Tuxedo"));
    assert_eq!(kill.victim.as_deref(), Some("Riot Gene"));
    assert_eq!(kill.assisters, ["Player 1"]);
    assert_eq!(sample[14].killer, None, "Ace names its player `Acer`, which nothing reads");
}

#[test]
fn the_documented_player_name_and_game_stats_read() {
    let player: String = serde_json::from_slice(&bytes("activeplayername.json")).unwrap();
    assert_eq!(player, OWNER);
    let stats: LeagueGameStats = serde_json::from_slice(&bytes("gamestats.json")).unwrap();
    assert_eq!(stats.game_time, 141.0);
    assert_eq!(stats.game_mode.as_deref(), Some("CLASSIC"));
    let bare: LeagueGameStats = serde_json::from_str(r#"{"gameTime":1.0}"#).unwrap();
    assert_eq!(bare.game_mode, None, "game stats without a mode still read");
}

/// The match's mode is the game stats' `gameMode` as the API names it, from the baseline until
/// the API goes silent (module `tracker`, Facets); the feed states no map and no scenario.
#[test]
fn the_match_states_its_mode_as_a_facet_until_the_api_goes_silent() {
    fn facets(feed: &Feed) -> [Option<&str>; 3] {
        FacetKind::ALL.map(|kind| feed.tracker.facet(kind))
    }
    let mut feed = Feed::new();
    assert_eq!(facets(&feed), [None, None, None], "no snapshot yet");
    feed.at(0, &upto(2, 100.0));
    assert_eq!(facets(&feed), [Some("CLASSIC"), None, None], "from the baseline");
    feed.at(1, &LeagueSnapshot { game_mode: Some("ARAM".to_owned()), ..upto(3, 141.0) });
    assert_eq!(facets(&feed), [Some("ARAM"), None, None], "the last snapshot's mode");
    feed.at(2, &LeagueSnapshot { game_mode: None, ..upto(3, 142.0) });
    assert_eq!(facets(&feed), [None, None, None], "game stats without a mode state none");
    feed.at(3, &LeagueSnapshot { game_mode: Some("  ".to_owned()), ..upto(3, 143.0) });
    assert_eq!(facets(&feed), [None, None, None], "nor does an empty one");
    feed.at(4, &upto(3, 144.0));
    feed.tracker.reset();
    assert_eq!(facets(&feed), [None, None, None], "the API went silent");
}

#[test]
fn the_first_snapshot_is_the_baseline_and_the_owners_kill_counts_once() {
    let mut feed = Feed::new();
    assert_eq!(feed.at(10, &upto(2, 100.0)), [], "the first snapshot is the baseline");
    let events: Vec<_> = feed.tracker.feed(&upto(4, 141.0), second(11)).collect();
    assert_eq!(events.len(), 1, "the kill; first blood is no kind of ours");
    let kill = &events[0];
    assert_eq!((kill.kind, kill.time), (KILL, second(11) - TimeSpan::from_millis(500)));
    assert_eq!((kill.confidence, kill.source), (Confidence::CERTAIN, EventSource::GameApi));
    assert_eq!(feed.at(12, &upto(4, 142.0)), [], "an event id counts once");
}

#[test]
fn the_owners_assists_deaths_kills_and_won_match_count_and_objectives_do_not() {
    let mut feed = Feed::new();
    feed.at(0, &upto(4, 141.0));
    assert_eq!(feed.at(1, &upto(6, 413.0)), [ASSIST, DEATH]);
    assert_eq!(feed.at(2, &upto(7, 501.0)), [], "a turret is no kind of ours");
    // One kill is one event: the game's own double kill adds no event of its count.
    assert_eq!(feed.at(3, &upto(10, 613.0)), [KILL, KILL], "a double kill is two kills");
    assert_eq!(feed.at(4, &upto(11, 701.0)), [], "a dragon is no kind of ours");
    assert_eq!(feed.at(5, &upto(12, 1500.0)), [MATCH_WIN]);
}

#[test]
fn a_lost_match_and_another_players_events_report_nothing() {
    let mut lost = upto(12, 1500.0);
    lost.events[11].result = Some("Lose".to_owned());
    let mut feed = Feed::new();
    feed.at(0, &upto(11, 701.0));
    assert_eq!(feed.at(1, &lost), []);

    let mut other = upto(6, 413.0);
    other.active_player = "Player 2#EUW".to_owned();
    let mut feed = Feed::new();
    feed.at(0, &LeagueSnapshot { events: upto(2, 100.0).events, ..other.clone() });
    assert_eq!(feed.at(1, &other), [], "the kills, the assist and the death are not Player 2's");
}

#[test]
fn an_event_is_placed_its_game_time_before_the_arrival_and_never_after_it() {
    let mut tracker = LeagueTracker::new();
    tracker.feed(&upto(2, 100.0), second(0)).for_each(drop);
    let kill: Vec<_> = tracker.feed(&upto(3, 150.0), second(1000)).collect();
    assert_eq!(kill[0].time, second(1000) - TimeSpan::from_millis(9_500), "150 - 140.5 s");

    let mut tracker = LeagueTracker::new();
    tracker.feed(&upto(2, 100.0), second(0)).for_each(drop);
    let early: Vec<_> = tracker.feed(&upto(3, 140.0), second(1000)).collect();
    assert_eq!(early[0].time, second(1000), "an event newer than the game time sits at arrival");
}

#[test]
fn the_owner_is_their_riot_id_or_its_game_name_and_an_empty_player_is_nobody() {
    for (active_player, kinds) in [
        ("Riot Tuxedo#TXC1", vec![KILL]),
        ("Riot Tuxedo", vec![KILL]),
        ("Riot#Tuxedo#TXC1", vec![]),
        ("Riot Tux", vec![]),
        ("", vec![]),
    ] {
        let mut feed = Feed::new();
        let snapshot = |count| LeagueSnapshot {
            active_player: active_player.to_owned(),
            ..upto(count, 141.0)
        };
        feed.at(0, &snapshot(2));
        assert_eq!(feed.at(1, &snapshot(3)), kinds, "{active_player:?}");
    }
}

#[test]
fn a_reset_a_new_player_or_a_new_match_is_a_new_baseline() {
    let mut feed = Feed::new();
    feed.at(0, &upto(2, 100.0));
    feed.tracker.reset();
    assert_eq!(feed.at(1, &upto(3, 141.0)), [], "after a reset, the snapshot is the baseline");
    assert_eq!(feed.at(2, &upto(5, 301.0)), [ASSIST]);

    let other = LeagueSnapshot { active_player: "Riot Gene#NA1".to_owned(), ..upto(6, 413.0) };
    assert_eq!(feed.at(3, &other), [], "another player's match starts a baseline");

    let mut feed = Feed::new();
    feed.at(0, &upto(8, 611.0));
    assert_eq!(feed.at(1, &upto(3, 141.0)), [], "lower ids than the newest seen: a new match");
    assert_eq!(feed.at(2, &upto(5, 301.0)), [ASSIST], "and it counts from there");
}

#[test]
fn at_most_the_bound_of_events_counts_per_snapshot() {
    let base = upto(2, 100.0);
    let kill = upto(3, 141.0).events[2].clone();
    let mut flood = base.clone();
    flood.events.extend((0..40).map(|n| {
        let mut event = kill.clone();
        event.id = 100 + n;
        event
    }));
    let mut feed = Feed::new();
    feed.at(0, &base);
    assert_eq!(feed.at(1, &flood).len(), MAX_PER_SNAPSHOT);
    assert_eq!(MAX_PER_SNAPSHOT, 32, "our own bound");
}

#[test]
fn unknown_fields_and_names_read_and_a_wrong_type_does_not() {
    let unknown = events("unknown_fields.json").events;
    let names: Vec<_> = unknown.iter().map(|event| event.name).collect();
    let other = LeagueEventName::Other;
    assert_eq!(names, [other, other, LeagueEventName::ChampionKill, other]);
    let mut feed = Feed::new();
    let snapshot = |events| LeagueSnapshot { events, ..upto(0, 401.0) };
    feed.at(0, &snapshot(unknown[..2].to_vec()));
    assert_eq!(feed.at(1, &snapshot(unknown)), [KILL], "only the kill is the player's");

    let malformed = serde_json::from_slice::<LeagueEvents>(&bytes("malformed_types.json"));
    assert!(malformed.is_err(), "EventID as a string");
    let empty: LeagueEvents =
        serde_json::from_value(Value::Object(serde_json::Map::new())).unwrap();
    assert_eq!(empty.events, [], "a body without `Events` is no event");
}
