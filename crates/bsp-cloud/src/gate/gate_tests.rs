use std::collections::HashSet;

use crate::TargetId;
use crate::settings::{S3Target, TargetCheck, TimeWindow, Weekdays};
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::units::Bitrate;

use super::*;

const NOW: Timestamp = Timestamp::from_hns(1_000_000_000_000);
/// Monday 2026-11-09, 12:00 local time.
const MONDAY_NOON: WallTime = WallTime::from_unix_millis(1_794_225_600_000);

fn target() -> CloudTarget {
    CloudTarget {
        id: TargetId::new("r2").unwrap(),
        name: "R2".to_owned(),
        kind: TargetKind::S3(S3Target {
            endpoint: "https://example.r2.cloudflarestorage.com".to_owned(),
            bucket: "clips".to_owned(),
            ..S3Target::default()
        }),
        after_upload: crate::settings::AfterUpload::Keep,
        last_check: Some(TargetCheck {
            at: WallTime::from_unix_millis(1),
            can_delete: true,
            stores_crc64nvme: false,
        }),
    }
}

/// Every gate open.
fn open<'a>(target: &'a CloudTarget, limits: &'a NetworkLimits) -> Facts<'a> {
    Facts {
        enabled: true,
        target: Some(target),
        keys_stored: true,
        limits,
        recorder: Recorder::NoGame { since: NOW - NO_GAME_FOR },
        connection: Connection { internet: true, metered: false },
        line: Line::Quiet,
        paused: false,
        by_hand: false,
        now: NOW,
        local: MONDAY_NOON,
    }
}

fn minutes(hour: u16, minute: u16) -> u16 {
    hour * 60 + minute
}

fn at(day: i64, hour: i64, minute: i64) -> WallTime {
    let ms = (day * 24 * 60 + hour * 60 + minute) * 60_000;
    WallTime::from_unix_millis(MONDAY_NOON.as_unix_millis() - 12 * 3_600_000 + ms)
}

#[test]
fn every_row_of_the_gate_table_closes_with_its_own_reason() {
    let (target, limits) = (target(), NetworkLimits::default());
    let open = open(&target, &limits);
    assert_eq!(check(&open), Ok(()), "all gates open");

    let no_endpoint = CloudTarget { kind: TargetKind::S3(S3Target::default()), ..target.clone() };
    let untested = CloudTarget { last_check: None, ..target.clone() };
    let hours = NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::ALL, start: 0, end: minutes(6, 0) }],
        ..NetworkLimits::default()
    };
    let rows: [(&str, Facts<'_>, WaitReason); 14] = [
        ("module: off", Facts { enabled: false, ..open }, WaitReason::ModuleOff),
        ("module: no target", Facts { target: None, ..open }, WaitReason::NoTarget),
        ("module: empty", Facts { target: Some(&no_endpoint), ..open }, WaitReason::NoTarget),
        ("module: keys", Facts { keys_stored: false, ..open }, WaitReason::KeysMissing),
        ("module: check", Facts { target: Some(&untested), ..open }, WaitReason::NotTested),
        ("game: no answer", Facts { recorder: Recorder::NoAnswer, ..open }, WaitReason::NoRecorder),
        ("game: a game", Facts { recorder: Recorder::Game, ..open }, WaitReason::Game),
        (
            "game: 59.9 s without one",
            Facts {
                recorder: Recorder::NoGame { since: NOW - NO_GAME_FOR + TimeSpan::from_hns(1) },
                ..open
            },
            WaitReason::AfterGame,
        ),
        (
            "connection: none",
            Facts { connection: Connection { internet: false, metered: false }, ..open },
            WaitReason::Offline,
        ),
        (
            "connection: metered",
            Facts { connection: Connection { internet: true, metered: true }, ..open },
            WaitReason::Metered,
        ),
        ("hours", Facts { limits: &hours, ..open }, WaitReason::OutsideHours),
        (
            "quiet line: measuring",
            Facts { line: Line::Measuring, ..open },
            WaitReason::LineMeasuring,
        ),
        ("quiet line: busy", Facts { line: Line::Busy, ..open }, WaitReason::LineBusy),
        ("pause", Facts { paused: true, ..open }, WaitReason::Paused),
    ];
    for (row, facts, reason) in rows {
        assert_eq!(check(&facts), Err(reason), "{row}");
    }
    let unreadable = Facts { line: Line::Unreadable, ..open };
    assert_eq!(check(&unreadable), Err(WaitReason::LineUnreadable));
}

