//! The match details' parser on synthetic answers in the documented shape (module `parse`). Every
//! id, name and number here is invented; no real answer was read.

use bsp_integration::{MatchMoment, ReportError};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::time::{TimeSpan, WallTime};
use serde_json::{Value, json};

use super::parse::{MAX_ROUNDS, MAX_TIME, read_match};

/// The recorded player's invented id.
pub(super) const OWNER: &str = "a0000000-0000-4000-8000-000000000001";
/// The invented start of the match on the wall clock.
pub(super) const START: i64 = 1_770_000_000_000;

/// The recorded player's teammate `n` (1 to 4) and enemy `n` (1 to 5).
fn mate(n: u8) -> String {
    format!("b0000000-0000-4000-8000-00000000000{n}")
}

fn enemy(n: u8) -> String {
    format!("c0000000-0000-4000-8000-00000000000{n}")
}

/// A kill of round `round` at `game` ms of the match, `in_round` ms of its round.
pub(super) fn kill(round: u32, (game, in_round): (i64, i64), killer: &str, victim: &str) -> Value {
    with(round, (game, in_round), (killer, victim), &[], "Weapon")
}

/// [`kill`] with its assistants and its finishing damage's type.
fn with(
    round: u32,
    (game, in_round): (i64, i64),
    (killer, victim): (&str, &str),
    assistants: &[&str],
    damage: &str,
) -> Value {
    json!({
        "gameTime": game,
        "roundTime": in_round,
        "killer": killer,
        "victim": victim,
        "victimLocation": { "x": 0, "y": 0 },
        "assistants": assistants,
        "playerLocations": [],
        "finishingDamage": { "damageType": damage, "damageItem": "", "isSecondaryFireMode": false },
        "round": round,
    })
}

/// Round `number`, won by `winning` by `code` with `ceremony`.
pub(super) fn round(number: u32, code: &str, ceremony: &str, winning: &str) -> Value {
    json!({
        "roundNum": number,
        "roundResult": "",
        "roundCeremony": ceremony,
        "winningTeam": winning,
        "plantRoundTime": 0,
        "defuseRoundTime": 0,
        "plantPlayerLocations": null,
        "defusePlayerLocations": null,
        "playerStats": [],
        "roundResultCode": code,
        "playerEconomies": null,
        "playerScores": null,
    })
}

/// A match of the queue `queue` that lasted `length` ms, the player's team `Blue` winning it.
pub(super) fn details(queue: &str, rounds: &[Value], kills: &[Value], length: i64) -> Value {
    let player = |subject: String, team: &str| json!({ "subject": subject, "gameName": "Invented", "tagLine": "000", "teamId": team });
    let mut players = vec![player(OWNER.to_owned(), "Blue")];
    players.extend((1..=4).map(|n| player(mate(n), "Blue")));
    players.extend((1..=5).map(|n| player(enemy(n), "Red")));
    json!({
        "matchInfo": {
            "matchId": "d0000000-0000-4000-8000-000000000001",
            "mapId": "/Game/Maps/Ascent/Ascent",
            "gameLengthMillis": length,
            "gameStartMillis": START,
            "provisioningFlowID": "Matchmaking",
            "isCompleted": true,
            "queueID": queue,
            "isRanked": queue == "competitive",
        },
        "players": players,
        "bots": [],
        "coaches": [],
        "teams": [
            { "teamId": "Blue", "won": true, "roundsPlayed": 5, "roundsWon": 4, "numPoints": 4 },
            { "teamId": "Red", "won": false, "roundsPlayed": 5, "roundsWon": 1, "numPoints": 1 },
        ],
        "roundResults": rounds,
        "kills": kills,
    })
}

pub(super) fn body(details: &Value) -> Vec<u8> {
    serde_json::to_vec(details).unwrap()
}

/// A report's events as `(kind, ms, round)`, in the order the parser gave them.
fn moments(body: &[u8]) -> Vec<(&'static str, Option<i64>, Option<u32>)> {
    let report = read_match(body, OWNER).unwrap();
    report
        .events
        .iter()
        .map(|event| (event.kind.id, event.at.map(TimeSpan::as_millis), event.round))
        .collect()
}

