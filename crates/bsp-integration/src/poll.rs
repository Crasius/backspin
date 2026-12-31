//! A game's poll integration (`GameSource::LocalApiPoll`): an official API the game
//! serves on `127.0.0.1` that the recorder reads itself while the game's session runs.
//!
//! - **The address and the trust** are constants of the game ([`PollDef::port`],
//!   [`PollDef::root_pem`], the one root its TLS certificate chains to); the client that dials
//!   them is `bsp-events`' loopback client.
//! - **A round** ([`PollRound`]) runs once a second: its GETs over the client
//!   ([`LoopbackGet`]) and their parse, into one snapshot of the game's own type. It keeps what
//!   a match needs only once (League: the player's name) until a round fails.
//! - **A round is run again for each GET.** A game's code cannot wait (it runs in an add-on), so
//!   the machinery hands a round the bodies it has: the first one it lacks ends the round with
//!   [`RoundError::Pending`], is fetched, and the round runs again with it (`crate::GameAsk`).
//!   Each time it starts from what it kept of the round before, so a run that was not finished
//!   leaves no trace.
//! - **A tracker** ([`PollTracker`]) turns snapshots into events
//!   and starts over ([`PollTracker::reset`]) when the API goes silent or its thread starts, so
//!   the next answer is a baseline. It may state facts of the match its snapshots show that the
//!   library files its clips under ([`PollTracker::facet`]; `bsp_model::clip::facets`).
//! - **Not answering is quiet.** Before a match loads the API refuses connections or has no data
//!   yet ([`RoundError::NotAnswering`]); any other failure ([`RoundError::Failed`]) is reported.

use std::any::Any;
use std::fmt;
use std::vec::Drain;

use bsp_i18n::t;
use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::kept::{self, Str};
use bsp_model::time::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Memory;

/// A game's poll API (module doc).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PollDef {
    /// Its port on `127.0.0.1`, never configured.
    pub port: u16,
    /// The one root certificate its TLS certificate must chain to, PEM.
    #[serde(deserialize_with = "kept::text")]
    pub root_pem: Str,
}

/// Why a round returned no data (module doc, Not answering is quiet).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoundError {
    /// The API refused the connection or answered without data.
    NotAnswering,
    /// The body asked for is not there yet: the round runs again with it (module doc).
    Pending,
    /// Anything else: a certificate that is not the pinned root's, a malformed response.
    Failed(String),
}

impl fmt::Display for RoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnswering | Self::Pending => f.write_str(t!("poll.silent")),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl From<serde_json::Error> for RoundError {
    fn from(error: serde_json::Error) -> Self {
        Self::Failed(t!("poll.unread", error = error.to_string()))
    }
}

/// The poll client as a round sees it: one GET over the kept connection.
pub trait LoopbackGet {
    /// The body of a GET of `path` with status 200.
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError>;
}

/// What a game crate implements for its rounds (module doc, A round).
pub trait PollRound: Default + Serialize + DeserializeOwned + Send + 'static {
    type Snapshot: Send + 'static;

    /// One round's GETs and their parse. After an error the thread drops the connection, and
    /// the round forgets what it kept for the match.
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<Self::Snapshot, RoundError>;
}

/// What a game crate implements to read events out of them (module doc, A tracker).
pub trait PollTracker:
    Default + fmt::Debug + Serialize + DeserializeOwned + Send + 'static
{
    type Snapshot: 'static;

    /// The events `snapshot`, received at `at`, adds to what it has seen.
    fn feed(&mut self, snapshot: &Self::Snapshot, at: Timestamp) -> Drain<'_, Event>;

    /// Starts over: the next snapshot is a baseline.
    fn reset(&mut self);

    /// The fact of `kind` of the match its last snapshot showed, as a clip is filed under it
    /// (module doc, A tracker); `None` after a reset and for a kind the API does not state.
    fn facet(&self, _kind: FacetKind) -> Option<&str> {
        None
    }
}

/// One round's snapshot, its type put away.
pub struct PollSnapshot(Box<dyn Any + Send>);

impl PollSnapshot {
    pub fn new<T: Send + 'static>(snapshot: T) -> Self {
        Self(Box::new(snapshot))
    }

    /// The typed snapshot, when it is a `T`.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

impl fmt::Debug for PollSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PollSnapshot").finish_non_exhaustive()
    }
}

/// A game's round, its type put away.
pub trait DynPollRound: Send {
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<PollSnapshot, RoundError>;
    fn memory(&self) -> Memory;
}

impl<R: PollRound> DynPollRound for R {
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<PollSnapshot, RoundError> {
        PollRound::read(self, api).map(PollSnapshot::new)
    }

