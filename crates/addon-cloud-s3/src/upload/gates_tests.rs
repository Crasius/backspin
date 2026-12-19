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

/// The stage an upload by hand stops after says go with a game reported, without the
/// recorder and with a busy line outside the hours, and still says the connection and the pause;
/// the same facts hold an automatic upload at each of those gates.
#[test]
fn by_hand_the_local_stage_passes_what_holds_only_the_automatic_uploads() {
    let (target, never) = (target(), never());
    let closed = all_closed(&target, &never);
    let by_hand = Facts { by_hand: true, ..closed };
    assert_eq!(check(&staged(&by_hand, Stage::Local)), Err(WaitReason::Offline));
    let online = Facts { connection: ONLINE, ..by_hand };
    assert_eq!(check(&staged(&online, Stage::Local)), Err(WaitReason::Paused), "not the hours");
    let resumed = Facts { paused: false, ..online };
    assert_eq!(check(&staged(&resumed, Stage::Local)), Ok(()));
    assert_eq!(check(&resumed), Ok(()), "a game, a busy line: no later stage holds it");
    let no_recorder = Facts { recorder: Recorder::NoAnswer, ..resumed };
    assert_eq!(check(&no_recorder), Ok(()), "it needs no recorder");
    let automatic = Facts { by_hand: false, ..resumed };
    assert_eq!(check(&staged(&automatic, Stage::Local)), Err(WaitReason::OutsideHours));
    let always = NetworkLimits::default();
    let in_hours = Facts { limits: &always, ..automatic };
    assert_eq!(check(&staged(&in_hours, Stage::Game)), Err(WaitReason::Game));
    let silent = Facts { recorder: Recorder::NoAnswer, ..in_hours };
    assert_eq!(check(&staged(&silent, Stage::Game)), Err(WaitReason::NoRecorder));
}

#[test]
fn a_closed_module_gate_shows_at_every_stage() {
    let (target, never) = (target(), never());
    let off = Facts { enabled: false, ..all_closed(&target, &never) };
    for stage in [Stage::Module, Stage::Local, Stage::Game, Stage::Line] {
        assert_eq!(check(&staged(&off, stage)), Err(WaitReason::ModuleOff), "{stage:?}");
    }
    let untested = CloudTarget { last_check: None, ..target.clone() };
    let facts = all_closed(&untested, &never);
    assert_eq!(check(&staged(&facts, Stage::Module)), Err(WaitReason::NotTested));
}

#[test]
fn the_stage_before_the_game_counts_a_minute_without_one() {
    let (target, never) = (target(), never());
    let closed = all_closed(&target, &never);
    let staged = staged(&closed, Stage::Local);
    assert_eq!(staged.recorder, Recorder::NoGame { since: NOW - NO_GAME_FOR });
    assert_eq!(staged.line, Line::Quiet);
}

#[test]
fn each_closed_gate_is_looked_at_again_only_as_often_as_it_can_change() {
    for (reason, connected, wait) in [
        (WaitReason::ModuleOff, true, None),
        (WaitReason::NoTarget, true, None),
        (WaitReason::KeysMissing, true, None),
        (WaitReason::NotTested, true, None),
        (WaitReason::Paused, true, None),
        (WaitReason::Game, true, None),
        (WaitReason::NoRecorder, false, Some(RECONNECT)),
        (WaitReason::NoRecorder, true, Some(TICK)),
        (WaitReason::AfterGame, true, Some(TICK)),
        (WaitReason::Offline, true, Some(CONNECTION_FOR)),
        (WaitReason::Metered, true, Some(CONNECTION_FOR)),
        (WaitReason::OutsideHours, true, Some(HOURS_LOOK)),
        (WaitReason::LineMeasuring, true, Some(TICK)),
        (WaitReason::LineBusy, true, Some(TICK)),
        (WaitReason::LineUnreadable, true, Some(TICK)),
    ] {
        assert_eq!(look_again(reason, connected), wait, "{reason:?}");
    }
    assert_eq!(WaitReason::ALL.len(), 14, "a new reason needs its row above");
}