/// Five rounds that state each kind once, and a teammate's clutch that is none of the player's.
fn five_rounds() -> Value {
    let (me, m) = (OWNER, |n| mate(n));
    let e = |n| enemy(n);
    let mut defused = round(1, "Defuse", "CeremonyThrifty", "Blue");
    defused["bombDefuser"] = json!(OWNER);
    defused["defuseRoundTime"] = json!(40_000);
    defused["bombPlanter"] = json!(enemy(2));
    defused["plantRoundTime"] = json!(20_000);
    let mut detonated = round(2, "Detonate", "CeremonyTeamAce", "Blue");
    detonated["bombPlanter"] = json!(OWNER);
    detonated["plantRoundTime"] = json!(30_000);
    let rounds = vec![
        round(0, "Elimination", "CeremonyFlawless", "Blue"),
        defused,
        detonated,
        round(3, "Elimination", "CeremonyClutch", "Blue"),
        round(4, "", "CeremonyClutch", "Blue"),
    ];
    let mut kills = vec![
        kill(0, (10_000, 5_000), me, &e(1)),
        kill(0, (15_000, 10_000), me, &e(2)),
        with(0, (20_000, 15_000), (me, &e(3)), &[], "Melee"),
        with(0, (22_000, 17_000), (&m(1), &e(4)), &[me], "Weapon"),
        kill(0, (25_000, 20_000), &m(2), &e(5)),
        kill(1, (70_000, 10_000), &e(1), me),
        kill(2, (130_000, 10_000), &m(1), &e(1)),
    ];
    kills.extend((1..=4).map(|n| kill(3, (210_000 + i64::from(n), 10_000), &e(1), &m(n))));
    kills.extend((1..=5).map(|n| kill(3, (215_000 + i64::from(n), 15_000), me, &e(n))));
    kills.push(kill(4, (250_000, 5_000), &e(2), me));
    details("competitive", &rounds, &kills, 300_000)
}

#[test]
fn each_kind_of_the_owner_is_read_with_its_time_and_round() {
    let kinds = moments(&body(&five_rounds()));
    let expected = [
        ("first_blood", Some(10_000), Some(0)),
        ("kill", Some(15_000), Some(0)),
        ("knife_kill", Some(20_000), Some(0)),
        ("assist", Some(22_000), Some(0)),
        ("death", Some(70_000), Some(1)),
        ("kill", Some(215_001), Some(3)),
        ("kill", Some(215_002), Some(3)),
        ("kill", Some(215_003), Some(3)),
        ("kill", Some(215_004), Some(3)),
        ("kill", Some(215_005), Some(3)),
        ("death", Some(250_000), Some(4)),
        ("flawless", Some(25_000), Some(0)),
        ("spike_defuse", Some(100_000), Some(1)),
        ("thrifty", Some(100_000), Some(1)),
        ("spike_plant", Some(150_000), Some(2)),
        ("team_ace", Some(195_000), Some(2)),
        ("clutch", Some(215_005), Some(3)),
        ("match_win", Some(300_000), None),
    ];
    assert_eq!(kinds, expected, "round 4's clutch is a teammate's: the player died");
}

#[test]
fn every_round_the_report_can_time_is_an_anchor_and_so_is_the_matchs_end() {
    let report = read_match(&body(&five_rounds()), OWNER).unwrap();
    let anchors: Vec<(MatchMoment, i64)> =
        report.anchors.iter().map(|anchor| (anchor.moment, anchor.at.as_millis())).collect();
    let expected = [
        (MatchMoment::RoundEnd(0), 25_000),
        (MatchMoment::RoundEnd(1), 100_000),
        (MatchMoment::RoundEnd(2), 195_000),
        (MatchMoment::RoundEnd(3), 215_005),
        (MatchMoment::MatchEnd, 300_000),
    ];
    assert_eq!(anchors, expected, "the round that ran out of time has none");
    assert_eq!(report.zero_wall, Some(WallTime::from_unix_millis(START)));
    let mode = |value: &str| vec![Facet { kind: FacetKind::Mode, value: value.to_owned() }];
    assert_eq!(report.facets, mode("Competitive"));
}

/// The queue is the mode's facet; a custom game is "Custom" whatever its queue; a queue we do
/// not know leaves the log's mode alone.
#[test]
fn the_queue_names_the_mode_and_an_unknown_one_names_none() {
    let facets = |details: &Value| read_match(&body(details), OWNER).unwrap().facets;
    let mode = |value: &str| vec![Facet { kind: FacetKind::Mode, value: value.to_owned() }];
    for (queue, words) in
        [("unrated", "Unrated"), ("premier", "Premier"), ("hurm", "Team Deathmatch")]
    {
        assert_eq!(facets(&details(queue, &[], &[], 1_000)), mode(words), "{queue}");
    }
    assert_eq!(facets(&details("a_new_mode", &[], &[], 1_000)), Vec::<Facet>::new());
    let mut custom = details("", &[], &[], 1_000);
    custom["matchInfo"]["provisioningFlowID"] = json!("CustomGame");
    assert_eq!(facets(&custom), mode("Custom"));
}

