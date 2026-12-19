//! The holder rule as a table (rule `testing`, pure domain logic): the hold, a focus on no
//! running game, the holder's exit, the recording pin, the full-screen rank, the run a third
//! game ends and the held focus that begins a waiting run.

use bsp_model::game::{Discovery, GameId, GameStore};
use bsp_model::time::{TimeSpan, Timestamp};

use super::{FOCUS_HOLD, Front, Rank, Seat};

fn ms(millis: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(millis)
}

fn id(game: &str) -> GameId {
    GameId::new(game)
}

/// A run of `game` that does not record, ranked `rank`.
fn seat(game: &GameId, rank: Rank) -> Seat<'_> {
    Seat { game, rank, recording: false }
}

/// A front whose holder is `holder`, with the focus on `focus` since `since`.
fn front(holder: &str, focus: Option<&str>, since: Timestamp) -> Front {
    let mut front = Front::default();
    front.hand_to(Some(id(holder)));
    front.observe(focus.map(id), since);
    front
}

/// A holder case: its name, the runs, the game in focus since 0 ms, the poll's time and the
/// holder expected.
type Case<'a> = (&'a str, &'a [Seat<'a>], Option<&'a str>, TimeSpan, &'a GameId);

#[test]
fn rank_puts_full_screen_below_every_other_way_a_game_is_found() {
    assert_eq!(Rank::of(Some(Discovery::Evidence)), Rank::Evidence);
    for found in [None, Some(Discovery::Added), Some(Discovery::Store(GameStore::Steam))] {
        assert_eq!(Rank::of(found), Rank::Game, "{found:?}");
    }
}

#[test]
fn the_holder_follows_a_focus_that_held_and_keeps_through_every_other_case() {
    let (a, b) = (id("a"), id("b"));
    let both = [seat(&a, Rank::Game), seat(&b, Rank::Game)];
    let a_full_screen = [seat(&a, Rank::Evidence), seat(&b, Rank::Game)];
    let both_full_screen = [seat(&a, Rank::Evidence), seat(&b, Rank::Evidence)];
    let b_full_screen = [seat(&a, Rank::Game), seat(&b, Rank::Evidence)];
    let a_records = [Seat { recording: true, ..seat(&a, Rank::Game) }, seat(&b, Rank::Game)];
    let just_under = FOCUS_HOLD - TimeSpan::from_millis(1);
    // (case, runs, the holder's focus since 0 ms, polled at, expected holder)
    let cases: [Case<'_>; 10] = [
        ("focus on the holder", &both, Some("a"), FOCUS_HOLD, &a),
        ("focus under the hold", &both, Some("b"), just_under, &a),
        ("focus over the hold", &both, Some("b"), FOCUS_HOLD, &b),
        ("focus on no running game", &both, None, FOCUS_HOLD, &a),
        ("focus on a game without a run", &both, Some("c"), FOCUS_HOLD, &a),
        ("a recording pins the holder", &a_records, Some("b"), FOCUS_HOLD, &a),
        ("full screen takes from full screen", &both_full_screen, Some("b"), FOCUS_HOLD, &b),
        ("a game takes from full screen", &a_full_screen, Some("b"), FOCUS_HOLD, &b),
        ("full screen never takes from a game", &b_full_screen, Some("b"), FOCUS_HOLD, &a),
        ("full screen alone holds", &[seat(&a, Rank::Evidence)], None, FOCUS_HOLD, &a),
    ];
    for (name, runs, focus, after, expected) in cases {
        let front = front("a", focus, ms(0));
        assert_eq!(front.choose(runs, ms(0) + after).as_ref(), Some(expected), "{name}");
    }
    assert_eq!(Front::default().choose(&[], ms(0)), None, "no runs, no holder");
}

/// The hold starts when the focus moves: polls that keep seeing the same game keep its start, a
/// detour through no game or another game starts it again.
#[test]
fn the_hold_counts_from_the_poll_that_first_saw_the_game_in_front() {
    let (a, b) = (id("a"), id("b"));
    let runs = [seat(&a, Rank::Game), seat(&b, Rank::Game)];
    let mut front = front("a", Some("b"), ms(0));
    front.observe(Some(id("b")), ms(250));
    assert_eq!(front.choose(&runs, ms(500)), Some(b.clone()), "two polls on B");
    let mut front = front_at_a();
    front.observe(Some(id("b")), ms(0));
    front.observe(None, ms(250));
    front.observe(Some(id("b")), ms(500));
    assert_eq!(front.choose(&runs, ms(750)), Some(a.clone()), "the detour started it again");
    assert_eq!(front.choose(&runs, ms(1000)), Some(b), "held from 500 ms");
}

/// A game in front without a run is named once the focus held on it, so its waiting run begins
/// (module doc, Room); no game in front names none.
#[test]
fn a_focus_is_held_after_the_hold_and_none_without_a_game_in_front() {
    let mut front = front_at_a();
    front.observe(Some(id("c")), ms(0));
    front.observe(Some(id("c")), ms(250));
    assert_eq!(front.focus_held(ms(250)), None, "under the hold");
    assert_eq!(front.focus_held(ms(500)), Some(&id("c")), "over the hold");
    front.observe(None, ms(750));
    assert_eq!(front.focus_held(ms(1500)), None, "no game in front");
}

fn front_at_a() -> Front {
    let mut front = Front::default();
    front.hand_to(Some(id("a")));
    front
}

/// The holder's run ends: the focused run takes over at once, else the run that held the
/// capture most recently, else the best ranked, the first of them.
#[test]
fn when_the_holders_run_ends_the_focused_run_takes_over_else_the_most_recent_holder() {
    let (a, b, c) = (id("a"), id("b"), id("c"));
    let mut front = front_at_a();
    front.hand_to(Some(b.clone()));
    front.hand_to(Some(c.clone()));
    front.forget(&c);
    let left = [seat(&a, Rank::Game), seat(&b, Rank::Game)];
    assert_eq!(front.choose(&left, ms(0)), Some(b.clone()), "B held after A");
    front.observe(Some(a.clone()), ms(0));
    assert_eq!(front.choose(&left, ms(0)), Some(a.clone()), "the focused run, no hold");
    let never_held = [seat(&a, Rank::Evidence), seat(&b, Rank::Game), seat(&c, Rank::Game)];
    assert_eq!(Front::default().choose(&never_held, ms(0)), Some(b), "the best ranked, first");
}

/// A third game ends the run that held the capture least recently, a run that never held it
/// first, never the holder.
#[test]
fn a_third_game_ends_the_run_that_held_least_recently_never_the_holder() {
    let (a, b) = (id("a"), id("b"));
    let mut front = front_at_a();
    front.hand_to(Some(b.clone()));
    assert_eq!(front.evicted(&[&a, &b]), Some(&a), "B holds");
    front.hand_to(Some(a.clone()));
    assert_eq!(front.evicted(&[&a, &b]), Some(&b), "A holds");
    let fresh = id("fresh");
    assert_eq!(front.evicted(&[&b, &fresh, &a]), Some(&fresh), "never held before B");
    assert_eq!(front_at_a().evicted(&[&a]), None, "only the holder runs");
}
