//! Must-tests of the trigger policy (rule `testing`, pure domain logic): one test per rule, on
//! kinds the tests declare themselves, since no rule names a kind. `ROUNDS` is a game
//! like CS2 (a streak of kills with the tiers 2 to 5, a headshot that counts as a kill, a
//! one-tap that counts as a headshot) and the policy's game unless a test names another;
//! `FIGHTS` is a game whose streak goes by the least count alone. The shipped values: kills 10 s
//! before and 3 s after, the streak 12 and 4, an objective 30 and 4; fight span 90 s, watch
//! 30 s; every moment's target off but the objective's and the highscore's, and the streak on
//! with every tier and at least two kills, so a round and a fight need two kills, and a kill,
//! which only feeds the streak, brings the streak's 12 s and 4 s. The default two-minute replay
//! buffer makes a group final at the latest 115 s after its window's start.

use bsp_model::event::{ClipDefault, Event, EventDef, EventSource, Mark, Role, Words};
use bsp_model::game::GameId;
use bsp_model::settings::{AutoClipSettings, RuleTable, Streak, Target};
use bsp_model::time::{TimeSpan, Timestamp};

use super::*;

const fn kind(
    id: &'static str,
    clip: ClipDefault,
    role: Role,
    counts_as: Option<&'static str>,
) -> EventDef {
    EventDef {
        id,
        words: Words { one: "", many: "", title: "", hint: None },
        value: None,
        mark: Mark::Plain,
        clip,
        role,
        counts_as,
        weight: 0,
    }
}

const fn moment(id: &'static str, clip: ClipDefault) -> EventDef {
    kind(id, clip, Role::Moment, None)
}

const OFF: ClipDefault = ClipDefault::new(false, 10, 3);
static MULTI_KILL: EventDef = kind(
    "multi_kill",
    ClipDefault::new(true, 12, 4),
    Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] },
    None,
);
/// The streak of a game without tiers.
static FIGHT: EventDef = kind(
    "multi_kill",
    ClipDefault::new(true, 12, 4),
    Role::Streak { of: "kill", tiers: &[] },
    None,
);
static KILL: EventDef = moment("kill", OFF);
static HEADSHOT: EventDef = kind("headshot", OFF, Role::Moment, Some("kill"));
static ONE_TAP: EventDef = kind("one_tap", OFF, Role::Moment, Some("headshot"));
static DEATH: EventDef = moment("death", OFF);
static ROUND_WIN: EventDef = moment("round_win", ClipDefault::new(false, 15, 4));
/// A kind no shipped game has: on, decided late, so it reaches back 30 s.
static OBJECTIVE: EventDef = moment("objective", ClipDefault::new(true, 30, 4));
static HIGHSCORE: EventDef = moment("highscore", ClipDefault::new(true, 5, 6));

const ROUNDS: &[&EventDef] =
    &[&MULTI_KILL, &HEADSHOT, &ONE_TAP, &KILL, &ROUND_WIN, &DEATH, &OBJECTIVE, &HIGHSCORE];
const FIGHTS: &[&EventDef] = &[&FIGHT, &KILL, &DEATH];

const NO_REQUESTS: [(Timestamp, ClipRequest); 0] = [];
/// The default replay buffer and one long enough that its limit never decides.
const RING: i64 = 120;
const LONG_RING: i64 = 600;

/// What happens at a time: an event of a kind with its lead, or the round state its source
/// reports.
#[derive(Clone, Copy)]
enum Input {
    Event(&'static EventDef, TimeSpan),
    Round(RoundState),
}

use Input::Round;
use RoundState::{Over, Playing};

/// A plain event of `kind`.
fn ev(kind: &'static EventDef) -> Input {
    Input::Event(kind, TimeSpan::ZERO)
}

/// The end of a run of `secs` seconds: `kind` with that lead.
fn run_of(kind: &'static EventDef, secs: i64) -> Input {
    Input::Event(kind, TimeSpan::from_secs(secs))
}

fn at(secs: i64) -> Timestamp {
    Timestamp::from_hns(0) + TimeSpan::from_secs(secs)
}

/// Feeds the policy an event of `kind` at `secs`, the end of a run of `lead`.
fn feed(policy: &mut TriggerPolicy, (kind, lead): (&'static EventDef, TimeSpan), secs: i64) {
    policy.on_event(&Event::new(kind, at(secs), EventSource::GameApi).after(lead));
}

/// Feeds the policy a kill at `secs`.
fn kill(policy: &mut TriggerPolicy, secs: i64) {
    feed(policy, (&KILL, TimeSpan::ZERO), secs);
}

fn game(id: &str) -> GameId {
    GameId::new(id)
}

fn policy_with(settings: &AutoClipSettings, ring: i64) -> TriggerPolicy {
    let mut policy = TriggerPolicy::new(settings, TimeSpan::from_secs(ring));
    policy.set_game(Some((game("cs2"), ROUNDS)));
    policy
}

fn policy(settings: &AutoClipSettings) -> TriggerPolicy {
    policy_with(settings, RING)
}

/// The shipped settings with `change` made to the rules of the policy's game.
fn rules(change: impl FnOnce(&mut RuleTable)) -> AutoClipSettings {
    let mut settings = AutoClipSettings::default();
    settings.edit(&game("cs2"), ROUNDS, change);
    settings
}

fn target<'a>(table: &'a mut RuleTable, kind: &EventDef) -> &'a mut Target {
    table.target_mut(kind.id).unwrap_or_else(|| panic!("the table holds `{}`", kind.id))
}