/// Riot's Ace ceremony is the multi-kill's top tier, counted from the player's kills; the closing
/// round's ceremony and the losing team's ceremonies are no kind of the player's.
#[test]
fn the_ace_the_closer_and_the_other_teams_ceremonies_state_nothing_of_their_own() {
    let rounds = vec![
        round(0, "Elimination", "CeremonyAce", "Blue"),
        round(1, "Elimination", "CeremonyCloser", "Blue"),
        round(2, "Elimination", "CeremonyFlawless", "Red"),
    ];
    let mut lost = details("unrated", &rounds, &[], 1_000);
    lost["teams"] = json!([{ "teamId": "Red", "won": true }, { "teamId": "Blue", "won": false }]);
    assert_eq!(moments(&body(&lost)), Vec::new());
}

/// A kill outside 0 to 6 h or of a round outside the bounds is dropped; a match with more rounds
/// than the bound reads its first ones; a match length outside the bounds is no anchor.
#[test]
fn times_and_rounds_outside_the_bounds_are_dropped_and_no_list_runs_past_its_bound() {
    let kills = vec![
        kill(0, (-5, 0), OWNER, &enemy(1)),
        kill(0, (MAX_TIME + 1, 0), OWNER, &enemy(2)),
        kill(999, (5_000, 1_000), OWNER, &enemy(3)),
        kill(0, (MAX_TIME, 0), OWNER, &enemy(4)),
    ];
    let mut long = details("unrated", &[], &kills, MAX_TIME + 1);
    let mut negative = kill(0, (6_000, 1_000), OWNER, &enemy(5));
    negative["round"] = json!(-1);
    long["kills"].as_array_mut().unwrap().push(negative);
    assert_eq!(
        moments(&body(&long)),
        [("first_blood", Some(MAX_TIME), Some(0)), ("match_win", None, None)]
    );
    let report = read_match(&body(&long), OWNER).unwrap();
    assert!(report.anchors.is_empty(), "{:?}", report.anchors);

    let count = u32::try_from(MAX_ROUNDS + 40).unwrap();
    let rounds: Vec<Value> = (0..count).map(|n| round(n, "", "CeremonyFlawless", "Blue")).collect();
    let many = read_match(&body(&details("unrated", &rounds, &[], 1_000)), OWNER).unwrap();
    let flawless = many.events.iter().filter(|event| event.kind.id == "flawless").count();
    assert_eq!(flawless, MAX_ROUNDS, "the first rounds alone");
    let inside = |round: u32| usize::try_from(round).unwrap() < MAX_ROUNDS;
    assert!(many.events.iter().all(|event| event.round.is_none_or(inside)));
}

/// Riot writes nulls where a list is empty; the rounds' own kill lists stand in for a missing
/// match list.
#[test]
fn nulls_read_as_nothing_and_the_rounds_kill_lists_stand_in_for_the_matchs() {
    let mut sparse = details("unrated", &[], &[], 1_000);
    for field in ["teams", "roundResults", "kills"] {
        sparse[field] = Value::Null;
    }
    sparse["matchInfo"]["gameLengthMillis"] = Value::Null;
    sparse["matchInfo"]["queueID"] = Value::Null;
    let report = read_match(&body(&sparse), OWNER).unwrap();
    assert!(report.events.is_empty() && report.anchors.is_empty() && report.facets.is_empty());

    let mut by_round = round(0, "Elimination", "", "Blue");
    by_round["playerStats"] = json!([
        { "subject": OWNER, "kills": [kill(0, (9_000, 4_000), OWNER, &enemy(1))] },
        { "subject": enemy(1), "kills": null },
    ]);
    let mut nested = details("unrated", &[by_round], &[], 1_000);
    nested["kills"] = Value::Null;
    assert_eq!(moments(&body(&nested))[..1], [("first_blood", Some(9_000), Some(0))]);
}

/// An answer that does not read and one without the player fail the attempt, in words without an
/// id or a body.
#[test]
fn an_answer_that_does_not_read_or_does_not_name_the_owner_fails() {
    let failed = |words: &str| Err(ReportError::Failed(words.to_owned()));
    let unread = "Riot's match data did not read";
    assert_eq!(read_match(b"<html>busy</html>", OWNER), failed(unread));
    assert_eq!(read_match(b"{}", OWNER), failed(unread), "no matchInfo");
    let mut wrong = details("unrated", &[], &[], 1_000);
    wrong["players"] = json!("everyone");
    assert_eq!(read_match(&body(&wrong), OWNER), failed(unread));
    let other = "e0000000-0000-4000-8000-000000000009";
    let missing = read_match(&body(&five_rounds()), other);
    assert_eq!(missing, failed("Riot's match data does not name you"));
}