#[test]
fn the_first_closed_gate_in_the_tables_order_is_the_reason() {
    let (target, limits) = (target(), NetworkLimits::default());
    let hours = NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::ALL, start: 0, end: 1 }],
        ..NetworkLimits::default()
    };
    // Every gate closed; then they open one by one, from the top of the table.
    let mut facts = Facts {
        enabled: false,
        recorder: Recorder::Game,
        connection: Connection { internet: false, metered: true },
        limits: &hours,
        line: Line::Busy,
        paused: true,
        ..open(&target, &limits)
    };
    assert_eq!(check(&facts), Err(WaitReason::ModuleOff));
    facts.enabled = true;
    assert_eq!(check(&facts), Err(WaitReason::Game));
    facts.recorder = Recorder::NoGame { since: NOW - NO_GAME_FOR };
    assert_eq!(check(&facts), Err(WaitReason::Offline));
    facts.connection.internet = true;
    assert_eq!(check(&facts), Err(WaitReason::Metered));
    facts.connection.metered = false;
    assert_eq!(check(&facts), Err(WaitReason::OutsideHours));
    facts.limits = &limits;
    assert_eq!(check(&facts), Err(WaitReason::LineBusy));
    facts.line = Line::Quiet;
    assert_eq!(check(&facts), Err(WaitReason::Paused));
    facts.paused = false;
    assert_eq!(check(&facts), Ok(()));
}

/// A running game does not hold back an upload the user started: an upload by hand passes the game
/// gate, the hours and the quiet line, with a game, in the minute after one and without the
/// recorder; the module, the connection and the pause hold it as every upload, and an automatic one
/// waits as before.
#[test]
fn an_upload_by_hand_waits_for_the_module_the_connection_and_the_pause_alone() {
    let (target, limits) = (target(), NetworkLimits::default());
    let hours = NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::ALL, start: 0, end: 1 }],
        ..NetworkLimits::default()
    };
    let just_ended = Recorder::NoGame { since: NOW - TimeSpan::from_secs(1) };
    for (recorder, reason) in [
        (Recorder::Game, WaitReason::Game),
        (just_ended, WaitReason::AfterGame),
        (Recorder::NoAnswer, WaitReason::NoRecorder),
    ] {
        let automatic = Facts { recorder, ..open(&target, &limits) };
        assert_eq!(check(&automatic), Err(reason), "an automatic upload waits");
        let by_hand = Facts { by_hand: true, ..automatic };
        assert_eq!(check(&by_hand), Ok(()), "{recorder:?}: the user's own upload goes");
    }
    let closed = Facts {
        recorder: Recorder::Game,
        limits: &hours,
        line: Line::Busy,
        by_hand: true,
        ..open(&target, &limits)
    };
    assert_eq!(check(&closed), Ok(()), "nor the hours, nor the quiet line");
    let untested = CloudTarget { last_check: None, ..target.clone() };
    assert_eq!(check(&Facts { target: Some(&untested), ..closed }), Err(WaitReason::NotTested));
    let offline = Connection { internet: false, metered: false };
    assert_eq!(check(&Facts { connection: offline, ..closed }), Err(WaitReason::Offline));
    let metered = Connection { internet: true, metered: true };
    assert_eq!(check(&Facts { connection: metered, ..closed }), Err(WaitReason::Metered));
    assert_eq!(check(&Facts { paused: true, ..closed }), Err(WaitReason::Paused));
    for reason in WaitReason::ALL {
        let said = reason.until().contains("Upload now does not wait");
        assert_eq!(said, reason.automatic_only(), "{reason:?} says whom it holds");
    }
}

#[test]
fn a_metered_connection_is_open_when_the_owner_allowed_it_and_the_rate_closes_nothing() {
    let target = target();
    let allowed = NetworkLimits {
        metered: true,
        rate_limit: Some(Bitrate::from_mbps(1)),
        ..NetworkLimits::default()
    };
    let metered = Connection { internet: true, metered: true };
    assert_eq!(check(&Facts { connection: metered, ..open(&target, &allowed) }), Ok(()));
    let offline = Connection { internet: false, metered: true };
    let facts = Facts { connection: offline, ..open(&target, &allowed) };
    assert_eq!(check(&facts), Err(WaitReason::Offline), "allowed metered is still no internet");
}