fn streak(table: &mut RuleTable) -> &mut Streak {
    target(table, &MULTI_KILL).streak.as_mut().expect("a streak")
}

/// Chooses exactly `tiers` of the streak.
fn choose(table: &mut RuleTable, tiers: &[u32]) {
    for tier in [2, 3, 4, 5] {
        streak(table).set_tier(tier, tiers.contains(&tier));
    }
}

/// The shipped settings with only the streak's `tiers` chosen.
fn with_tiers(tiers: &[u32]) -> AutoClipSettings {
    rules(|table| choose(table, tiers))
}

/// `script` in a round that is played from one second before its first input.
fn in_a_round(script: &[(i64, Input)]) -> Vec<(i64, Input)> {
    let start = script.first().map_or(0, |(secs, _)| secs - 1);
    std::iter::once((start, Round(Playing))).chain(script.iter().copied()).collect()
}

/// Kills at `secs`.
fn kills(secs: &[i64]) -> Vec<(i64, Input)> {
    secs.iter().map(|&s| (s, ev(&KILL))).collect()
}

/// Feeds `script` (in time order) and polls every 100 ms from its first input to `until`
/// seconds, as the control thread does; the requests with their poll time.
fn run(
    policy: &mut TriggerPolicy,
    script: &[(i64, Input)],
    until: i64,
) -> Vec<(Timestamp, ClipRequest)> {
    let mut requests = Vec::new();
    let mut inputs = script.iter().peekable();
    let mut now = at(script.first().map_or(0, |(secs, _)| *secs));
    while now <= at(until) {
        while let Some(&(secs, input)) = inputs.next_if(|(secs, _)| at(*secs) <= now) {
            match input {
                Input::Event(kind, lead) => feed(policy, (kind, lead), secs),
                Round(state) => policy.on_round(state, at(secs)),
            }
        }
        while let Some(request) = policy.poll(now) {
            requests.push((now, request));
        }
        now = now + TimeSpan::from_millis(100);
    }
    requests
}

fn window(request: &ClipRequest) -> (Timestamp, Timestamp) {
    (request.start, request.end)
}

fn windows(requests: &[(Timestamp, ClipRequest)]) -> Vec<(Timestamp, Timestamp)> {
    requests.iter().map(|(_, r)| window(r)).collect()
}

/// The windows with the time each was emitted.
fn timed(requests: &[(Timestamp, ClipRequest)]) -> Vec<(Timestamp, (Timestamp, Timestamp))> {
    requests.iter().map(|(polled, r)| (*polled, window(r))).collect()
}

/// The times of a request's markers: which events it holds.
fn times(request: &ClipRequest) -> Vec<Timestamp> {
    request.markers.iter().map(|m| m.time).collect()
}

#[test]
fn two_kills_80_s_apart_are_one_clip_final_once_the_span_and_the_watch_passed() {
    let script = kills(&[100, 180]);
    let requests = run(&mut policy_with(&AutoClipSettings::default(), LONG_RING), &script, 300);
    // The span ends at 190 s, the watch after the last kill at 210 s.
    assert_eq!(timed(&requests), [(at(210), (at(88), at(184)))]);
    assert_eq!(times(&requests[0].1), [at(100), at(180)]);
    assert_eq!(requests[0].1.game, game("cs2"));
}

#[test]
fn a_kill_after_the_span_joins_within_the_watch_and_one_after_both_opens_a_new_group() {
    let settings = AutoClipSettings::default();
    // 195 s is past the span (190 s) but 25 s after the last kill.
    let requests = run(&mut policy(&settings), &kills(&[100, 170, 195]), 400);
    assert_eq!(windows(&requests), [(at(88), at(199))]);
    // 35 s after the last kill once the span has passed: a new group.
    let mut policy = policy(&settings);
    let requests = run(&mut policy, &kills(&[100, 160, 195, 200]), 400);
    assert_eq!(timed(&requests), [(at(190), (at(88), at(164))), (at(285), (at(183), at(204)))]);
    assert_eq!(policy.stats().merged, 2);
}

#[test]
fn a_chain_of_kills_25_s_apart_is_one_group_until_the_replay_buffer_limit() {
    let mut policy = policy(&AutoClipSettings::default());
    let script = kills(&[100, 125, 150, 175, 200, 225, 250, 275, 300]);
    let requests = run(&mut policy, &script, 400);
    // A window spans at most 115 s: the kill at 200 s would make it 116 s (88 s to 204 s), so
    // it ends the group and starts anew, as the kill at 300 s does. That last one stays alone.
    assert_eq!(timed(&requests), [(at(200), (at(88), at(179))), (at(300), (at(188), at(279)))]);
    assert_eq!(times(&requests[0].1), [at(100), at(125), at(150), at(175)]);
    assert_eq!(requests[1].1.markers.len(), 4);
}

