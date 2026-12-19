//! A game's poll integration (`GameSource::LocalApiPoll`): an official API the game
//! serves on `127.0.0.1` that the recorder reads itself while the game's session runs.
//!
//! - **The address and the trust** are constants of the game ([`PollDef::port`],
//!   [`PollDef::root_pem`], the one root its TLS certificate chains to); the client that dials
//!   them is `bsp-events`' loopback client.
//! - **A round** ([`PollRound`]) runs on the poll thread once a second: its GETs over the client
//!   ([`LoopbackGet`]) and their parse, into one snapshot of the game's own type. It keeps what
//!   a match needs only once (League: the player's name) until a round fails.
//! - **A tracker** ([`PollTracker`]) runs on the control thread: it turns snapshots into events
//!   and starts over ([`PollTracker::reset`]) when the API goes silent or its thread starts, so
//!   the next answer is a baseline. It may state facts of the match its snapshots show that the
//!   library files its clips under ([`PollTracker::facet`]; `bsp_model::clip::facets`).
//! - **Not answering is quiet.** Before a match loads the API refuses connections or has no data
//!   yet ([`RoundError::NotAnswering`]); any other failure ([`RoundError::Failed`]) is reported.

use std::any::Any;
use std::fmt;
use std::vec::Drain;

use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::time::Timestamp;

/// A game's poll API (module doc).
#[derive(Debug)]
pub struct PollDef {
    /// Its port on `127.0.0.1`, never configured.
    pub port: u16,
    /// The one root certificate its TLS certificate must chain to, PEM.
    pub root_pem: &'static [u8],
    pub tracker: PollTrackerDef,
}

/// Why a round returned no data (module doc, Not answering is quiet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoundError {
    /// The API refused the connection or answered without data.
    NotAnswering,
    /// Anything else: a certificate that is not the pinned root's, a malformed response.
    Failed(String),
}

impl fmt::Display for RoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnswering => f.write_str("the API does not answer"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl From<serde_json::Error> for RoundError {
    fn from(error: serde_json::Error) -> Self {
        Self::Failed(format!("the API's JSON did not read: {error}"))
    }
}

/// The poll client as a round sees it: one GET over the kept connection.
pub trait LoopbackGet {
    /// The body of a GET of `path` with status 200.
    fn get(&mut self, path: &str) -> Result<&[u8], RoundError>;
}

/// What a game crate implements for the poll thread (module doc, A round).
pub trait PollRound: Default + Send + 'static {
    type Snapshot: Send + 'static;

    /// One round's GETs and their parse. After an error the thread drops the connection, and
    /// the round forgets what it kept for the match.
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<Self::Snapshot, RoundError>;
}

/// What a game crate implements for the control thread (module doc, A tracker).
pub trait PollTracker: Default + fmt::Debug + Send + 'static {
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

/// One round's snapshot, boxed for the control queue.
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

/// A game's round as the poll thread holds it.
pub trait DynPollRound: Send {
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<PollSnapshot, RoundError>;
}

impl<R: PollRound> DynPollRound for R {
    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<PollSnapshot, RoundError> {
        PollRound::read(self, api).map(PollSnapshot::new)
    }
}

/// A game's tracker as the control thread holds it.
pub trait DynPollTracker: fmt::Debug + Send {
    /// The events `snapshot`, received at `at`, adds; a snapshot of another type adds none.
    fn feed(&mut self, snapshot: &PollSnapshot, at: Timestamp, out: &mut dyn FnMut(Event));
    fn reset(&mut self);
    fn facet(&self, kind: FacetKind) -> Option<&str>;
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
}

/// A round and a tracker of one snapshot type, erased.
#[derive(Debug)]
pub struct PollTrackerDef {
    round: fn() -> Box<dyn DynPollRound>,
    tracker: fn() -> Box<dyn DynPollTracker>,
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
        (self.round)()
    }

    /// A new tracker with no baseline.
    pub fn tracker(&self) -> Box<dyn DynPollTracker> {
        (self.tracker)()
    }
}

fn round<R: PollRound>() -> Box<dyn DynPollRound> {
    Box::<R>::default()
}

fn tracker<T: PollTracker>() -> Box<dyn DynPollTracker> {
    Box::<T>::default()
}

#[cfg(test)]
mod tests {
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};

    use super::*;

    /// The test game's one kind.
    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    /// Reads one number per round.
    #[derive(Default)]
    struct Count;

    impl PollRound for Count {
        type Snapshot = u32;

        fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<u32, RoundError> {
            Ok(serde_json::from_slice(api.get("/count")?)?)
        }
    }

    /// A kill per rise of the number.
    #[derive(Debug, Default)]
    struct Rises {
        seen: Option<u32>,
        out: Vec<Event>,
    }

    impl PollTracker for Rises {
        type Snapshot = u32;

        fn feed(&mut self, count: &u32, at: Timestamp) -> Drain<'_, Event> {
            let rise = self.seen.map_or(0, |seen| count.saturating_sub(seen));
            self.seen = Some(*count);
            let kill = Event::new(&KILL, at, EventSource::GameApi);
            self.out.extend((0..rise).map(|_| kill));
            self.out.drain(..)
        }

        fn reset(&mut self) {
            self.seen = None;
        }

        fn facet(&self, kind: FacetKind) -> Option<&str> {
            self.seen.and(Some("ranked")).filter(|_| kind == FacetKind::Mode)
        }
    }

    struct Fixed(&'static [u8]);

    impl LoopbackGet for Fixed {
        fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
            if path == "/count" { Ok(self.0) } else { Err(RoundError::NotAnswering) }
        }
    }

    #[test]
    fn an_erased_round_and_tracker_pass_their_snapshot_and_start_over_on_reset() {
        const DEF: PollTrackerDef = PollTrackerDef::of::<Count, Rises>();
        let (mut round, mut tracker) = (DEF.round(), DEF.tracker());
        let at = Timestamp::from_hns(1);
        let mut events = Vec::new();
        for body in [&b"2"[..], b"5"] {
            let snapshot = round.read(&mut Fixed(body)).unwrap();
            tracker.feed(&snapshot, at, &mut |event| events.push(event));
        }
        assert_eq!(events.len(), 3, "the first is the baseline");
        assert_eq!(tracker.facet(FacetKind::Mode), Some("ranked"));
        assert_eq!(tracker.facet(FacetKind::Map), None, "a kind it does not state");
        tracker.reset();
        assert_eq!(tracker.facet(FacetKind::Mode), None, "a reset forgets the match");
        let snapshot = round.read(&mut Fixed(b"9")).unwrap();
        tracker.feed(&snapshot, at, &mut |event| events.push(event));
        assert_eq!(events.len(), 3, "a baseline again after the reset");
        let failed = round.read(&mut Fixed(b"nine")).unwrap_err();
        assert!(matches!(failed, RoundError::Failed(ref r) if r.contains("JSON")), "{failed}");
        tracker.feed(&PollSnapshot::new("text"), at, &mut |event| events.push(event));
        assert_eq!(events.len(), 3, "another type feeds nothing");
    }
}