#[test]
fn the_hours_follow_the_local_weekday_and_minute() {
    let nights = NetworkLimits {
        hours: vec![
            TimeWindow { days: Weekdays::WORKDAYS, start: minutes(22, 0), end: minutes(6, 0) },
            TimeWindow { days: Weekdays::of(&[6]), start: minutes(9, 0), end: minutes(9, 30) },
        ],
        ..NetworkLimits::default()
    };
    // Day 0 is Monday 2026-11-09.
    for (day, hour, minute, open, what) in [
        (0, 12, 0, false, "Monday noon"),
        (0, 21, 59, false, "a minute before the window"),
        (0, 22, 0, true, "the window's first minute"),
        (1, 5, 59, true, "Tuesday morning, Monday's window"),
        (1, 6, 0, false, "the end is outside"),
        (4, 23, 0, true, "Friday night"),
        (5, 3, 0, true, "Saturday morning, Friday's window"),
        (5, 23, 0, false, "Saturday is no workday"),
        (6, 9, 15, true, "Sunday's half hour"),
        (6, 9, 30, false, "after it"),
        (7, 3, 0, false, "Monday morning: Sunday night has no window"),
        (-3, 23, 30, true, "the Friday before"),
    ] {
        assert_eq!(in_hours(&nights, at(day, hour, minute)), open, "{what}");
    }
    assert!(in_hours(&NetworkLimits::default(), at(2, 3, 0)), "no window is always");
    let before_1970 = WallTime::from_unix_millis(-1);
    let wednesday_night = NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::of(&[2]), start: minutes(23, 0), end: 0 }],
        ..NetworkLimits::default()
    };
    assert!(in_hours(&wednesday_night, before_1970), "1969-12-31 23:59 was a Wednesday");
}

#[test]
fn each_wait_reason_has_its_own_sentence() {
    let texts: Vec<&str> = WaitReason::ALL.iter().map(|reason| reason.text()).collect();
    assert_eq!(
        texts,
        [
            "Cloud uploads are switched off.",
            "No cloud target is set up.",
            "The target's keys are missing.",
            "The connection test has not passed yet.",
            "The recorder is not running.",
            "A game is running.",
            "Waiting for a minute without a game.",
            "No internet connection.",
            "The connection is metered.",
            "Outside the upload hours.",
            "Checking that the connection is quiet.",
            "This PC is using the connection.",
            "The network adapter's counters cannot be read.",
            "Uploads are paused.",
        ]
    );
    let distinct: HashSet<WaitReason> = WaitReason::ALL.into_iter().collect();
    assert_eq!(distinct.len(), WaitReason::ALL.len(), "ALL names every reason once");
}

#[test]
fn the_game_gate_opens_after_a_minute_of_no_game_reports_without_a_break() {
    let (target, limits) = (target(), NetworkLimits::default());
    let second = TimeSpan::from_secs(1);
    let game = RecorderState::Buffering { game: GameId::new("cs2") };
    let reason = |watch: &GameWatch, now: Timestamp| {
        let facts = Facts { recorder: watch.recorder(now), now, ..open(&target, &limits) };
        check(&facts).err()
    };
    let mut watch = GameWatch::new();
    assert_eq!(reason(&watch, NOW), Some(WaitReason::NoRecorder), "no report yet");

    // A report every second: no game for 59 s, then the minute is full.
    let mut now = NOW;
    for _ in 0..60 {
        watch.report(&RecorderState::WaitingForGame, now);
        assert_eq!(reason(&watch, now), Some(WaitReason::AfterGame));
        now = now + second;
    }
    watch.report(&RecorderState::WaitingForGame, now);
    assert_eq!(reason(&watch, now), None, "60 s after the first report without a game");

    // A game closes the gate with its first report, and the minute starts again after it.
    now = now + second;
    watch.report(&game, now);
    assert_eq!(reason(&watch, now), Some(WaitReason::Game));
    now = now + second;
    watch.report(&RecorderState::WaitingForGame, now);
    assert_eq!(reason(&watch, now + TimeSpan::from_secs(4)), Some(WaitReason::AfterGame));

    // A silent recorder is no answer, and what it says afterwards counts from then.
    let silent = now + game::SILENT_AFTER + TimeSpan::from_hns(1);
    assert_eq!(reason(&watch, now + game::SILENT_AFTER), Some(WaitReason::AfterGame));
    assert_eq!(reason(&watch, silent), Some(WaitReason::NoRecorder));
    let back = silent + TimeSpan::from_secs(120);
    watch.report(&RecorderState::WaitingForGame, back);
    assert_eq!(watch.recorder(back), Recorder::NoGame { since: back });

    watch.lost();
    assert_eq!(reason(&watch, back), Some(WaitReason::NoRecorder), "the pipe closed");
}