/// The ring rule at the policy's level; the engine's test is in `bsp-engine`'s
/// `control::detect_tests`. Without it the group waited for its watch until 210 s, when a
/// two-minute ring holds 90 s and nothing before, and the clip starts at 88 s.
#[test]
fn a_group_is_final_before_its_start_leaves_the_replay_buffer() {
    let mut policy = policy(&AutoClipSettings::default());
    let requests = run(&mut policy, &kills(&[100, 140, 180, 206, 210]), 400);
    let first = (at(203), (at(88), at(184)));
    assert_eq!(timed(&requests)[0], first);
    assert_eq!(windows(&requests)[1], (at(194), at(214)), "a later kill opens a new group");
}

#[test]
fn a_group_never_outgrows_a_short_replay_buffer() {
    let mut policy = policy_with(&AutoClipSettings::default(), 30);
    let script: Vec<i64> = (100..=172).step_by(8).collect();
    let requests = run(&mut policy, &kills(&script), 300);
    assert_eq!(requests.len(), 5);
    let limit = TimeSpan::from_secs(30) - RING_MARGIN;
    assert!(requests.iter().all(|(_, r)| r.end.since(r.start) <= limit));
    let markers: usize = requests.iter().map(|(_, r)| r.markers.len()).sum();
    assert_eq!(markers, 10, "every kill is in exactly one clip");
}

#[test]
fn a_single_kill_saves_nothing_and_stays_a_marker() {
    let mut policy = policy(&AutoClipSettings::default());
    assert_eq!(run(&mut policy, &kills(&[100]), 400), NO_REQUESTS);
    let stats = policy.stats();
    assert_eq!((stats.no_target, stats.markers, stats.requests), (1, 1, 0));
}

#[test]
fn a_streak_of_two_or_a_moment_whose_target_is_on_is_a_clip() {
    let mut policy = policy(&AutoClipSettings::default());
    let script = [(98, ev(&KILL)), (100, ev(&KILL)), (300, ev(&OBJECTIVE))];
    let requests = run(&mut policy, &script, 500);
    assert_eq!(windows(&requests), [(at(86), at(104)), (at(270), at(304))]);
}

/// Module doc, A streak is counted, never sent: the policy counts a group's moments, and no
/// source sends an event of a streak's kind. One that came anyway is no moment: it takes no
/// part, whatever its target says, and adds no count. An event of a kind the game does not
/// declare takes no part either. Both stay markers.
#[test]
fn an_event_of_a_streaks_kind_or_of_no_declared_kind_takes_no_part() {
    static STRANGE: EventDef = moment("strange", ClipDefault::new(true, 10, 3));
    let double = [(100, ev(&KILL)), (105, ev(&KILL)), (105, ev(&MULTI_KILL))];
    let mut round = policy(&with_tiers(&[3, 4, 5]));
    assert_eq!(run(&mut round, &in_a_round(&double), 400), NO_REQUESTS, "two kills, no third");
    assert_eq!((round.stats().no_target, round.stats().markers), (1, 3), "they stay markers");
    // Two of them beside one kill are no three kills: one kill is no streak.
    let script = [(100, ev(&KILL)), (100, ev(&MULTI_KILL)), (101, ev(&MULTI_KILL))];
    let mut fight = policy(&AutoClipSettings::default());
    assert_eq!(run(&mut fight, &script, 400), NO_REQUESTS, "a fight of one kill");
    // Alone each opens no group, the streak's with its target on and the unknown kind's with
    // its own shipped switch on.
    for kind in [&MULTI_KILL, &STRANGE] {
        let mut alone = policy(&AutoClipSettings::default());
        assert_eq!(run(&mut alone, &[(100, ev(kind))], 400), NO_REQUESTS, "{}", kind.id);
        assert_eq!((alone.stats().no_target, alone.stats().markers), (0, 1), "{}", kind.id);
    }
}

/// The tiers judge a round (CS2): each tier is its own choice and matches the round's kills
/// exactly.
#[test]
fn each_tier_is_its_own_choice_and_matches_the_rounds_kills_exactly() {
    let three = |secs: &[i64]| run(&mut policy(&with_tiers(&[3])), &in_a_round(&kills(secs)), 500);
    assert_eq!(three(&[100, 105]), NO_REQUESTS, "two kills are no 3K");
    assert_eq!(windows(&three(&[300, 301, 302])), [(at(288), at(306))], "three kills");
    assert_eq!(three(&[100, 101, 102, 103]), NO_REQUESTS, "four kills are 4K, not 3K");
    // The last tier is five kills or more.
    let mut ace = policy(&with_tiers(&[5]));
    let requests = run(&mut ace, &in_a_round(&kills(&[100, 101, 102, 103, 104, 105])), 400);
    assert_eq!(requests.len(), 1, "six kills are an ace");
}

