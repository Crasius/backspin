use bsp_cloud::gate::check;
use bsp_cloud::settings::{TimeWindow, Weekdays};
use bsp_model::time::WallTime;

use super::*;

const NOW: Timestamp = Timestamp::from_hns(10_000_000_000);

/// Limits whose only window is the minute before midnight on no day: never open.
fn never() -> NetworkLimits {
    NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::NONE, start: 1439, end: 0 }],
        ..NetworkLimits::default()
    }
}

/// Facts with every gate after the module's closed.
fn all_closed(limits: &NetworkLimits) -> Facts<'_> {
    Facts {
        module: None,
        limits,
        recorder: Recorder::Game,
        connection: Connection { internet: false, metered: false },
        line: Line::Busy,
        paused: true,
        by_hand: false,
        now: NOW,
        local: WallTime::from_unix_millis(0),
    }
}

#[test]
fn a_stage_sees_its_own_gates_and_takes_the_later_ones_for_open() {
    let never = never();
    let closed = all_closed(&never);
    assert_eq!(check(&staged(&closed, Stage::Module)), Ok(()), "the module gate alone");
    assert_eq!(check(&staged(&closed, Stage::Local)), Err(WaitReason::Offline));
    let online = Facts { connection: ONLINE, ..closed };
    assert_eq!(check(&staged(&online, Stage::Local)), Err(WaitReason::OutsideHours));
    let always = NetworkLimits::default();
    let in_hours = Facts { limits: &always, ..online };
    assert_eq!(
        check(&staged(&in_hours, Stage::Local)),
        Err(WaitReason::Paused),
        "the pause shows before the recorder is asked"
    );
    let resumed = Facts { paused: false, ..in_hours };
    assert_eq!(check(&staged(&resumed, Stage::Local)), Ok(()), "game and line not looked at");
    assert_eq!(check(&staged(&resumed, Stage::Game)), Err(WaitReason::Game));
    let no_game = Facts { recorder: Recorder::NoGame { since: NOW - NO_GAME_FOR }, ..resumed };
    assert_eq!(check(&staged(&no_game, Stage::Game)), Ok(()), "the line not looked at");
    assert_eq!(check(&staged(&no_game, Stage::Line)), Err(WaitReason::LineBusy));
    assert_eq!(
        check(&staged(&no_game, Stage::Line)),
        check(&no_game),
        "the last stage hides nothing"
    );
}

/// The stage an upload by hand stops after says the connection and the pause, not the hours.
#[test]
fn by_hand_the_local_stage_says_the_connection_and_the_pause_and_not_the_hours() {
    let never = never();
    let closed = all_closed(&never);
    let by_hand = Facts { by_hand: true, ..closed };
    assert_eq!(check(&staged(&by_hand, Stage::Local)), Err(WaitReason::Offline));
    let online = Facts { connection: ONLINE, ..by_hand };
    assert_eq!(check(&staged(&online, Stage::Local)), Err(WaitReason::Paused), "not the hours");
    let resumed = Facts { paused: false, ..online };
    assert_eq!(check(&staged(&resumed, Stage::Local)), Ok(()));
}
