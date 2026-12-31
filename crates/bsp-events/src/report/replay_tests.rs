//! Must-tests of the alignment and the replay (rule `testing`, pure domain logic) on a test
//! game's kinds: a streak of kills with the tiers 2 to 5 (on, 12 s before and 4 s after), the
//! kill itself (off; it feeds the streak) and a round win without a time of its own (off unless
//! a test turns it on, 15 s and 4 s), as `policy_tests` declares them. The report's zero is the
//! engine's time zero unless a test aligns it, and the replay buffer is the default two minutes.

use bsp_i18n::Text;
use bsp_integration::{ReportAnchor, ReportEvent};
use bsp_model::event::{ClipDefault, Mark, Role, Words};
use bsp_model::settings::RuleTable;

use super::*;

const fn kind(id: &'static str, clip: ClipDefault, role: Role) -> EventDef {
    EventDef {
        id,
        words: Words {
            one: Text::plain(""),
            many: Text::plain(""),
            title: Text::plain(""),
            hint: None,
        },
        value: None,
        mark: Mark::Plain,
        clip,
        role,
        counts_as: None,
        weight: 0,
    }
}

static MULTI_KILL: EventDef = kind(
    "multi_kill",
    ClipDefault::new(true, 12, 4),
    Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] },
);
static KILL: EventDef = kind("kill", ClipDefault::new(false, 10, 3), Role::Moment);
static ROUND_WIN: EventDef = kind("round_win", ClipDefault::new(false, 15, 4), Role::Moment);
const KINDS: &[&EventDef] = &[&MULTI_KILL, &KILL, &ROUND_WIN];

fn game() -> GameId {
    GameId::new("test-game")
}

fn at(secs: i64) -> Timestamp {
    Timestamp::default() + TimeSpan::from_secs(secs)
}

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

/// A kill of `round` at `at_secs` on the report's clock.
fn kill(round: Option<u32>, at_secs: i64) -> ReportEvent {
    ReportEvent { kind: &KILL, at: Some(secs(at_secs)), round, value: 0 }
}

fn round_end(round: u32, at_secs: i64) -> ReportAnchor {
    ReportAnchor { moment: MatchMoment::RoundEnd(round), at: secs(at_secs) }
}

fn report(events: Vec<ReportEvent>) -> MatchReport {
    MatchReport { events, ..MatchReport::default() }
}

fn times(round_ends: &[(u32, i64)]) -> MatchTimes {
    let round_ends = round_ends.iter().map(|(round, end)| (*round, at(*end))).collect();
    MatchTimes { started: Some(at(900)), ended: None, round_ends }
}

/// The shipped rules with `change` made to the test game's.
fn rules(change: impl FnOnce(&mut RuleTable)) -> AutoClipSettings {
    let mut settings = AutoClipSettings::default();
    settings.edit(&game(), KINDS, change);
    settings
}

/// Replays `report` with its zero at the engine's time zero.
fn replayed(
    report: &MatchReport,
    times: &MatchTimes,
    auto_clips: &AutoClipSettings,
    recorded: &[Recorded],
) -> Replayed {
    let alignment =
        Alignment { zero: at(0), method: Method::RoundEnds, residuals: vec![TimeSpan::ZERO] };
    replay(&Replay {
        report,
        times,
        alignment: &alignment,
        auto_clips,
        buffer: secs(120),
        game: &game(),
        kinds: KINDS,
        recorded,
    })
}

/// The times of each request's markers: which events each clip holds.
fn held(replayed: &Replayed) -> Vec<Vec<Timestamp>> {
    let times = |request: &ClipRequest| request.markers.iter().map(|m| m.time).collect();
    replayed.requests.iter().map(times).collect()
}

#[test]
fn the_offset_is_the_median_over_the_round_ends_both_clocks_timed() {
    // The live source sees a round's end 2 s after the report's moment; the report's zero is at
    // 1000 s, and the anchors are off by -3, 0, +1 and +9 s.
    let lag = secs(2);
    let anchors = vec![round_end(0, 100), round_end(1, 200), round_end(2, 300), round_end(3, 400)];
    let timed = [(0, 1099), (1, 1202), (2, 1303), (3, 1411), (7, 5000)];
    let report = MatchReport { anchors, ..MatchReport::default() };

    let odd = align(&report, &times(&timed[..3]), lag, None).expect("three anchors");
    assert_eq!((odd.zero, odd.method), (at(1000), Method::RoundEnds));
    assert_eq!(odd.residuals, [secs(-3), secs(0), secs(1)]);
    assert_eq!(odd.spread(), secs(3));

    let even = align(&report, &times(&timed), lag, None).expect("four anchors");
    assert_eq!(even.zero, at(1000) + TimeSpan::from_millis(500), "the mean of the middle two");
    assert_eq!(even.spread(), TimeSpan::from_millis(8500));

    let one = align(&report, &times(&timed[3..]), lag, Some(at(7))).expect("one anchor");
    assert_eq!((one.zero, one.spread()), (at(1009), TimeSpan::ZERO));
}