/// The tiers: a round that crosses 2K, 3K and 4K stays one clip with its kills
/// and its round win, one marker per moment: the four kills and the win.
#[test]
fn a_cs2_round_that_crosses_three_tiers_is_still_one_clip() {
    let settings = rules(|table| {
        choose(table, &[2, 3, 4]);
        target(table, &ROUND_WIN).enabled = true;
    });
    let mut policy = policy(&settings);
    let script = [
        (85, Round(Playing)),
        (100, ev(&KILL)),
        (110, ev(&KILL)),
        (120, ev(&KILL)),
        (130, ev(&KILL)),
        (140, Round(Over)),
        (140, ev(&ROUND_WIN)),
        (147, Round(Playing)),
    ];
    let requests = run(&mut policy, &script, 400);
    assert_eq!(timed(&requests), [(at(147), (at(88), at(144)))]);
    let kinds: Vec<&str> = requests[0].1.markers.iter().map(|m| m.kind.id()).collect();
    assert_eq!(kinds, ["kill", "kill", "kill", "kill", "round_win"], "one marker per moment");
    assert_eq!(policy.stats().requests, 1);
}

/// A game without rounds (THE FINALS, Battlefield 6) reports kills, and a fight under
/// the fight span is a multi-kill from the least kills the user set: one kill fewer makes no
/// clip, the least make one, and the kills beyond them join the same clip.
#[test]
fn a_fight_is_a_multi_kill_from_its_least_kills_and_more_kills_join_the_same_clip() {
    let finals = |least| {
        let mut settings = AutoClipSettings::default();
        settings.edit(&game("the-finals"), FIGHTS, |table| streak(table).least = least);
        let mut policy = TriggerPolicy::new(&settings, TimeSpan::from_secs(RING));
        policy.set_game(Some((game("the-finals"), FIGHTS)));
        policy
    };
    let mut policy = finals(4);
    assert_eq!(run(&mut policy, &kills(&[100, 110, 120]), 400), NO_REQUESTS, "one kill short");
    assert_eq!((policy.stats().no_target, policy.stats().markers), (1, 3), "they stay markers");
    let requests = run(&mut finals(4), &kills(&[100, 110, 120, 130]), 400);
    assert_eq!(windows(&requests), [(at(88), at(134))], "the least kills");
    let seven = [100, 110, 120, 130, 140, 150, 160];
    let requests = run(&mut finals(4), &kills(&seven), 400);
    assert_eq!(windows(&requests), [(at(88), at(164))], "one clip, grown by the kills beyond");
    assert_eq!(requests[0].1.markers.len(), 7);
    // Above the tiers' five: a fight of eight kills is no multi-kill at nine and one at eight.
    let eight = [100, 105, 110, 115, 120, 125, 130, 135];
    assert_eq!(run(&mut finals(9), &kills(&eight), 400), NO_REQUESTS);
    assert_eq!(run(&mut finals(8), &kills(&eight), 400).len(), 1);
}

/// The tiers judge rounds only and the least count fights only, so one streak serves both.
#[test]
fn a_fight_ignores_the_tiers_and_a_round_ignores_the_least_count() {
    let settings = rules(|table| {
        choose(table, &[2]);
        streak(table).least = 4;
    });
    let four = kills(&[100, 101, 102, 103]);
    let two = kills(&[100, 101]);
    assert_eq!(run(&mut policy(&settings), &four, 400).len(), 1, "a fight of four");
    assert_eq!(run(&mut policy(&settings), &two, 400), NO_REQUESTS, "a fight of two");
    assert_eq!(run(&mut policy(&settings), &in_a_round(&two), 400).len(), 1, "a 2K round");
    assert_eq!(run(&mut policy(&settings), &in_a_round(&four), 400), NO_REQUESTS, "4K is off");
}

/// A streak of a made-up kind goes by the tiers its own kind declares: the combo of a game
/// with rounds counts hits and has the tiers 3 and 6, six standing for six and more.
#[test]
fn a_streak_of_a_made_up_kind_goes_by_its_own_tiers() {
    static HIT: EventDef = moment("hit", ClipDefault::new(false, 2, 1));
    static COMBO: EventDef = kind(
        "combo",
        ClipDefault::new(true, 5, 2),
        Role::Streak { of: "hit", tiers: &[3, 6] },
        None,
    );
    const ARENA: &[&EventDef] = &[&HIT, &COMBO];
    let arena = |settings: &AutoClipSettings| {
        let mut policy = TriggerPolicy::new(settings, TimeSpan::from_secs(RING));
        policy.set_game(Some((game("arena"), ARENA)));
        policy
    };
    let hits = |n: i64| -> Vec<(i64, Input)> { (0..n).map(|i| (100 + i, ev(&HIT))).collect() };
    let shipped = AutoClipSettings::default();
    for (n, clips) in [(2, 0), (3, 1), (4, 0), (5, 0), (6, 1), (9, 1)] {
        let requests = run(&mut arena(&shipped), &in_a_round(&hits(n)), 300);
        assert_eq!(requests.len(), clips, "a round of {n} hits");
    }
    // The hits only feed the combo, so they bring its seconds: 5 s before the first, 2 s after
    // the last.
    let requests = run(&mut arena(&shipped), &in_a_round(&hits(3)), 300);
    assert_eq!(windows(&requests), [(at(95), at(104))]);
    // Only the chosen tiers.
    let mut only_six = AutoClipSettings::default();
    only_six.edit(&game("arena"), ARENA, |table| {
        target(table, &COMBO).streak.as_mut().unwrap().set_tier(3, false);
    });
    assert_eq!(run(&mut arena(&only_six), &in_a_round(&hits(3)), 300), NO_REQUESTS);
    assert_eq!(run(&mut arena(&only_six), &in_a_round(&hits(7)), 300).len(), 1);
    // Outside a round the least count decides: two hits are a combo.
    assert_eq!(run(&mut arena(&shipped), &hits(2), 300).len(), 1);
}

