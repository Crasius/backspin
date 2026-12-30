//! Must-tests of the clutch (rule `testing`, parsers of external data; `game_cs2`, module
//! `clutch`): whole rounds as the game posts them, with the numbers of living players the
//! picture shows between the payloads.

use bsp_integration::GsiTracker;
use bsp_model::detect::{Count, Counts};
use bsp_model::event::{Event, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};
use game_cs2::{Cs2Payload, Cs2Tracker, GAME, events};

const OWNER: &str = "76561198000000001";
const MATE: &str = "76561198000000002";

/// A payload of a round: whose numbers it holds, their health and kills, and the round.
#[derive(Clone, Copy)]
struct Post {
    who: &'static str,
    health: i64,
    kills: i64,
    /// `freezetime`, `live` or `over`.
    phase: &'static str,
    /// The side that won, and what became of the bomb, as the game names them.
    won: &'static str,
    bomb: &'static str,
}

/// The player alive in a played round with `kills`.
const fn live(kills: i64) -> Step {
    Step::Post(Post { who: OWNER, health: 100, kills, phase: "live", won: "", bomb: "" })
}

/// The round as `side` won it, the player alive with `kills`.
const fn over(side: &'static str, bomb: &'static str, kills: i64) -> Step {
    Step::Post(Post { who: OWNER, health: 100, kills, phase: "over", won: side, bomb })
}

/// The player dead with `kills`, the round still played.
const fn dead(kills: i64) -> Step {
    Step::Post(Post { who: OWNER, health: 0, kills, phase: "live", won: "", bomb: "" })
}

/// The dead player watches a teammate; `over` when the round ends meanwhile.
const fn watches(phase: &'static str, won: &'static str) -> Step {
    Step::Post(Post { who: MATE, health: 80, kills: 2, phase, won, bomb: "" })
}

const FREEZE: Step =
    Step::Post(Post { who: OWNER, health: 100, kills: 0, phase: "freezetime", won: "", bomb: "" });

/// One number of the picture: what it is, the time it was first seen and the last time the one
/// before it was, in milliseconds.
type Seen = (u8, i64, Option<i64>);

#[derive(Clone, Copy)]
enum Step {
    Post(Post),
    /// The numbers left (the Counter-Terrorists') and right.
    Look(Seen, Seen),
}

fn ms(ms: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_millis(ms)
}