    fn memory(&self) -> Memory {
        Memory::keep(self)
    }
}

/// A game's tracker, its type put away.
pub trait DynPollTracker: fmt::Debug + Send {
    /// The events `snapshot`, received at `at`, adds; a snapshot of another type adds none.
    fn feed(&mut self, snapshot: &PollSnapshot, at: Timestamp, out: &mut dyn FnMut(Event));
    fn reset(&mut self);
    fn facet(&self, kind: FacetKind) -> Option<&str>;
    fn memory(&self) -> Memory;
}

impl<T: PollTracker> DynPollTracker for T {
    fn feed(&mut self, snapshot: &PollSnapshot, at: Timestamp, out: &mut dyn FnMut(Event)) {
        if let Some(snapshot) = snapshot.get::<T::Snapshot>() {
            PollTracker::feed(self, snapshot, at).for_each(out);
        }
    }

    fn reset(&mut self) {
        PollTracker::reset(self);
    }

    fn facet(&self, kind: FacetKind) -> Option<&str> {
        PollTracker::facet(self, kind)
    }

    fn memory(&self) -> Memory {
        Memory::keep(self)
    }
}

/// A round and a tracker of one snapshot type, erased.
#[derive(Clone, Copy, Debug)]
pub struct PollTrackerDef {
    round: fn(&Memory) -> Box<dyn DynPollRound>,
    tracker: fn(&Memory) -> Box<dyn DynPollTracker>,
}

impl PollTrackerDef {
    pub const fn of<R, T>() -> Self
    where
        R: PollRound,
        T: PollTracker<Snapshot = R::Snapshot>,
    {
        Self { round: round::<R>, tracker: tracker::<T> }
    }

    /// A new round, for a new poll thread.
    pub fn round(&self) -> Box<dyn DynPollRound> {
        (self.round)(&Memory::default())
    }

    /// A new tracker with no baseline.
    pub fn tracker(&self) -> Box<dyn DynPollTracker> {
        (self.tracker)(&Memory::default())
    }

    /// The round and the tracker that kept `memory`.
    pub fn recall(&self, memory: &PollMemory) -> (Box<dyn DynPollRound>, Box<dyn DynPollTracker>) {
        ((self.round)(&memory.round), (self.tracker)(&memory.tracker))
    }
}

/// What a poll source's code keeps between two rounds ([`Memory`]): its round's and its tracker's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollMemory {
    pub round: Memory,
    pub tracker: Memory,
    /// The paths the last round read, in its order. The next one reads the same most of the time,
    /// so the machinery gets them before it asks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
}

fn round<R: PollRound>(memory: &Memory) -> Box<dyn DynPollRound> {
    Box::new(memory.recall::<R>())
}

fn tracker<T: PollTracker>(memory: &Memory) -> Box<dyn DynPollTracker> {
    Box::new(memory.recall::<T>())
}

#[cfg(test)]
mod tests {
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};

    use super::*;

    /// The test game's one kind.
    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    /// Reads one number per round.
    #[derive(Default, Serialize, Deserialize)]
    struct Count;

    impl PollRound for Count {
        type Snapshot = u32;

        fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<u32, RoundError> {
            Ok(serde_json::from_slice(api.get("/count")?)?)
        }
    }

    /// A kill for every snapshot it is fed.
    #[derive(Debug, Default, Serialize, Deserialize)]
    struct Eager {
        #[serde(skip)]
        out: Vec<Event>,
    }

    impl PollTracker for Eager {
        type Snapshot = u32;

        fn feed(&mut self, _count: &u32, at: Timestamp) -> Drain<'_, Event> {
            self.out.push(Event::new(&KILL, at, EventSource::GameApi));
            self.out.drain(..)
        }

        fn reset(&mut self) {}
    }

    struct Fixed(&'static [u8]);

    impl LoopbackGet for Fixed {
        fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
            if path == "/count" { Ok(self.0) } else { Err(RoundError::NotAnswering) }
        }
    }

    #[test]
    fn an_erased_round_reads_or_fails_and_an_erased_tracker_ignores_another_type() {
        const DEF: PollTrackerDef = PollTrackerDef::of::<Count, Eager>();
        let (mut round, mut tracker) = (DEF.round(), DEF.tracker());
        round.read(&mut Fixed(b"2")).unwrap();
        let failed = round.read(&mut Fixed(b"nine")).unwrap_err();
        assert!(matches!(failed, RoundError::Failed(ref r) if r.contains("JSON")), "{failed}");
        let mut events = Vec::new();
        let at = Timestamp::from_hns(1);
        tracker.feed(&PollSnapshot::new("text"), at, &mut |event| events.push(event));
        assert!(events.is_empty(), "another type feeds nothing");
    }
}