/// Module doc, A group's window: a streak's seconds reach its clip through the moments it
/// counts, with no event of the streak's kind (regression: the Before
/// and After of a streak's row reached a clip only through CS2's count event and did nothing in
/// a game without one). Two hits with the combo on and the Hit target off make the combo's clip
/// with the combo row's seconds; with the Hit target on each hit brings its own.
#[test]
fn a_moment_that_only_feeds_a_streak_brings_the_streaks_seconds() {
    static HIT: EventDef = moment("hit", ClipDefault::new(false, 2, 1));
    static COMBO: EventDef =
        kind("combo", ClipDefault::new(true, 5, 2), Role::Streak { of: "hit", tiers: &[] }, None);
    const ARENA: &[&EventDef] = &[&HIT, &COMBO];
    let two_hits = |change: fn(&mut RuleTable)| {
        let mut settings = AutoClipSettings::default();
        settings.edit(&game("arena"), ARENA, change);
        let mut policy = TriggerPolicy::new(&settings, TimeSpan::from_secs(RING));
        policy.set_game(Some((game("arena"), ARENA)));
        let requests = run(&mut policy, &[(100, ev(&HIT)), (101, ev(&HIT))], 300);
        (windows(&requests), requests.first().map(|(_, request)| times(request)))
    };
    let both = Some(vec![at(100), at(101)]);
    let streak_only = two_hits(|_| {});
    assert_eq!(streak_only, (vec![(at(95), at(103))], both.clone()), "the Combo row's seconds");
    let owner_set = two_hits(|table| {
        let combo = target(table, &COMBO);
        combo.pre_roll = TimeSpan::from_secs(20);
        combo.post_roll = TimeSpan::from_secs(8);
    });
    assert_eq!(owner_set, (vec![(at(80), at(109))], both.clone()), "the row's changed seconds");
    let hit_on = two_hits(|table| target(table, &HIT).enabled = true);
    assert_eq!(hit_on, (vec![(at(98), at(102))], both), "the Hit row's while that is on");
    let combo_off = two_hits(|table| target(table, &COMBO).enabled = false);
    assert_eq!(combo_off, (Vec::new(), None), "no target is on: no clip");
}

/// The Kill target is its own: with it on, a single kill clips whatever the least count is.
#[test]
fn the_kill_target_clips_a_single_kill_beside_a_streak_of_many_kills() {
    let single = |kill_on| {
        let settings = rules(|table| {
            streak(table).least = 6;
            target(table, &KILL).enabled = kill_on;
        });
        run(&mut policy(&settings), &kills(&[100]), 400)
    };
    assert_eq!(windows(&single(true)), [(at(90), at(103))]);
    assert_eq!(single(false), NO_REQUESTS);
}

#[test]
fn the_kill_target_clips_every_single_kill_with_the_streak_off() {
    let settings = rules(|table| {
        target(table, &KILL).enabled = true;
        target(table, &MULTI_KILL).enabled = false;
    });
    let requests = run(&mut policy(&settings), &kills(&[100]), 400);
    assert_eq!(timed(&requests), [(at(190), (at(90), at(103)))]);
    assert_eq!(times(&requests[0].1), [at(100)]);
}

