//! Must-tests of the presence state (module doc): when the pipeline stops and starts, the bounded
//! tries after a return, and the bounded resume of a recording.

use bsp_model::game::GameId;
use bsp_model::ids::RecordingId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};

use super::*;

fn t(secs: i64) -> Timestamp {
    Timestamp::from_hns(secs * 10_000_000)
}

fn buffering(game: &str) -> RecorderState {
    RecorderState::Buffering { game: GameId::new(game) }
}

/// The process of the game.
const PID: u32 = 40;

fn recording(game: &str) -> RecorderState {
    RecorderState::Recording {
        game: GameId::new(game),
        id: RecordingId(1),
        buffering: true,
        elapsed: TimeSpan::ZERO,
    }
}

/// Regression: nothing handled sleep, resume or a lock.
#[test]
fn lock_sleep_and_disconnect_take_the_owner_away_until_none_of_them_holds() {
    let mut presence = Presence::default();
    let idle = RecorderState::WaitingForGame;
    let mut apply = |event| presence.apply(event, (&idle, None));
    assert_eq!(apply(PresenceEvent::Lock), Some(Turn::Away));
    assert_eq!(apply(PresenceEvent::Suspend), None, "already away");
    assert_eq!(apply(PresenceEvent::Resume), None, "still locked: the lock screen shows");
    assert_eq!(apply(PresenceEvent::Unlock), Some(Turn::Back));
    assert_eq!(apply(PresenceEvent::Suspend), Some(Turn::Away), "sleep without a lock");
    assert_eq!(apply(PresenceEvent::Resume), Some(Turn::Back));
    assert_eq!(apply(PresenceEvent::Disconnect), Some(Turn::Away), "another user's session");
    assert_eq!(apply(PresenceEvent::Lock), None);
    assert_eq!(apply(PresenceEvent::Connect), None, "back on screen, but locked");
    assert_eq!(apply(PresenceEvent::Unlock), Some(Turn::Back));
    assert_eq!(apply(PresenceEvent::Unlock), None, "a repeated event changes nothing");
}

/// The answer to a command while away.
fn reason(presence: &Presence) -> Option<&'static str> {
    presence.reason().map(Text::get)
}

#[test]
fn a_resume_without_a_suspend_restarts_a_running_pipeline() {
    let mut presence = Presence::default();
    let idle = RecorderState::WaitingForGame;
    assert_eq!(presence.apply(PresenceEvent::Resume, (&idle, Some(PID))), Some(Turn::Restart));
    assert!(!presence.away());
    presence.apply(PresenceEvent::Lock, (&idle, Some(PID)));
    assert_eq!(
        presence.apply(PresenceEvent::Resume, (&idle, Some(PID))),
        None,
        "it does not run while away"
    );
    assert_eq!(reason(&presence), Some("Recording is paused while Windows is locked"));
    presence.apply(PresenceEvent::Suspend, (&idle, Some(PID)));
    let asleep = Some("Recording is paused while the computer sleeps");
    assert_eq!(reason(&presence), asleep, "sleep is named first");
}

#[test]
fn a_failed_start_after_the_return_is_tried_five_more_times_two_seconds_apart() {
    let mut presence = Presence::default();
    let idle = RecorderState::WaitingForGame;
    presence.apply(PresenceEvent::Lock, (&idle, Some(PID)));
    presence.apply(PresenceEvent::Unlock, (&idle, Some(PID)));
    let mut now = t(100);
    let mut tries = Vec::new();
    while presence.after_start(false, now) {
        let next = presence.next_retry().unwrap();
        assert_eq!(next, now + RETRY_EVERY);
        now = next;
        tries.push(now);
    }
    assert_eq!(tries, [t(102), t(104), t(106), t(108), t(110)], "within 10 s of the return");
    assert_eq!(presence.next_retry(), None, "then it stays failed");

    // A try pending while the user leaves again is dropped; a start that works ends the tries.
    presence.apply(PresenceEvent::Lock, (&idle, Some(PID)));
    presence.apply(PresenceEvent::Unlock, (&idle, Some(PID)));
    assert!(presence.after_start(false, t(200)));
    presence.apply(PresenceEvent::Lock, (&idle, Some(PID)));
    assert_eq!(presence.next_retry(), None);
    presence.apply(PresenceEvent::Unlock, (&idle, Some(PID)));
    assert!(presence.after_start(true, t(300)));
    assert_eq!(presence.next_retry(), None);
}

#[test]
fn a_recording_starts_again_for_its_game_within_thirty_seconds_of_the_return() {
    let mut presence = Presence::default();
    presence.apply(PresenceEvent::Lock, (&recording("cs2"), Some(PID)));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(1)), "not while away");
    presence.apply(PresenceEvent::Unlock, (&RecorderState::WaitingForGame, Some(PID)));
    presence.after_start(true, t(10));
    assert!(
        !presence.recording_due((&RecorderState::WaitingForGame, Some(PID)), t(11)),
        "the game is not back"
    );
    assert!(!presence.recording_due((&buffering("dota2"), Some(PID)), t(12)), "another game");
    assert!(presence.recording_due((&buffering("cs2"), Some(PID)), t(13)), "its game is back");
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(14)), "once");

    // Past the wait, an old intent starts nothing.
    presence.apply(PresenceEvent::Suspend, (&recording("cs2"), Some(PID)));
    presence.apply(PresenceEvent::Resume, (&RecorderState::WaitingForGame, Some(PID)));
    presence.after_start(true, t(100));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(131)));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(132)), "and it is forgotten");

    // The game was started again meanwhile: another run, which nobody asked to record.
    presence.apply(PresenceEvent::Lock, (&recording("cs2"), Some(PID)));
    presence.apply(PresenceEvent::Unlock, (&RecorderState::WaitingForGame, None));
    presence.after_start(true, t(150));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID + 1)), t(151)));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(152)), "and it is forgotten");

    // A buffer without a recording resumes as a buffer only.
    presence.apply(PresenceEvent::Lock, (&buffering("cs2"), Some(PID)));
    presence.apply(PresenceEvent::Unlock, (&RecorderState::WaitingForGame, Some(PID)));
    presence.after_start(true, t(200));
    assert!(!presence.recording_due((&buffering("cs2"), Some(PID)), t(201)));
}
