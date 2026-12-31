//! What waits on the control thread because a game said something before it whose answer is still
//! under way (`crate::holds`). A game's moments come from its add-on, so after the add-on host died
//! they come seconds late, each with the time it happened; what is decided meanwhile would be
//! decided without them. In the ordinary case an answer takes a millisecond and nothing waits here.
//!
//! - **Auto clips.** A run's policy is asked for its due clips only up to the time its game is heard
//!   ([`heard`]; `TriggerPolicy::poll_heard`), so a kill that comes late still joins its fight. Its
//!   rule for the replay buffer goes by the real time: a clip is cut before the buffer loses its
//!   start, whatever still waits.
//! - **An event of the detector** that is later than something of its game that waits comes after it:
//!   the match's mode and rounds are known then as they were ([`must_wait`]).
//! - **A manual clip** is cut from the buffer once its last moment is there ([`cuts`]), and only its
//!   markers, its title and its facets wait here ([`Clip`]).
//! - **A recording ends at its stop**, and its pictures and sound with it: only its writer waits with
//!   the sidecar ([`ends`]), so the last of what was said before the stop still marks it. The start of
//!   a recording waits for nothing.
//! - **The end of a game** waits for the last of what was said before it, but its recording ends at
//!   once.
//! - **Whose an event is** goes by when it was heard ([`marked`]): one from before a recording's start
//!   goes to the policy although the recording runs by now, one from before its stop is the
//!   recording's although it is over.
//! - **Bound.** Nothing waits longer than [`USER_WAIT`] or [`EVENT_WAIT`], and in order: what comes
//!   after something that waits, and would wait too, stays behind it. At most [`MOST`], then the
//!   oldest goes on as it is.

use bsp_capture::WatchEvent;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::{Control, ControlMessage, cuts, effects, ticks};
use crate::clips::disk::ClipJob;
use crate::holds::Holds;
use crate::recording::{OpenMarks, RecordingRun};

/// The longest a recording's sidecar, a manual clip and the end of a game wait (our own number): a
/// host that starts anew needs a second or two.
const USER_WAIT: TimeSpan = TimeSpan::from_secs(5);
/// The longest an event of the detector waits (our own number), and never longer than half of what
/// the run's buffer holds.
const EVENT_WAIT: TimeSpan = TimeSpan::from_secs(30);
/// How much may wait (our own number).
const MOST: usize = 256;

/// Something that waits (module doc).
enum Item {
    /// With the time it came.
    Detected(Event, Timestamp),
    Recording(Ended),
    Gone(WatchEvent),
    Clip(Box<Clip>),
}

/// A recording that is over while its marks are open (module doc).
struct Ended {
    number: u64,
    began: Timestamp,
    /// Closes them when it goes.
    _marks: OpenMarks,
}

/// A manual clip whose pictures are cut (module doc).
pub(super) struct Clip {
    pub(super) job: ClipJob,
    pub(super) length: Option<TimeSpan>,
    pub(super) at: Timestamp,
}

struct Waiting {
    game: GameId,
    item: Item,
    /// It goes on once its game is heard past this time, or at `until` as it is.
    at: Timestamp,
    until: Timestamp,
}

/// What waits on the control thread (module doc).
#[derive(Default)]
pub(super) struct Late {
    pub(super) holds: Holds,
    waiting: Vec<Waiting>,
    /// While the control thread takes something of a game: when it was heard.
    pub(super) taking: Option<Timestamp>,
    /// When the running recording began.
    pub(super) recording_began: Timestamp,
}

impl Late {
    /// Whether something `game` said before `at` still waits for its answer.
    fn is_behind(&self, game: &GameId, at: Timestamp) -> bool {
        self.holds.oldest(game).is_some_and(|oldest| oldest <= at)
    }

    fn push(&mut self, waiting: Waiting) {
        tracing::debug!("{}: waits for what the game said before", waiting.game.as_str());
        self.waiting.push(waiting);
    }
}

/// Up to when `game` is heard at `now`.
pub(super) fn heard(control: &Control, game: &GameId, now: Timestamp) -> Timestamp {
    control.late.holds.heard(game, now)
}

/// The recording of `game` that ran when what is taken now was heard; `None` when none did.
pub(super) fn marked<'a>(control: &'a Control, game: &'a GameId) -> Option<&'a RecordingRun> {
    let running = running(control, game);
    let Some(at) = control.late.taking else { return running };
    running.filter(|_| at >= control.late.recording_began).or_else(|| {
        let mut ended = ended(control, game);
        ended.find(|(began, end, _)| (*began..=*end).contains(&at)).map(|(.., own)| own)
    })
}

/// Every recording of `game` that a state of it from `at` on tells something of: those that are over
/// since and the one that runs.
pub(super) fn told<'a>(
    control: &'a Control,
    game: &'a GameId,
    at: Timestamp,
) -> impl Iterator<Item = &'a RecordingRun> {
    let ended = ended(control, game).filter(move |(_, end, _)| at <= *end);
    ended.map(|(.., own)| own).chain(running(control, game))
}

fn running<'a>(control: &'a Control, game: &GameId) -> Option<&'a RecordingRun> {
    let recording = control.recording.as_ref().filter(|_| control.front.holder() == Some(game));
    recording.map(|(_, own)| own)
}