/// Module doc, Counts as: a kind satisfies the targets of every kind it counts as, over every
/// link of its chain. With only Kill on, a headshot makes a clip and so does a one-tap (two
/// links); before, a headshot followed the Headshot target alone and stayed a marker
/// here. A one-tap and a plain kill are two kills for the streak.
#[test]
fn a_kind_satisfies_the_targets_of_every_kind_it_counts_as() {
    let kill_on = rules(|table| {
        target(table, &KILL).enabled = true;
        target(table, &MULTI_KILL).enabled = false;
    });
    for (kind, name) in [(&HEADSHOT, "a headshot"), (&ONE_TAP, "a one-tap")] {
        let requests = run(&mut policy(&kill_on), &[(100, ev(kind))], 400);
        assert_eq!(windows(&requests), [(at(90), at(103))], "{name} with only Kill on");
        // One moment is one event and one marker: no kill marker beside it.
        assert_eq!(times(&requests[0].1), [at(100)], "{name} is the clip's one marker");
    }
    let mut none = policy(&rules(|table| target(table, &MULTI_KILL).enabled = false));
    assert_eq!(run(&mut none, &[(100, ev(&ONE_TAP))], 400), NO_REQUESTS, "no target is on");
    assert_eq!((none.stats().no_target, none.stats().markers), (0, 1), "it took no part");
    // The other way round it does not hold: a kill is no headshot.
    let headshot_on = rules(|table| {
        target(table, &HEADSHOT).enabled = true;
        target(table, &MULTI_KILL).enabled = false;
    });
    assert_eq!(run(&mut policy(&headshot_on), &kills(&[100]), 400), NO_REQUESTS);

    // A one-tap and a plain kill in one round with only the tier 2 chosen: one clip of both.
    let pair = in_a_round(&[(100, ev(&ONE_TAP)), (105, ev(&KILL))]);
    let requests = run(&mut policy(&with_tiers(&[2])), &pair, 400);
    assert_eq!(windows(&requests), [(at(88), at(109))]);
    assert_eq!(times(&requests[0].1), [at(100), at(105)]);
    let one = in_a_round(&[(100, ev(&ONE_TAP))]);
    assert_eq!(run(&mut policy(&with_tiers(&[2])), &one, 400), NO_REQUESTS, "one kill");
}

/// Module doc, A group's window: an event brings the seconds of its own target while that is
/// on, else those of the nearest target it counts as that is on, else those of the streak it
/// only feeds.
#[test]
fn an_event_brings_the_seconds_of_the_nearest_target_it_satisfies() {
    let one_tap = |on: &[&EventDef]| {
        let settings = rules(|table| {
            for kind in [&MULTI_KILL, &KILL, &HEADSHOT, &ONE_TAP] {
                target(table, kind).enabled = on.iter().any(|on| on.id == kind.id);
            }
            let rolls = [(&KILL, 10, 3), (&HEADSHOT, 20, 6), (&ONE_TAP, 30, 9)];
            for (kind, pre, post) in rolls {
                target(table, kind).pre_roll = TimeSpan::from_secs(pre);
                target(table, kind).post_roll = TimeSpan::from_secs(post);
            }
        });
        let script = [(100, ev(&ONE_TAP)), (101, ev(&ONE_TAP))];
        windows(&run(&mut policy(&settings), &script, 400))
    };
    assert_eq!(one_tap(&[&HEADSHOT]), [(at(80), at(107))], "the Headshot row's");
    assert_eq!(one_tap(&[&HEADSHOT, &KILL]), [(at(80), at(107))], "the nearer of the two");
    assert_eq!(one_tap(&[&KILL]), [(at(90), at(104))], "the Kill row's, two links away");
    assert_eq!(one_tap(&[&ONE_TAP, &HEADSHOT, &KILL]), [(at(70), at(110))], "its own");
    assert_eq!(one_tap(&[&MULTI_KILL]), [(at(88), at(105))], "it only feeds the streak: its row's");
}

#[test]
fn a_cs2_round_is_one_clip_whatever_the_gaps_final_at_the_rounds_end() {
    let mut policy = policy_with(&AutoClipSettings::default(), LONG_RING);
    let script = [
        (85, Round(Playing)),
        (100, ev(&KILL)),
        (170, ev(&KILL)),
        (180, Round(Over)),
        // The next round's freeze time: the round has ended.
        (187, Round(Playing)),
        // 100 s apart: past both the span and the watch, still one round.
        (200, ev(&KILL)),
        (300, ev(&KILL)),
        (310, Round(Over)),
        (317, Round(Playing)),
    ];
    let requests = run(&mut policy, &script, 500);
    assert_eq!(timed(&requests), [(at(187), (at(88), at(174))), (at(317), (at(188), at(304)))]);
    assert_eq!(policy.stats().round_ends, 2);
}

#[test]
fn kills_on_both_sides_of_a_round_end_are_two_clips() {
    let mut policy = policy(&AutoClipSettings::default());
    let script = [
        (85, Round(Playing)),
        (100, ev(&KILL)),
        (110, ev(&KILL)),
        (120, Round(Over)),
        (127, Round(Playing)),
        (140, ev(&KILL)),
        (150, ev(&KILL)),
        (160, Round(Over)),
        (167, Round(Playing)),
    ];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(timed(&requests), [(at(127), (at(88), at(114))), (at(167), (at(128), at(154)))]);
}

#[test]
fn a_kill_and_the_win_after_the_round_was_decided_still_join_its_round() {
    let mut policy = policy(&rules(|table| target(table, &ROUND_WIN).enabled = true));
    let script = [
        (85, Round(Playing)),
        (100, ev(&KILL)),
        (150, Round(Over)),
        (150, ev(&ROUND_WIN)),
        (152, ev(&KILL)),
        (157, Round(Playing)),
    ];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(timed(&requests), [(at(157), (at(88), at(156)))]);
    assert_eq!(times(&requests[0].1), [at(100), at(150), at(152)], "the kill, the win, the kill");
}

