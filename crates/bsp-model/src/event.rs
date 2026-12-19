//! Events: something happened in a game at a QPC time. Sources (hotkeys, the games' APIs and
//! stats files, detectors) emit them; the trigger policy in `bsp-policy` turns them into clip
//! requests (DT-02).
//!
//! What a kind of event is, is declared per game (module `def`): a game crate holds one
//! [`EventDef`] per kind, and an [`Event`] names its kind by a reference to that definition
//! ([`EventKind`]). No list of kinds exists outside the games' declarations and the base's
//! bookmark ([`BOOKMARK`]).
//!
//! - **One game moment is one event**: a headshot kill is one event of the game's
//!   `headshot` kind and never a `kill` beside it. What a kind counts as
//!   ([`EventDef::counts_as`]) decides which targets the event satisfies, not how many events
//!   a source sends. A streak is counted from the moments, so no event has a streak's kind.
//! - **Plain data.** An event is `Copy` and holds no heap data: a `'static` reference, two
//!   numbers and a time. The detector's event leaves the conversion thread by value, without
//!   an allocation (rule `pipeline`, PL-03).
//! - **Not a stored format.** An event lives inside the recorder's process. What a clip keeps
//!   of it is its marker (`crate::clip::marker`), which stores the kind's id.

mod def;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use self::def::{
    Ancestors, BOOKMARK, ClipDefault, EventDef, Mark, Role, ValueWords, Words, find,
};
use crate::time::{TimeSpan, Timestamp};

/// The kind of an event: the definition its game declares for it (module doc). Two kinds are
/// equal when their ids are, so a kind compares alike whichever constant named it.
#[derive(Clone, Copy)]
pub struct EventKind(&'static EventDef);

impl EventKind {
    /// The kind `def` declares.
    pub const fn of(def: &'static EventDef) -> Self {
        Self(def)
    }

    /// What the kind is: its words, its mark, its shipped clip values, what it counts as.
    pub const fn def(self) -> &'static EventDef {
        self.0
    }

    /// Its name in settings files and sidecars ([`EventDef::id`]).
    pub const fn id(self) -> &'static str {
        self.0.id
    }
}

impl PartialEq for EventKind {
    fn eq(&self, other: &Self) -> bool {
        // One definition is one constant, so two events of one kind mostly share the pointer.
        std::ptr::eq(self.0, other.0) || self.0.id == other.0.id
    }
}

impl Eq for EventKind {}

impl fmt::Debug for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EventKind").field(&self.0.id).finish()
    }
}

/// Where an event came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSource {
    Hotkey,
    /// The game's own data: its official local API, pushed or polled (`GameSource::LocalApiPush`,
    /// `LocalApiPoll`: Counter-Strike 2's and Dota 2's Game State Integration and League of
    /// Legends' Live Client Data API), or the stats files it writes for the player
    /// (`GameSource::StatsFiles`: KovaaK's).
    GameApi,
    /// A HUD or audio rule of a game profile (rule `detect`).
    Detector,
}

/// How sure the source is, in percent (0 to 100). API events are 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Confidence(u8);

impl Confidence {
    pub const CERTAIN: Self = Self(100);

    /// Clamped to 100.
    pub fn from_percent(p: u8) -> Self {
        Self(p.min(100))
    }

    pub const fn as_percent(self) -> u8 {
        self.0
    }
}

/// The state of the current round of a game with rounds (CS2's `round.phase`), which a push
/// integration reads from each payload and the trigger policy follows (`bsp-policy`).
/// Stored in a recording's course as `playing` and `over` (`crate::clip::course`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundState {
    /// The round runs, its freeze time included.
    Playing,
    /// The round is decided and the next one has not started.
    Over,
}

/// One event on the QPC timeline (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    /// What the event counts, read through its kind's [`ValueWords`]; 0 for a kind whose
    /// events carry none.
    pub value: u32,
    /// How long the moment ran before the event: a highscore's run, which its clip shows from
    /// its start (`bsp_policy`). Zero for a moment of its own; never negative.
    pub lead: TimeSpan,
    pub time: Timestamp,
    pub confidence: Confidence,
    pub source: EventSource,
}

impl Event {
    /// A moment of the kind `def` at `time`, as `source` is sure of it: no value, no lead.
    pub const fn new(def: &'static EventDef, time: Timestamp, source: EventSource) -> Self {
        Self {
            kind: EventKind::of(def),
            value: 0,
            lead: TimeSpan::ZERO,
            time,
            confidence: Confidence::CERTAIN,
            source,
        }
    }

    /// The event as the end of a moment that ran `lead` before it; a lead read wrong as
    /// negative reaches back over nothing.
    #[must_use]
    pub fn after(self, lead: TimeSpan) -> Self {
        Self { lead: lead.max(TimeSpan::ZERO), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };
    /// Another game's kill: a constant of its own with the same id.
    static OTHER_KILL: EventDef = EventDef { id: "kill", weight: 40, ..BOOKMARK };

    /// A kind is its definition, and two kinds are one when their ids are: the same constant,
    /// or two games' constants of one id.
    #[test]
    fn two_kinds_are_equal_when_their_ids_are() {
        let kill = EventKind::of(&KILL);
        assert_eq!(kill, EventKind::of(&KILL));
        assert_eq!(kill, EventKind::of(&OTHER_KILL), "another constant, the same id");
        assert_ne!(kill, EventKind::of(&BOOKMARK));
        assert_eq!((kill.id(), kill.def().weight), ("kill", BOOKMARK.weight));
        assert_eq!(format!("{kill:?}"), r#"EventKind("kill")"#);
    }

    /// A new event is a moment of its own; a run reaches back over its lead, and one read
    /// wrong as negative over nothing.
    #[test]
    fn an_event_is_a_moment_until_it_ends_a_run_and_a_negative_lead_is_none() {
        let time = Timestamp::from_hns(70);
        let moment = Event::new(&KILL, time, EventSource::GameApi);
        assert_eq!((moment.value, moment.lead, moment.time), (0, TimeSpan::ZERO, time));
        assert_eq!((moment.confidence, moment.source), (Confidence::CERTAIN, EventSource::GameApi));
        let run = TimeSpan::from_secs(60);
        assert_eq!(moment.after(run).lead, run);
        assert_eq!(moment.after(TimeSpan::from_secs(-3)).lead, TimeSpan::ZERO);
        assert_eq!(moment.after(run), Event { lead: run, ..moment });
    }
}
