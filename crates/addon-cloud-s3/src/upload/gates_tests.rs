use bsp_cloud::TargetId;
use bsp_cloud::gate::check;
use bsp_cloud::settings::{
    AfterUpload, CloudTarget, S3Target, TargetCheck, TargetKind, TimeWindow, Weekdays,
};
use bsp_model::time::WallTime;

use super::*;

const NOW: Timestamp = Timestamp::from_hns(10_000_000_000);

fn target() -> CloudTarget {
    CloudTarget {
        id: TargetId::new("r2").unwrap(),
        name: "R2".to_owned(),
        kind: TargetKind::S3(S3Target {
            endpoint: "https://example.invalid".to_owned(),
            bucket: "clips".to_owned(),
            ..S3Target::default()
        }),
        after_upload: AfterUpload::Keep,
        last_check: Some(TargetCheck {
            at: WallTime::from_unix_millis(1),
            can_delete: true,
            stores_crc64nvme: false,
        }),
    }
}

/// Limits whose only window is the minute before midnight on no day: never open.
fn never() -> NetworkLimits {
    NetworkLimits {
        hours: vec![TimeWindow { days: Weekdays::NONE, start: 1439, end: 0 }],
        ..NetworkLimits::default()
    }
}

/// Facts with every gate after the module's closed.
fn all_closed<'a>(target: &'a CloudTarget, limits: &'a NetworkLimits) -> Facts<'a> {
    Facts {
        enabled: true,
        target: Some(target),
        keys_stored: true,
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
    let (target, never) = (target(), never());
    let closed = all_closed(&target, &never);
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
    let (target, never) = (target(), never());
    let closed = all_closed(&target, &never);
    let by_hand = Facts { by_hand: true, ..closed };
    assert_eq!(check(&staged(&by_hand, Stage::Local)), Err(WaitReason::Offline));
    let online = Facts { connection: ONLINE, ..by_hand };
    assert_eq!(check(&staged(&online, Stage::Local)), Err(WaitReason::Paused), "not the hours");
    let resumed = Facts { paused: false, ..online };
    assert_eq!(check(&staged(&resumed, Stage::Local)), Ok(()));
}