#[test]
fn the_last_round_of_a_match_ends_its_group_after_the_watch() {
    let mut policy = policy(&AutoClipSettings::default());
    let script = [(85, Round(Playing)), (100, ev(&KILL)), (110, ev(&KILL)), (120, Round(Over))];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(timed(&requests), [(at(150), (at(88), at(114)))]);
}

#[test]
fn the_rounds_go_with_the_game() {
    let mut policy = policy(&AutoClipSettings::default());
    policy.on_round(Playing, at(85));
    policy.set_game(Some((game("the-finals"), FIGHTS)));
    // Without rounds, two kills 100 s apart are two single kills.
    assert_eq!(run(&mut policy, &kills(&[100, 200]), 400), NO_REQUESTS);
    assert_eq!(policy.stats().no_target, 2);
}

#[test]
fn clip_window_uses_event_time_not_save_time() {
    let mut policy = policy(&AutoClipSettings::default());
    kill(&mut policy, 100);
    kill(&mut policy, 105);
    // The recorder polls late (a long save before, a busy thread): the window stays the events'.
    let request = policy.poll(at(400)).unwrap();
    assert_eq!(window(&request), (at(88), at(109)));
}

#[test]
fn each_event_brings_its_own_rolls() {
    let mut policy = policy(&AutoClipSettings::default());
    // An objective is decided late and reaches back 30 s.
    let script = [(100, ev(&KILL)), (105, ev(&KILL)), (112, ev(&OBJECTIVE))];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(windows(&requests), [(at(82), at(116))]);
}

#[test]
fn cooldown_suppresses_clips_that_start_too_soon_after_the_last() {
    let mut policy = policy(&rules(|table| table.cooldown = TimeSpan::from_secs(120)));
    let requests = run(&mut policy, &kills(&[100, 105, 225, 232, 236]), 500);
    // 225 s is within 120 s of the first clip's end (109 s); 232 s is not.
    assert_eq!(windows(&requests), [(at(88), at(109)), (at(220), at(240))]);
    assert_eq!(policy.stats().cooldown_skipped, 1);
    // The skipped kill still marks the clip whose window holds it.
    assert_eq!(times(&requests[1].1), [at(225), at(232), at(236)]);
}

/// Regression: a poll round that cuts every pending group at
/// once (the recorder's flush polls at a time past all of them) finished the open group first,
/// and with 4 final groups waiting that pushed the oldest due one out: 4 requests, 1 dropped.
#[test]
fn a_poll_round_returns_four_due_final_groups_and_the_final_open_one_without_a_drop() {
    let settings = rules(|table| {
        table.fight_span = TimeSpan::ZERO;
        table.watch = TimeSpan::ZERO;
    });
    let mut policy = policy(&settings);
    // Five fights of two kills each and no poll between them: each fight makes the one before it
    // final, so 4 final groups wait and the fifth is open.
    for secs in [20, 30, 40, 50, 60] {
        kill(&mut policy, secs);
        kill(&mut policy, secs + 1);
    }
    let requests: Vec<ClipRequest> = std::iter::from_fn(|| policy.poll(at(100))).collect();
    let windows: Vec<_> = requests.iter().map(window).collect();
    let fights = [20, 30, 40, 50, 60].map(|secs| (at(secs - 12), at(secs + 5)));
    assert_eq!(windows, fights);
    let stats = policy.stats();
    assert_eq!((stats.requests, stats.groups_dropped), (5, 0));
}

#[test]
fn kinds_that_are_off_do_not_trigger_but_mark_the_clips_around_them() {
    // Deaths are off as shipped.
    let mut policy = policy(&AutoClipSettings::default());
    assert_eq!(run(&mut policy, &[(50, ev(&DEATH))], 90), NO_REQUESTS);
    let script = [(95, ev(&DEATH)), (100, ev(&KILL)), (104, ev(&KILL))];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(requests.len(), 1);
    assert_eq!(times(&requests[0].1), [at(95), at(100), at(104)], "the death marks it");
}

#[test]
fn a_games_own_rules_decide_its_targets_seconds_and_grouping() {
    let settings = rules(|table| {
        target(table, &MULTI_KILL).enabled = false;
        let death = target(table, &DEATH);
        death.enabled = true;
        death.pre_roll = TimeSpan::from_secs(5);
        death.post_roll = TimeSpan::from_secs(1);
        table.fight_span = TimeSpan::ZERO;
        table.watch = TimeSpan::ZERO;
    });
    let mut policy = policy(&settings);
    assert_eq!(run(&mut policy, &kills(&[100, 102]), 199), NO_REQUESTS, "no multi-kill in cs2");
    // A death is a target of its own there: a clip with cs2's seconds.
    let requests = run(&mut policy, &[(200, ev(&DEATH))], 299);
    assert_eq!(windows(&requests), [(at(195), at(201))], "cs2's own death seconds");

    // Another game follows what ships: deaths off, kills make a fight under 90 s.
    policy.set_game(Some((game("the-finals"), FIGHTS)));
    let script = [(300, ev(&DEATH)), (400, ev(&KILL)), (460, ev(&KILL))];
    let requests = run(&mut policy, &script, 700);
    assert_eq!(requests.len(), 1);
    assert_eq!(times(&requests[0].1), [at(400), at(460)], "the two kills, not the death");
    assert_eq!(requests[0].1.game, game("the-finals"));
}

