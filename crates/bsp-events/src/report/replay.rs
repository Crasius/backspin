//! A match report on the engine's clock, and its events through a trigger policy of their own
//! (`super`, Alignment and replay). Pure: the caller brings the report, what the game's live
//! source timed of the match, the settings and the spans a recording holds; nothing here reads
//! a clock, a ring or a file.
//!
//! - **The offset** ([`align`]): the engine's time of the report's zero, by the first of these
//!   that applies.
//!   1. *Round ends.* For every anchor `RoundEnd(n)` whose round the live source timed too,
//!      `d = live_end(n) - anchor_lag - anchor.at`; the offset is the median of the `d` (the
//!      mean of the two middle ones for an even count), and each anchor's distance from it is
//!      its residual. The largest is the spread: how far a clip's window may be off.
//!   2. *The match's end*, the same way from the one `MatchEnd` anchor.
//!   3. *The wall clock*: the report's own zero, which the caller mapped to the engine's clock.
//!      Approximate: the PC's clock is not the provider's.
//!   4. None: the report's times do not line up, and the match makes no clip.
//! - **Event times.** An event with a time is at `offset + at`; one without is at the live
//!   source's end of its round, and is left out (counted) when that round has none.
//! - **A long recording** (by time): an event at or after the start of a recording
//!   that still runs comes back as a mark for it; one inside the span of a recording that
//!   ended makes no clip, since the recording holds the moment; every other one is replayed.
//! - **Round membership is the report's, not the clock's.** A match is a round match when any
//!   of its events names a round. Its events are fed round by round in the order of the
//!   report's round numbers: the round's start one tick after the later of the round before's
//!   end and last event (the match's start for the first), each event at its own time but never
//!   before that start nor inside the clip of the round before (a group cannot open inside the
//!   clip before it, `bsp_policy`), and the round's end after its last event: the live
//!   source's for that round, or the last event's time when that is later or the live source
//!   did not time the round, so every round ends and a kill past its round's end is still in
//!   its round. An event that names no round goes into the round whose stretch holds its time,
//!   the last round when it lies past every end. So an offset error moves a marker inside its
//!   clip and never a kill into another round. A match without rounds feeds its events in time
//!   order, and the fight span and the watch group them.
//! - **The policy** is a new `TriggerPolicy` on the user's auto clip settings and buffer
//!   length, told the game: tiers, targets, rolls, the pause between clips and the per-game
//!   switch apply as in a live round, and no clip is longer than the user's buffer. It is
//!   polled before every step at that step's time and after the last at a time an hour past
//!   it, so no final group waits unseen and none is dropped for any number of rounds.
//! - **Bounded.** At most [`MAX_REQUESTS`] requests come back, the earliest (our own bound);
//!   the rest are counted.
#![warn(clippy::indexing_slicing)]

use std::collections::BTreeMap;

use bsp_integration::{MatchMoment, MatchReport};
use bsp_model::event::{Event, EventDef, EventSource, RoundState};
use bsp_model::game::GameId;
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::{TimeSpan, Timestamp};

use bsp_policy::{ClipRequest, PolicyStats, TriggerPolicy};

/// The most clip requests of one match (module doc, Bounded).
pub const MAX_REQUESTS: usize = 64;
/// One step of the engine's clock: how far a round's start lies after what came before.
const TICK: TimeSpan = TimeSpan::from_hns(1);
/// How far past the last step the final poll looks: past every post-roll, watch and fight span.
const FAR: TimeSpan = TimeSpan::from_secs(3600);

/// What the game's live source timed of the match, on the engine's clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchTimes {
    pub started: Option<Timestamp>,
    pub ended: Option<Timestamp>,
    /// Each timed round's end by the game's round number.
    pub round_ends: Vec<(u32, Timestamp)>,
}

impl MatchTimes {
    /// The end of round `round`, when the live source timed it; the latest statement counts.
    fn round_end(&self, round: u32) -> Option<Timestamp> {
        self.round_ends.iter().rev().find(|(number, _)| *number == round).map(|(_, at)| *at)
    }

    /// The latest end of a round before `round`.
    fn end_before(&self, round: u32) -> Option<Timestamp> {
        self.round_ends.iter().filter(|(number, _)| *number < round).map(|(_, at)| *at).max()
    }
}

/// How the offset was found (module doc, The offset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    RoundEnds,
    MatchEnd,
    /// Approximate: the report's own wall-clock zero.
    WallClock,
}

/// A report's clock on the engine's (module doc, The offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alignment {
    /// The engine's time of the report's zero.
    pub zero: Timestamp,
    pub method: Method,
    /// Each anchor's distance from the offset; one entry of zero for a single anchor, none for
    /// the wall clock.
    pub residuals: Vec<TimeSpan>,
}

