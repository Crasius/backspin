//! The trigger policy's rules over a game's rule table (`super`, module doc): who takes part in
//! a group, which window an event brings, and whether a final group makes a clip. Each is a
//! pure function of the table (`bsp_model::settings::RuleTable`) and of what an event states:
//! the id of its kind and its lead. No rule names a kind, so a game's own kind is handled like
//! every other.
//!
//! An event **is or counts as** a kind when that kind is its own or one of those its kind
//! counts as, which the table lists per target, the nearest first ([`lineage`]). Only a moment
//! is or counts as anything. A streak is what the policy counts in a group ([`count`]), never
//! an event: no source sends one of a streak's kind, and one that came would be none of the
//! kinds a streak counts and satisfy no target, so it would stay a marker.

use bsp_model::event::Event;
use bsp_model::settings::{RuleTable, Streak, Target};
use bsp_model::time::{TimeSpan, Timestamp};

/// Whether `event` ends a run and makes a clip of its own (`super`, A run is its own clip).
pub(super) fn is_run(event: &Event) -> bool {
    event.lead > TimeSpan::ZERO
}

/// The moment targets `event` satisfies in `table`: its own kind's, then those of the kinds it
/// counts as, the nearest first. None for an event of a streak's kind and for a kind the table
/// does not hold (module doc).
fn lineage<'a>(table: &'a RuleTable, event: &Event) -> impl Iterator<Item = &'a Target> {
    let moment = |target: &&Target| target.streak.is_none();
    let own = table.target(event.kind.id()).filter(moment);
    let chain = own.map_or(&[][..], |own| &own.counts_as[..]);
    own.into_iter().chain(chain.iter().filter_map(|id| table.target(id)).filter(moment))
}

/// Whether `event` is a moment of the kind `id` or of one that counts as it.
fn is_a(table: &RuleTable, event: &Event, id: &str) -> bool {
    lineage(table, event).any(|target| target.def.id == id)
}

/// The targets of `table` that are on and are streaks, each with its condition.
fn streaks_on(table: &RuleTable) -> impl Iterator<Item = (&Target, &Streak)> {
    let on = table.targets().iter().filter(|target| target.enabled);
    on.filter_map(|target| target.streak.as_ref().map(|streak| (target, streak)))
}

/// The first streak target of `table` that is on and counts `event`: the one whose seconds a
/// moment brings that satisfies no target by itself ([`window`]).
fn streak_counting<'a>(table: &'a RuleTable, event: &Event) -> Option<&'a Target> {
    streaks_on(table).find(|(_, streak)| is_a(table, event, streak.of)).map(|(target, _)| target)
}

/// Whether `event` takes part in a group (`super`, Who takes part).
pub(super) fn takes_part(table: &RuleTable, event: &Event) -> bool {
    lineage(table, event).any(|target| target.enabled) || streak_counting(table, event).is_some()
}

/// The clip window `event` brings (`super`, A group's window): the rolls of its own target
/// while that is on, else of the nearest target it counts as that is on, else of the first
/// streak target that is on and counts it (a kill that only feeds a multi-kill brings the
/// Multi-kill row's seconds, so that row's seconds decide the clip it makes). An event that
/// takes part has one of the three.
pub(super) fn window(table: &RuleTable, event: &Event) -> (Timestamp, Timestamp) {
    let on = lineage(table, event).find(|target| target.enabled);
    let (pre_roll, post_roll) = on
        .or_else(|| streak_counting(table, event))
        .map_or((TimeSpan::ZERO, TimeSpan::ZERO), |target| (target.pre_roll, target.post_roll));
    (event.time - event.lead - pre_roll, event.time + post_roll)
}

/// Whether the final group of `events` makes a clip (`super`, A target makes the clip);
/// `round` says the group is a round of its game.
pub(super) fn makes_a_clip(table: &RuleTable, events: &[Event], round: bool) -> bool {
    events.iter().any(|event| lineage(table, event).any(|target| target.enabled))
        || streaks_on(table).any(|(_, streak)| streak.is_met(count(table, streak, events), round))
}

/// What `streak` counts in `events`: the moments that are or count as its kind.
fn count(table: &RuleTable, streak: &Streak, events: &[Event]) -> u32 {
    let counted = events.iter().filter(|event| is_a(table, event, streak.of)).count();
    u32::try_from(counted).unwrap_or(u32::MAX)
}