#[test]
fn no_clips_without_a_game_or_for_a_disabled_game() {
    let valorant = game("valorant");
    let settings =
        AutoClipSettings { disabled_games: vec![valorant.clone()], ..AutoClipSettings::default() };
    let mut policy = policy(&settings);
    policy.set_game(None);
    kill(&mut policy, 100);
    policy.set_game(Some((valorant, ROUNDS)));
    kill(&mut policy, 120);
    assert_eq!(run(&mut policy, &[], 400), NO_REQUESTS);
    assert_eq!(policy.stats().game_skipped, 2);
}

/// Module doc, The game's rule table: a group is decided by the game and the table it opened
/// with, whatever game runs when it ends. THE FINALS has its streak off here: a fight that
/// opened in CS2 still clips after the game changed, and one that opened in THE FINALS makes
/// no clip under CS2's table.
#[test]
fn a_group_keeps_the_game_and_the_table_it_opened_with() {
    let finals = game("the-finals");
    let mut settings = AutoClipSettings::default();
    settings.edit(&finals, FIGHTS, |table| target(table, &FIGHT).enabled = false);
    let mut policy = policy(&settings);
    kill(&mut policy, 100);
    kill(&mut policy, 102);
    policy.set_game(Some((finals, FIGHTS)));
    let request = policy.poll(at(200)).expect("CS2's table decides the fight that opened in CS2");
    assert_eq!(request.game, game("cs2"));
    assert_eq!(window(&request), (at(88), at(106)));

    kill(&mut policy, 300);
    kill(&mut policy, 302);
    policy.set_game(Some((game("cs2"), ROUNDS)));
    assert_eq!(policy.poll(at(500)), None, "THE FINALS' table: its streak is off");
    assert_eq!(policy.stats().markers, 2, "the two kills took no part there");
}

/// A highscore's clip reaches back over its run to the countdown, comes alone and is final once
/// its results have passed: a fight before it ends at the run, and kills in its results stay
/// its markers (module doc, A run is its own clip). The lead makes the run, not the kind: an
/// event of the same kind without one joins a group like every moment.
#[test]
fn a_run_clips_its_whole_length_alone() {
    let highscore = run_of(&HIGHSCORE, 60);
    let mut policy = policy_with(&AutoClipSettings::default(), LONG_RING);
    let script = [
        (12, ev(&KILL)),
        (14, ev(&KILL)),
        (70, highscore),
        (135, highscore),
        (137, ev(&KILL)),
        (139, ev(&KILL)),
    ];
    let requests = run(&mut policy, &script, 400);
    let expected = [
        (at(70), (at(0), at(18))),
        // 5 s before the run's start, 6 s after its end; the next run's countdown overlaps.
        (at(76), (at(5), at(76))),
        (at(141), (at(70), at(141))),
    ];
    assert_eq!(timed(&requests), expected);
    assert_eq!(times(&requests[2].1), [at(135), at(137), at(139)], "the run's end, two kills");
    assert_eq!(policy.stats().merged, 1, "only the fight's second kill joined a group");
    let holds: Vec<Option<Timestamp>> = requests.iter().map(|(_, r)| r.holds).collect();
    assert_eq!(holds, [None, Some(at(10)), Some(at(75))], "a run's clip names the run's start");

    let mut policy = policy_with(&AutoClipSettings::default(), LONG_RING);
    let script = [(500, ev(&KILL)), (502, ev(&HIGHSCORE)), (504, ev(&KILL))];
    let requests = run(&mut policy, &script, 700);
    assert_eq!(windows(&requests), [(at(488), at(508))], "no lead: one group of the three");
    assert_eq!(requests[0].1.holds, None);
}

/// A run longer than the replay buffer holds makes no clip and stays a marker; a run that fits
/// makes its clip (module doc, A run's clip holds its start).
#[test]
fn a_run_longer_than_the_replay_buffer_makes_no_clip() {
    // A 60 s buffer keeps windows of 55 s: the long run's 71 s window would start after it.
    let mut policy = policy_with(&AutoClipSettings::default(), 60);
    let script = [(100, run_of(&HIGHSCORE, 60)), (200, run_of(&HIGHSCORE, 30))];
    let requests = run(&mut policy, &script, 300);
    assert_eq!(timed(&requests), [(at(206), (at(165), at(206)))]);
    assert_eq!(requests[0].1.holds, Some(at(170)));
    assert_eq!((policy.stats().too_long, policy.stats().markers), (1, 1));
}