impl Alignment {
    /// The largest distance of an anchor from the offset.
    pub fn spread(&self) -> TimeSpan {
        self.residuals.iter().map(|residual| residual.abs()).fold(TimeSpan::ZERO, TimeSpan::max)
    }
}

/// The offset of `report` (module doc, The offset): `anchor_lag` is how long after an anchor's
/// moment the live source sees it, `zero_wall` the report's wall-clock zero on the engine's
/// clock.
pub fn align(
    report: &MatchReport,
    times: &MatchTimes,
    anchor_lag: TimeSpan,
    zero_wall: Option<Timestamp>,
) -> Option<Alignment> {
    let zero_by = |live: Timestamp, at: TimeSpan| live - anchor_lag - at;
    let mut by_rounds: Vec<Timestamp> = report
        .anchors
        .iter()
        .filter_map(|anchor| match anchor.moment {
            MatchMoment::RoundEnd(round) => Some(zero_by(times.round_end(round)?, anchor.at)),
            MatchMoment::MatchEnd => None,
        })
        .collect();
    by_rounds.sort_unstable();
    if let Some(zero) = median(&by_rounds) {
        let residuals = by_rounds.iter().map(|by| by.since(zero)).collect();
        return Some(Alignment { zero, method: Method::RoundEnds, residuals });
    }
    let match_end = report.anchors.iter().find(|anchor| anchor.moment == MatchMoment::MatchEnd);
    if let (Some(anchor), Some(ended)) = (match_end, times.ended) {
        let zero = zero_by(ended, anchor.at);
        return Some(Alignment { zero, method: Method::MatchEnd, residuals: vec![TimeSpan::ZERO] });
    }
    let zero = zero_wall?;
    Some(Alignment { zero, method: Method::WallClock, residuals: Vec::new() })
}

/// The median of `sorted`: the mean of the two middle values for an even count.
fn median(sorted: &[Timestamp]) -> Option<Timestamp> {
    let upper = *sorted.get(sorted.len() / 2)?;
    if sorted.len() % 2 == 1 {
        return Some(upper);
    }
    let lower = *sorted.get(sorted.len() / 2 - 1)?;
    Some(lower + TimeSpan::from_hns(upper.since(lower).as_hns() / 2))
}

/// The span of a long recording of the run (module doc, A long recording).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub since: Timestamp,
    /// `None` while it still runs.
    pub until: Option<Timestamp>,
}

/// What a replay reads (module doc).
#[derive(Clone, Copy, Debug)]
pub struct Replay<'a> {
    /// The report, within its bounds (`super::bounds`).
    pub report: &'a MatchReport,
    pub times: &'a MatchTimes,
    pub alignment: &'a Alignment,
    pub auto_clips: &'a AutoClipSettings,
    /// The user's replay buffer length: no clip is longer.
    pub buffer: TimeSpan,
    pub game: &'a GameId,
    /// The kinds the game declares.
    pub kinds: &'a [&'static EventDef],
    /// The spans the run's long recordings hold.
    pub recorded: &'a [Recorded],
}

/// What a replay made of a report (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replayed {
    /// The clips to cut, in time order.
    pub requests: Vec<ClipRequest>,
    /// The events a recording that still runs gets as markers.
    pub marks: Vec<Event>,
    /// Events fed to the policy.
    pub fed: usize,
    /// Events inside the span of a recording that ended: no clip.
    pub recorded: usize,
    /// Events without a time whose round the live source did not time.
    pub unplaced: usize,
    /// Requests beyond [`MAX_REQUESTS`].
    pub requests_dropped: usize,
    /// The policy's counters: what made no clip and why.
    pub stats: PolicyStats,
}

/// An event on the engine's clock with the round it names.
#[derive(Clone, Copy)]
struct Placed {
    event: Event,
    round: Option<u32>,
}