#[test]
fn without_round_ends_the_matchs_end_aligns_then_the_wall_clock_then_nothing() {
    let end = ReportAnchor { moment: MatchMoment::MatchEnd, at: secs(600) };
    let report = MatchReport { anchors: vec![round_end(4, 100), end], ..MatchReport::default() };
    let ended = MatchTimes { ended: Some(at(1601)), ..times(&[(9, 50)]) };
    let by_end = align(&report, &ended, secs(1), Some(at(7))).expect("the match's end");
    assert_eq!((by_end.zero, by_end.method), (at(1000), Method::MatchEnd));
    assert_eq!(by_end.spread(), TimeSpan::ZERO);

    let not_ended = times(&[(9, 50)]);
    let by_wall = align(&report, &not_ended, secs(1), Some(at(7))).expect("the wall clock");
    assert_eq!((by_wall.zero, by_wall.method), (at(7), Method::WallClock));
    assert_eq!(by_wall.residuals, Vec::<TimeSpan>::new());
    assert_eq!(align(&report, &not_ended, secs(1), None), None, "nothing lines up");
}

#[test]
fn a_match_of_24_rounds_gives_one_request_a_round_in_order_and_drops_none() {
    // Round n runs from 1000 + 100 n; two kills in each, its end 90 s in.
    let base = |round: u32| 1000 + 100 * i64::from(round);
    let events: Vec<ReportEvent> =
        (0..24).flat_map(|n| [kill(Some(n), base(n) + 20), kill(Some(n), base(n) + 30)]).collect();
    let ends: Vec<(u32, i64)> = (0..24).map(|n| (n, base(n) + 90)).collect();
    let out = replayed(&report(events), &times(&ends), &AutoClipSettings::default(), &[]);
    let expected: Vec<Vec<Timestamp>> =
        (0..24).map(|n| vec![at(base(n) + 20), at(base(n) + 30)]).collect();
    assert_eq!(held(&out), expected);
    let windows: Vec<_> = out.requests.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(windows.first(), Some(&(at(1008), at(1034))), "the streak's 12 s and 4 s");
    assert!(out.requests.iter().all(|request| request.game == game()));
    assert_eq!((out.stats.groups_dropped, out.stats.requests, out.fed), (0, 24, 48));
    assert_eq!(out.requests_dropped, 0);
}

/// Round membership is the report's: the alignment is off by more than the gap between two
/// rounds here, and still no kill changes its round.
#[test]
fn a_kill_keeps_its_round_when_its_time_lies_past_the_rounds_end_or_before_its_start() {
    let events = vec![
        kill(Some(3), 1100),
        // Past its round's end at 1150, and past the next round's first kill.
        kill(Some(3), 1165),
        // Before the end of the round before it.
        kill(Some(4), 1140),
        kill(Some(4), 1160),
        kill(Some(4), 1200),
    ];
    let out = replayed(
        &report(events),
        &times(&[(3, 1150), (4, 1250)]),
        &AutoClipSettings::default(),
        &[],
    );
    let late = at(1165);
    // Round 4's early kills are held to one tick after round 3's clip, which ends 4 s after its
    // last kill. Round 4's clip begins before that and shows this kill too; it is no kill of the round.
    let start = late + secs(4) + TICK;
    assert_eq!(held(&out), [vec![at(1100), late], vec![late, start, start, at(1200)]]);
    assert_eq!(out.stats.groups_dropped, 0);
}

#[test]
fn a_round_the_live_source_did_not_time_still_ends() {
    let events =
        vec![kill(Some(0), 1000), kill(Some(0), 1010), kill(Some(1), 1100), kill(Some(1), 1105)];
    let out = replayed(&report(events), &times(&[]), &AutoClipSettings::default(), &[]);
    assert_eq!(held(&out), [vec![at(1000), at(1010)], vec![at(1100), at(1105)]]);
    assert_eq!(out.stats.round_ends, 1, "the second round's start ended the first");
}

#[test]
fn an_event_without_a_time_sits_at_its_rounds_end_and_is_left_out_without_one() {
    let win = |round| ReportEvent { kind: &ROUND_WIN, at: None, round: Some(round), value: 0 };
    let events = vec![kill(Some(2), 1100), win(2), win(5), ReportEvent { round: None, ..win(0) }];
    let wins_on = rules(|table| table.target_mut("round_win").unwrap().enabled = true);
    let out = replayed(&report(events), &times(&[(2, 1150)]), &wins_on, &[]);
    assert_eq!(held(&out), [vec![at(1100), at(1150)]], "the win at the round's end");
    assert_eq!((out.unplaced, out.fed), (2, 2), "round 5 was not timed, one names none");
}