/// The recordings of `game` that are over while their marks are open, with their begin and end.
fn ended<'a>(
    control: &'a Control,
    game: &'a GameId,
) -> impl Iterator<Item = (Timestamp, Timestamp, &'a RecordingRun)> {
    control.late.waiting.iter().filter(move |own| own.game == *game).filter_map(|own| {
        let Item::Recording(ended) = &own.item else { return None };
        let (_, run) = control.finishing.iter().find(|(number, _)| *number == ended.number)?;
        Some((ended.began, own.at, run))
    })
}

/// `recording` with this `number` ends now, before its feeds do: its marks stay open while something
/// its game said before is under way (module doc).
pub(super) fn ends(control: &mut Control, number: u64, recording: &RecordingRun) {
    let (game, now) = (recording.game().clone(), control.clock.now());
    if control.late.is_behind(&game, now) {
        let began = control.late.recording_began;
        let ended = Ended { number, began, _marks: recording.keep_open() };
        let (item, until) = (Item::Recording(ended), now + USER_WAIT);
        control.late.push(Waiting { game, item, at: now, until });
    }
}

/// Takes what a source heard at `at` (`ControlMessage::Late`).
pub(super) fn take(control: &mut Control, message: ControlMessage, at: Timestamp) {
    control.late.taking = Some(at);
    control.handle(message);
    control.late.taking = None;
}

/// `message`, unless it has to wait (module doc), which it does here from now on.
pub(super) fn must_wait(control: &mut Control, message: ControlMessage) -> Option<ControlMessage> {
    let now = control.clock.now();
    match message {
        ControlMessage::Detected(game, event) => {
            let is_event =
                |own: &Waiting| own.game == game && matches!(own.item, Item::Detected(..));
            let is_after = control.late.waiting.iter().any(is_event);
            if !is_after && !control.late.is_behind(&game, event.time) {
                return Some(ControlMessage::Detected(game, event));
            }
            let until = now + event_wait(control, &game);
            let item = Item::Detected(event, now);
            control.late.push(Waiting { game, item, at: event.time, until });
            None
        }
        message => Some(message),
    }
}

/// How long an event of `game`'s detector may wait.
fn event_wait(control: &Control, game: &GameId) -> TimeSpan {
    let buffer = control.run_of(game).map(|at| control.runs[at].settings.recording.replay_buffer);
    buffer.map_or(TimeSpan::ZERO, |buffer| {
        let half = TimeSpan::from_millis((buffer - bsp_policy::RING_MARGIN).as_millis() / 2);
        EVENT_WAIT.min(half.max(TimeSpan::ZERO))
    })
}

/// The watcher's `event`, unless it is the end of a game that has something under way: then it
/// waits, and only a recording of the game ends now. What the watcher says of a game goes on after
/// its end that waits.
pub(super) fn watched(control: &mut Control, event: WatchEvent, now: Timestamp) {
    let game = match &event {
        WatchEvent::GameGone { game, .. } if control.late.is_behind(game, now) => {
            let (game, until) = (game.clone(), now + USER_WAIT);
            effects::end_recording(control, &game, now);
            control.late.push(Waiting { game, item: Item::Gone(event), at: now, until });
            return;
        }
        WatchEvent::GameGone { game, .. } | WatchEvent::CheckMissed { game } => game,
        WatchEvent::GameSeen(sighting) => &sighting.game,
    };
    let is_end = |own: &Waiting| own.game == *game && matches!(own.item, Item::Gone(_));
    let ends: Vec<Waiting> = control.late.waiting.extract_if(.., |own| is_end(own)).collect();
    for end in ends {
        go_on(control, end, now);
    }
    ticks::follow_watcher(control, event, now);
}

/// Keeps a manual clip of `game` for what was said before it (module doc); gives its job back when
/// nothing is under way.
pub(super) fn keep(control: &mut Control, game: &GameId, clip: Clip) -> Option<ClipJob> {
    if !control.late.is_behind(game, clip.at) {
        return Some(clip.job);
    }
    let (at, until) = (clip.at, control.clock.now() + USER_WAIT);
    let item = Item::Clip(Box::new(clip));
    control.late.push(Waiting { game: game.clone(), item, at, until });
    None
}

/// What need not wait any more goes on, in its order.
pub(super) fn release(control: &mut Control) {
    let now = control.clock.now();
    let mut at = 0;
    while let Some(own) = control.late.waiting.get(at) {
        let is_over = now >= own.until || control.late.waiting.len() > MOST;
        if !is_over && control.late.is_behind(&own.game, own.at) {
            at += 1;
        } else {
            let own = control.late.waiting.remove(at);
            go_on(control, own, now);
        }
    }
}

/// Everything goes on as it is, and nothing waits any more: the engine stops.
pub(super) fn end(control: &mut Control) {
    let now = control.clock.now();
    control.late.holds = Holds::default();
    for own in std::mem::take(&mut control.late.waiting) {
        go_on(control, own, now);
    }
}

fn go_on(control: &mut Control, Waiting { game, item, .. }: Waiting, now: Timestamp) {
    match item {
        Item::Detected(event, came) => {
            take(control, ControlMessage::Detected(game, event), came);
        }
        Item::Recording(ended) => drop(ended),
        Item::Gone(event) => ticks::follow_watcher(control, event, now),
        Item::Clip(clip) => cuts::submit_late(control, &game, *clip),
    }
}

#[cfg(test)]
#[path = "late_tests.rs"]
mod tests;