/// Replays `input` (module doc).
pub fn replay(input: &Replay<'_>) -> Replayed {
    let mut out = Replayed::default();
    let mut placed = place(input, &mut out);
    let rounds = placed.iter().any(|placed| placed.round.is_some());
    let mut policy = TriggerPolicy::new(input.auto_clips, input.buffer);
    policy.set_game(Some((input.game.clone(), input.kinds)));
    let mut feed = Feed { policy, requests: Vec::new(), last: input.times.started };
    if rounds {
        let last_round = placed.iter().filter_map(|placed| placed.round).max();
        for placed in &mut placed {
            placed.round = placed.round.or_else(|| holding(input.times, placed.event.time));
            placed.round = placed.round.or(last_round);
        }
        let mut by_round: BTreeMap<u32, Vec<Event>> = BTreeMap::new();
        for Placed { event, round } in placed {
            by_round.entry(round.unwrap_or_default()).or_default().push(event);
        }
        for (round, mut events) in by_round {
            events.sort_by_key(|event| event.time);
            feed.round(input.times, round, &events);
        }
    } else {
        placed.sort_by_key(|placed| placed.event.time);
        for Placed { event, .. } in placed {
            feed.event(event, event.time);
        }
    }
    if let Some(last) = feed.last {
        feed.poll(last + FAR);
    }
    let Feed { policy, mut requests, .. } = feed;
    requests.sort_by_key(|request| request.start);
    out.requests_dropped = requests.len().saturating_sub(MAX_REQUESTS);
    requests.truncate(MAX_REQUESTS);
    out.requests = requests;
    out.stats = policy.stats();
    out
}

/// The report's events that are replayed, on the engine's clock; the marks and the counts of
/// the others go into `out` (module doc, Event times, A long recording).
fn place(input: &Replay<'_>, out: &mut Replayed) -> Vec<Placed> {
    let mut placed = Vec::with_capacity(input.report.events.len());
    for stated in &input.report.events {
        let time = match (stated.at, stated.round) {
            (Some(at), _) => Some(input.alignment.zero + at),
            (None, Some(round)) => input.times.round_end(round),
            (None, None) => None,
        };
        let Some(time) = time else {
            out.unplaced += 1;
            continue;
        };
        let event =
            Event { value: stated.value, ..Event::new(stated.kind, time, EventSource::GameApi) };
        let inside = |recorded: &&Recorded| {
            time >= recorded.since && recorded.until.is_none_or(|until| time <= until)
        };
        match input.recorded.iter().find(inside) {
            Some(Recorded { until: None, .. }) => out.marks.push(event),
            Some(_) => out.recorded += 1,
            None => placed.push(Placed { event, round: stated.round }),
        }
    }
    out.fed = placed.len();
    out.marks.sort_by_key(|event| event.time);
    placed
}

/// The round whose stretch holds `time`: the first one the live source ended at or after it.
fn holding(times: &MatchTimes, time: Timestamp) -> Option<u32> {
    let ended_after = times.round_ends.iter().filter(|(_, end)| *end >= time);
    ended_after.min_by_key(|(_, end)| *end).map(|(round, _)| *round)
}

/// The replay's policy and what it emitted (module doc, The policy).
struct Feed {
    policy: TriggerPolicy,
    requests: Vec<ClipRequest>,
    /// The time of the last step; the match's start before the first.
    last: Option<Timestamp>,
}

impl Feed {
    /// Emits every request due at `now`.
    fn poll(&mut self, now: Timestamp) {
        while let Some(request) = self.policy.poll(now) {
            self.requests.push(request);
        }
    }

    /// One step at `at`, never before the step before it.
    fn step(&mut self, at: Timestamp) -> Timestamp {
        let at = self.last.map_or(at, |last| at.max(last));
        self.poll(at);
        self.last = Some(at);
        at
    }

    fn event(&mut self, event: Event, at: Timestamp) {
        let time = self.step(at);
        self.policy.on_event(&Event { time, ..event });
    }

    fn state(&mut self, state: RoundState, at: Timestamp) {
        let at = self.step(at);
        self.policy.on_round(state, at);
    }

    /// Round `round` with its `events` in time order (module doc, Round membership).
    fn round(&mut self, times: &MatchTimes, round: u32, events: &[Event]) {
        let Some(first) = events.first() else { return };
        let before = times.end_before(round).into_iter().chain(self.last).max();
        let start = before.map_or(first.time - TICK, |before| before + TICK);
        // The round before is final with this start: its clip is emitted, and this round's
        // events stay clear of it.
        self.state(RoundState::Playing, start);
        self.clear_of_the_clip_before();
        for event in events {
            self.event(*event, event.time);
        }
        // The live source's end, or the last event's time (the last step) when that is later.
        let end = times.round_end(round).or(self.last).unwrap_or(first.time);
        self.state(RoundState::Over, end);
    }

    /// Emits every final group and moves the next step past the latest of their clips.
    fn clear_of_the_clip_before(&mut self) {
        let Some(last) = self.last else { return };
        let emitted = self.requests.len();
        self.poll(last + FAR);
        let end = self.requests.iter().skip(emitted).map(|request| request.end).max();
        self.last = Some(end.map_or(last, |end| last.max(end + TICK)));
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