#[test]
fn a_match_without_rounds_groups_its_kills_by_fights() {
    // Out of order, as a report may list them.
    let events = vec![kill(None, 1500), kill(None, 1000), kill(None, 1060), kill(None, 1505)];
    let out = replayed(&report(events), &times(&[]), &AutoClipSettings::default(), &[]);
    assert_eq!(held(&out), [vec![at(1000), at(1060)], vec![at(1500), at(1505)]]);
    assert_eq!(out.stats.round_ends, 0, "no round state was fed");
}

/// An event that names no round in a round match (a match win) goes into the round whose
/// stretch holds its time, and into the last round when it lies past every end.
#[test]
fn an_event_without_a_round_joins_the_round_that_holds_its_time() {
    let events = vec![
        kill(Some(0), 1000),
        kill(None, 1020),
        kill(Some(1), 1100),
        kill(None, 1160),
        kill(Some(1), 1110),
    ];
    let out = replayed(
        &report(events),
        &times(&[(0, 1050), (1, 1150)]),
        &AutoClipSettings::default(),
        &[],
    );
    assert_eq!(held(&out), [vec![at(1000), at(1020)], vec![at(1100), at(1110), at(1160)]]);
}

#[test]
fn the_pause_between_clips_and_a_tier_not_chosen_apply_as_in_a_live_round() {
    let rounds = |kills: &[(u32, i64)]| {
        report(kills.iter().map(|(round, secs)| kill(Some(*round), *secs)).collect())
    };
    let ends = times(&[(0, 1050), (1, 1150), (2, 1450)]);
    let played = rounds(&[(0, 1000), (0, 1005), (1, 1100), (1, 1105), (2, 1400), (2, 1405)]);

    let paused = rules(|table| table.cooldown = secs(120));
    let out = replayed(&played, &ends, &paused, &[]);
    // Round 1 starts within 120 s of the first clip's end (1009 s); round 2 does not.
    assert_eq!(held(&out), [vec![at(1000), at(1005)], vec![at(1400), at(1405)]]);
    assert_eq!(out.stats.cooldown_skipped, 2, "each kill of round 1");

    let threes = rules(|table| {
        let streak = table.target_mut("multi_kill").unwrap().streak.as_mut().unwrap();
        for tier in [2, 4, 5] {
            streak.set_tier(tier, false);
        }
    });
    let three = rounds(&[(0, 1000), (0, 1005), (1, 1100), (1, 1105), (1, 1110)]);
    let out = replayed(&three, &ends, &threes, &[]);
    assert_eq!(held(&out), [vec![at(1100), at(1105), at(1110)]], "two kills are no chosen tier");
    assert_eq!(out.stats.no_target, 1);
}

/// A long recording, by time: a recording holds its moments already.
#[test]
fn events_in_a_recordings_span_make_no_clip_and_a_running_one_gets_them_as_marks() {
    let events = vec![
        kill(Some(0), 1000),
        kill(Some(0), 1005),
        // Inside the recording that ended.
        kill(Some(1), 1100),
        kill(Some(1), 1105),
        // After the start of the one that still runs.
        kill(Some(2), 1300),
        kill(Some(2), 1305),
    ];
    let recorded = [
        Recorded { since: at(1090), until: Some(at(1200)) },
        Recorded { since: at(1250), until: None },
    ];
    let ends = times(&[(0, 1050), (1, 1150), (2, 1350)]);
    let out = replayed(&report(events), &ends, &AutoClipSettings::default(), &recorded);
    assert_eq!(held(&out), [vec![at(1000), at(1005)]], "the rest clips");
    let marks: Vec<Timestamp> = out.marks.iter().map(|mark| mark.time).collect();
    assert_eq!(marks, [at(1300), at(1305)]);
    assert_eq!((out.recorded, out.fed), (2, 2));
}

#[test]
fn a_report_on_another_zero_lands_on_the_engines_clock() {
    let events = vec![kill(Some(0), 10), kill(Some(0), 15)];
    let alignment = Alignment { zero: at(5000), method: Method::MatchEnd, residuals: Vec::new() };
    let out = replay(&Replay {
        report: &report(events),
        times: &times(&[(0, 5050)]),
        alignment: &alignment,
        auto_clips: &AutoClipSettings::default(),
        buffer: secs(120),
        game: &game(),
        kinds: KINDS,
        recorded: &[],
    });
    assert_eq!(held(&out), [vec![at(5010), at(5015)]]);
}
