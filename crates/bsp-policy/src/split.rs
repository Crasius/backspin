//! The split of a long recording into the clips its game's auto clip rules make: what the
//! policy would have saved, had auto clips run instead of the recording (which makes every
//! event a marker of it instead).
//!
//! - **The events** are the recording's markers whose kinds its game still declares, each at
//!   its offset from the recording's first frame on a clock whose zero is that frame. A marker
//!   of a kind the game no longer declares stays out: no rule can read it.
//! - **The policy** is a new [`TriggerPolicy`] on the user's auto clip settings and replay
//!   buffer length, told the game, as the match report's replay builds it
//!   (`bsp_events::report::replay`): targets, rolls, streaks, the pause between clips, the
//!   per-game switch and the buffer's limit on a clip's length apply as live. It is polled
//!   before every event at that event's time and after the last at a time an hour past the
//!   recording's end, so no final group waits unseen.
//! - **Rounds.** The round states the recording's course holds
//!   (`bsp_model::clip::course`) reach the policy at their times, each before the events of its
//!   time, as a push payload's state reaches it before its events live: a game that reported
//!   rounds (CS2) is grouped by the round and its streak by the tiers. A recording made before
//!   it kept a course has none, so its game is grouped by the fight span and the watch, as
//!   before its first round state live, and its streak by the least count; its events of a
//!   kind that ends a round (the game's `round_ends`: CS2's round and match won) each decide a
//!   round ([`TriggerPolicy::on_round_decided`]), so no clip runs from one round into the
//!   next across a win. A round the user's side lost tells nothing there.
//! - **The pieces** are the requests' windows cut to the recording: a window that reaches
//!   before the first frame or past the end keeps the part the recording holds, and one that
//!   holds nothing of it is left out.

use bsp_model::event::{Event, EventDef, RoundState};
use bsp_model::game::GameId;
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::{PolicyStats, TriggerPolicy};

/// How far past the recording's end the final poll looks: past every post-roll, watch and
/// fight span.
const FAR: TimeSpan = TimeSpan::from_secs(3600);

/// One clip of a recording, as offsets from its first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: TimeSpan,
    pub end: TimeSpan,
}

/// What the rules make of a recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// In time order.
    pub pieces: Vec<Piece>,
    /// The policy's counters: `game_skipped` counts the events of a game whose auto clips are
    /// off.
    pub stats: PolicyStats,
}

/// The recording's facts the split reads.
#[derive(Clone, Copy, Debug)]
pub struct Recording<'a> {
    pub game: &'a GameId,
    /// The kinds the game declares.
    pub kinds: &'a [&'static EventDef],
    /// Its events, each at its offset from the first frame (`Timestamp::from_hns` of it).
    pub events: &'a [Event],
    /// Its round states in time order, on the same clock (module doc, Rounds).
    pub rounds: &'a [(Timestamp, RoundState)],
    /// The kinds whose event ends a round, read only without `rounds` (module doc, Rounds).
    pub round_ends: &'a [&'static str],
    pub duration: TimeSpan,
}

/// The clips `settings` and a replay buffer of `buffer` make of `recording` (module doc).
pub fn split(settings: &AutoClipSettings, buffer: TimeSpan, recording: Recording<'_>) -> Split {
    let mut policy = TriggerPolicy::new(settings, buffer);
    policy.set_game(Some((recording.game.clone(), recording.kinds)));
    let mut events = recording.events.to_vec();
    events.sort_by_key(|event| event.time);
    let mut pieces = Vec::new();
    let end = Timestamp::from_hns(recording.duration.as_hns());
    let mut take = |policy: &mut TriggerPolicy, now: Timestamp| {
        while let Some(request) = policy.poll(now) {
            let start = TimeSpan::from_hns(request.start.as_hns()).max(TimeSpan::ZERO);
            let stop = TimeSpan::from_hns(request.end.as_hns()).min(recording.duration);
            if start < stop {
                pieces.push(Piece { start, end: stop });
            }
        }
    };
    let mut rounds = recording.rounds.iter().peekable();
    let ends = if recording.rounds.is_empty() { recording.round_ends } else { &[] };
    for event in &events {
        while let Some(&(at, state)) = rounds.next_if(|(at, _)| *at <= event.time) {
            take(&mut policy, at);
            policy.on_round(state, at);
        }
        if ends.contains(&event.kind.id()) {
            take(&mut policy, event.time);
            policy.on_round_decided(event.time);
        }
        take(&mut policy, event.time);
        policy.on_event(event);
    }
    for &(at, state) in rounds {
        take(&mut policy, at);
        policy.on_round(state, at);
    }
    take(&mut policy, end + FAR);
    pieces.sort_by_key(|piece| piece.start);
    Split { pieces, stats: policy.stats() }
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