fn payload(side: &str, post: Post) -> Cs2Payload {
    let Post { who, health, kills, phase, won, bomb } = post;
    let won = if won.is_empty() { String::new() } else { format!(r#","win_team":"{won}""#) };
    let bomb = if bomb.is_empty() { String::new() } else { format!(r#","bomb":"{bomb}""#) };
    let json = format!(
        r#"{{"provider":{{"steamid":"{OWNER}"}},
             "map":{{"mode":"competitive","name":"de_mirage","phase":"live"}},
             "round":{{"phase":"{phase}"{won}{bomb}}},
             "player":{{"steamid":"{who}","team":"{side}",
               "state":{{"health":{health},"round_kills":{kills},"round_killhs":0}}}}}}"#
    );
    serde_json::from_str(&json).expect("a valid payload")
}

/// The clutches of `steps` (milliseconds, step) for a player on `side`, each with the index of
/// the step that told it.
fn clutches(side: &str, steps: &[(i64, Step)]) -> Vec<(usize, Event)> {
    played(side, steps).0
}

/// [`clutches`] and the lines for the recorder's log.
fn played(side: &str, steps: &[(i64, Step)]) -> (Vec<(usize, Event)>, Vec<String>) {
    let mut tracker = Cs2Tracker::new();
    let (mut told, mut notes) = (Vec::new(), Vec::new());
    for (index, (at, step)) in steps.iter().enumerate() {
        let events: Vec<Event> = match step {
            Step::Post(post) => tracker.feed(&payload(side, *post), ms(*at)).collect(),
            Step::Look(left, right) => {
                let count = |(value, since, before): Seen| Count {
                    value,
                    since: ms(since),
                    before: before.map(ms),
                };
                let counts = Counts { left: count(*left), right: count(*right) };
                tracker.seen(&counts).into_iter().collect()
            }
        };
        let own = events.into_iter().filter(|event| event.kind.id() == events::CLUTCH.id);
        told.extend(own.map(|event| (index, event)));
        notes.extend(tracker.take_notes());
    }
    (told, notes)
}

/// The player alone against `enemies` from 30 s on, both numbers read without a gap.
const fn alone(enemies: u8) -> Step {
    Step::Look((1, 30_000, Some(29_900)), (enemies, 20_000, Some(19_900)))
}

const START: [(i64, Step); 2] = [(0, FREEZE), (10_000, live(0))];

/// `rest` after the round's start.
fn round(rest: &[(i64, Step)]) -> Vec<(i64, Step)> {
    START.iter().chain(rest).copied().collect()
}

/// The last one alive wins the round by a kill: against how many, since when, and when it was
/// decided.
#[test]
fn a_round_won_alone_is_a_clutch_against_those_who_were_left() {
    let steps = round(&[
        (30_300, alone(3)),
        (40_000, live(1)),
        (45_000, live(3)),
        (45_200, over("CT", "", 3)),
    ]);
    let told = clutches("CT", &steps);
    let [(index, clutch)] = told.as_slice() else { panic!("{told:?}") };
    assert_eq!(*index, steps.len() - 1, "with the round's end");
    assert_eq!((clutch.value, clutch.time), (3, ms(45_200)));
    assert_eq!(clutch.lead, TimeSpan::from_millis(15_200), "since they were alone");
    assert_eq!(clutch.source, EventSource::GameApi);
    assert!(GAME.event("clutch").is_some_and(|def| std::ptr::eq(def, clutch.kind.def())));
}

/// What decides a round, for both sides (`game_cs2`, module `clutch`, A clutch).
#[test]
fn a_clutch_takes_a_defuse_or_a_kill_as_the_last_one() {
    /// What happens, the player's side, the round after they were alone, and whether it counts.
    type Row<'a> = (&'static str, &'static str, &'a [(i64, Step)], bool);
    let rows: [Row<'_>; 12] = [
        ("a defuse alone", "CT", &[(60_000, over("CT", "defused", 0))], true),
        ("a kill", "CT", &[(50_000, live(1)), (60_000, over("CT", "", 1))], true),
        ("the kill in the payload that ends it", "CT", &[(60_000, over("CT", "", 1))], true),
        ("the time ran out", "CT", &[(60_000, over("CT", "", 0))], false),
        (
            "a kill, then the time ran out",
            "CT",
            &[(50_000, live(1)), (99_000, over("CT", "", 1))],
            true,
        ),
        ("lost", "CT", &[(50_000, live(1)), (60_000, over("T", "exploded", 1))], false),
        ("the bomb went off without a kill", "T", &[(60_000, over("T", "exploded", 0))], false),
        (
            "the bomb after a kill",
            "T",
            &[(50_000, live(1)), (60_000, over("T", "exploded", 1))],
            true,
        ),
        (
            "a kill after the round's end",
            "T",
            &[(60_000, over("T", "", 0)), (61_000, over("T", "", 1))],
            false,
        ),
        // The last enemy and the player fall together, and nobody is left to win but their side.
        ("a trade ends it", "T", &[(50_000, dead(1)), (50_100, over("T", "", 1))], true),
        (
            "dead after a kill, the bomb wins",
            "T",
            &[(50_000, dead(1)), (60_000, over("T", "exploded", 1))],
            false,
        ),
        ("dead without a kill", "CT", &[(50_000, dead(0)), (60_000, over("CT", "", 0))], false),
    ];
    for (name, side, rest, is_clutch) in rows {
        // The Terrorists' number stands right.
        let look = match side {
            "CT" => alone(2),
            _ => Step::Look((2, 20_000, Some(19_900)), (1, 30_000, Some(29_900))),
        };
        let steps: Vec<_> =
            START.into_iter().chain([(30_300, look)]).chain(rest.to_vec()).collect();
        let told: Vec<u32> =
            clutches(side, &steps).iter().map(|(_, clutch)| clutch.value).collect();
        assert_eq!(told, if is_clutch { vec![2] } else { Vec::new() }, "{name}");
    }
}

/// The round is not the player's any more once they died, also in a bot they take over: the
/// numbers are not asked for, and one that comes says nothing.
#[test]
fn who_died_or_watches_is_no_last_one_alive() {
    let bot = [
        (20_000, dead(0)),
        (21_000, watches("live", "")),
        (25_000, live(0)),
        (30_300, alone(1)),
        (40_000, live(1)),
        (45_000, over("CT", "", 1)),
    ];
    assert_eq!(clutches("CT", &round(&bot)), [], "a bot taken over");
    let watched = [(20_000, dead(0)), (30_300, alone(2)), (45_000, watches("over", "CT"))];
    assert_eq!(clutches("CT", &round(&watched)), [], "a teammate's clutch");
}

/// Kills before the player was alone are the team's round, not the player's clutch.
#[test]
fn a_kill_before_they_were_alone_is_not_enough() {
    let steps = round(&[(25_000, live(2)), (30_300, alone(1)), (90_000, over("CT", "", 2))]);
    assert_eq!(clutches("CT", &steps), []);
}

/// Against how many is said only without a doubt; the clutch stands either way.
#[test]
fn a_number_that_was_not_seen_in_time_is_not_said() {
    let rows = [
        ("both read to the end", (1, 30_000, Some(29_900)), (2, 20_000, Some(19_900)), 2),
        ("the own fall unseen, the enemies stood", (1, 30_000, Some(24_000)), (2, 20_000, None), 2),
        ("both unseen", (1, 30_000, Some(24_000)), (2, 29_000, Some(24_000)), 0),
        ("nothing before it", (1, 30_000, None), (2, 20_000, None), 0),
        ("a trade", (1, 30_000, Some(29_900)), (2, 30_100, Some(30_000)), 2),
    ];
    for (name, left, right, value) in rows {
        let steps = round(&[
            (30_300, Step::Look(left, right)),
            (40_000, live(1)),
            (45_000, over("CT", "", 1)),
        ]);
        let told: Vec<u32> = clutches("CT", &steps).iter().map(|(_, own)| own.value).collect();
        assert_eq!(told, [value], "{name}");
    }
    // An enemy who fell after the player was alone, both told at once: they were three.
    let steps = round(&[
        (20_300, Step::Look((2, 20_000, Some(19_900)), (3, 20_000, Some(19_900)))),
        (31_500, Step::Look((1, 30_000, Some(29_900)), (2, 31_000, Some(30_900)))),
        (40_000, live(3)),
        (45_000, over("CT", "", 3)),
    ]);
    assert_eq!(clutches("CT", &steps).first().map(|(_, own)| own.value), Some(3));
}

/// A number read of a picture before the round's end may arrive after it; one of a picture
/// after it says nothing.
#[test]
fn a_number_that_arrives_after_the_end_counts_by_its_pictures_time() {
    let rest = [(30_100, live(1)), (31_000, over("CT", "", 1)), (31_200, alone(1))];
    // The kill came with the enemies' last: the player was alone at 30 s, the kill at 30.1 s.
    let told = clutches("CT", &round(&rest));
    assert_eq!(
        told.iter().map(|(index, own)| (*index, own.time)).collect::<Vec<_>>(),
        [(4, ms(31_000))]
    );
    let late = Step::Look((1, 31_500, Some(31_400)), (1, 20_000, None));
    let rest = [(30_100, live(1)), (31_000, over("CT", "", 1)), (31_800, late)];
    assert_eq!(clutches("CT", &round(&rest)), []);
}

/// One round has at most one, and the next round begins anew.
#[test]
fn a_round_tells_one_clutch_and_the_next_begins_anew() {
    let mut steps = round(&[
        (30_300, alone(2)),
        (45_000, over("CT", "defused", 0)),
        (45_500, over("CT", "defused", 0)),
        (46_000, alone(2)),
    ]);
    steps.extend([
        (55_000, FREEZE),
        (70_000, live(0)),
        (80_000, live(1)),
        (81_000, over("CT", "", 1)),
    ]);
    assert_eq!(clutches("CT", &steps).len(), 1);
    // A 1 that a higher number follows was a misreading: nobody comes back in a round.
    let steps = round(&[
        (30_300, alone(2)),
        (31_300, Step::Look((3, 31_000, Some(30_900)), (2, 20_000, None))),
        (45_000, over("CT", "defused", 0)),
    ]);
    assert_eq!(clutches("CT", &steps), []);
}

/// The picture is looked at only while a clutch can still come of it.
#[test]
fn the_numbers_are_wanted_only_while_the_player_lives_in_a_played_round() {
    let mut tracker = Cs2Tracker::new();
    let mut wants = |at: i64, step: Step| {
        let Step::Post(post) = step else { unreachable!("a payload") };
        tracker.feed(&payload("CT", post), ms(at)).for_each(drop);
        tracker.wants_counts()
    };
    assert!(!wants(0, FREEZE), "freeze time");
    assert!(wants(10_000, live(0)));
    assert!(!wants(20_000, over("T", "", 0)), "decided");
    assert!(!wants(26_000, FREEZE));
    assert!(wants(40_000, live(0)));
    assert!(!wants(50_000, dead(0)), "dead");
    assert!(!wants(51_000, watches("live", "")), "watching");
    assert!(!wants(52_000, live(0)), "a bot taken over");
    assert!(!wants(60_000, FREEZE));
    assert!(wants(75_000, live(0)), "the next round");
}

#[test]
fn a_player_without_a_side_has_no_clutch() {
    let steps = round(&[(30_300, alone(1)), (45_000, over("CT", "defused", 0))]);
    assert_eq!(clutches("SPECTATOR", &steps), []);
}

/// Every decided round leaves one line for the log, by which a missed or a wrong clutch can be
/// traced (`game_cs2`, module `clutch`, The log).
#[test]
fn a_decided_round_leaves_a_line_for_the_log() {
    let (won, lost) = (over("CT", "", 1), over("T", "", 1));
    let lines = |rest: &[(i64, Step)]| played("CT", &round(rest)).1;
    assert_eq!(
        lines(&[(30_300, alone(2)), (45_000, won), (45_500, won)]),
        ["round won, living last read as 1 to 2, the last one for 15.0 s against 2 (kills \
          since: 1): a clutch"]
    );
    assert_eq!(
        lines(&[(30_300, alone(2)), (40_000, live(1)), (45_000, lost)]),
        ["round lost, living last read as 1 to 2, the last one for 15.0 s against 2 (kills \
          since: 1): no clutch"]
    );
    assert_eq!(lines(&[(45_000, won)]), ["round won, no number of living players read"]);
}
